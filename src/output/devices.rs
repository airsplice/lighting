//! What the output sends to besides the network: a USB DMX interface, MIDI
//! outputs and the MIDI source other apps hear, and Philips Hue bridges.
//! The output opens them through the `Devices` it was given: `Real` opens
//! the hardware and the OS's MIDI, and `StandIns` (a manual output's, for
//! tests) opens nothing and keeps what it is given, so a test reads the
//! MIDI bytes and USB levels that would have gone out, as it reads the
//! network's datagrams (`Wire::take_sent`).

use std::collections::BTreeMap;
use std::sync::atomic::AtomicBool;
use std::sync::{Arc, Mutex};

use airsplice_fixture::hue::State;

use super::{held, hue, midi, serial, usb};

/// A USB interface sending the universe it was last given.
pub trait UsbOut: Send {
    fn set(&self, slots: &[u8]);
    /// Why it is not sending, while it is not.
    fn problem(&self) -> Option<String>;
}

/// A MIDI output, or the source MIDI Show Control goes out from.
pub trait MidiOut: Send {
    fn send(&mut self, message: &[u8]) -> Result<(), String>;
}

/// A paired Hue bridge, sending its lights what they were last given.
pub trait HueOut: Send {
    /// The bridge as it was when this started: its area may have been set
    /// since.
    fn bridge(&self) -> &hue::Bridge;
    fn set(&self, want: BTreeMap<String, State>);
    /// Stream to this entertainment area, or to none.
    fn set_area(&self, area: Option<String>);
    /// Look for its lights and areas again.
    fn look(&self);
    fn lights(&self) -> Vec<hue::Light>;
    fn areas(&self) -> Vec<hue::Area>;
    fn is_streaming(&self) -> bool;
    /// Why the bridge, or a light on it, is not reached.
    fn problem(&self) -> Option<String>;
}

/// Opens what the output sends to besides the network, and lists what
/// there is to choose from.
pub trait Devices: Send + Sync {
    /// Start sending to the interface of `kind` on serial port `port`.
    fn usb(&self, kind: usb::Kind, port: &str) -> Box<dyn UsbOut>;
    /// Connect to the MIDI output called `name`.
    fn midi_output(&self, name: &str) -> Result<Box<dyn MidiOut>, String>;
    /// Open the MIDI source other apps see (`midi::PORT_NAME`).
    fn midi_source(&self) -> Result<Box<dyn MidiOut>, String>;
    /// Start sending to a paired bridge; `changed` is set when its lights,
    /// areas or problem change.
    fn hue(&self, bridge: hue::Bridge, changed: Arc<AtomicBool>) -> Box<dyn HueOut>;
    /// Pair with the bridge at `host`.
    fn pair_hue(&self, host: &str) -> Result<hue::Pairing, String>;
    /// The serial ports there are, for a USB interface.
    fn serial_ports(&self) -> Vec<serial::PortInfo>;
    /// The MIDI outputs there are, by name.
    fn midi_outputs(&self) -> Vec<String>;
    /// What was sent to MIDI since last asked, each with the output's name
    /// (`midi::PORT_NAME` for the source): stand-ins keep it, real devices
    /// do not.
    fn take_midi(&self) -> Vec<(String, Vec<u8>)> {
        Vec::new()
    }
}

/// MIDI messages kept, each with the output's name.
type Kept = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

/// The hardware and the OS's MIDI.
pub struct Real;

impl UsbOut for usb::Interface {
    fn set(&self, slots: &[u8]) {
        usb::Interface::set(self, slots)
    }

    fn problem(&self) -> Option<String> {
        usb::Interface::problem(self)
    }
}

impl MidiOut for airsplice_midi::Output {
    fn send(&mut self, message: &[u8]) -> Result<(), String> {
        airsplice_midi::Output::send(self, message)
    }
}

impl MidiOut for airsplice_midi::VirtualSource {
    fn send(&mut self, message: &[u8]) -> Result<(), String> {
        airsplice_midi::VirtualSource::send(self, message)
    }
}

impl HueOut for hue::Link {
    fn bridge(&self) -> &hue::Bridge {
        hue::Link::bridge(self)
    }

    fn set(&self, want: BTreeMap<String, State>) {
        hue::Link::set(self, want)
    }

    fn set_area(&self, area: Option<String>) {
        hue::Link::set_area(self, area)
    }

    fn look(&self) {
        hue::Link::look(self)
    }

    fn lights(&self) -> Vec<hue::Light> {
        hue::Link::lights(self)
    }

    fn areas(&self) -> Vec<hue::Area> {
        hue::Link::areas(self)
    }

    fn is_streaming(&self) -> bool {
        hue::Link::is_streaming(self)
    }

    fn problem(&self) -> Option<String> {
        hue::Link::problem(self)
    }
}

impl Devices for Real {
    fn usb(&self, kind: usb::Kind, port: &str) -> Box<dyn UsbOut> {
        Box::new(usb::Interface::start(kind, port))
    }

    fn midi_output(&self, name: &str) -> Result<Box<dyn MidiOut>, String> {
        Ok(Box::new(midi::open_output(name)?))
    }

    fn midi_source(&self) -> Result<Box<dyn MidiOut>, String> {
        Ok(Box::new(midi::open()?))
    }

    fn hue(&self, bridge: hue::Bridge, changed: Arc<AtomicBool>) -> Box<dyn HueOut> {
        Box::new(hue::Link::start(bridge, changed))
    }

    fn pair_hue(&self, host: &str) -> Result<hue::Pairing, String> {
        hue::Pairing::start(host)
    }

    fn serial_ports(&self) -> Vec<serial::PortInfo> {
        serial::ports()
    }

    fn midi_outputs(&self) -> Vec<String> {
        midi::outputs()
    }
}

/// Devices that open nothing: each takes what it is given and reaches
/// nothing. MIDI sent is kept (`take_midi`), a USB interface keeps the last
/// universe it was given, and a bridge has no lights. There are no serial
/// ports or MIDI outputs to choose, and pairing finishes at once with a
/// bridge at the host typed.
#[derive(Default)]
pub struct StandIns {
    midi: Kept,
}

struct KeptMidi {
    name: String,
    sent: Kept,
}

impl MidiOut for KeptMidi {
    fn send(&mut self, message: &[u8]) -> Result<(), String> {
        held(&self.sent).push((self.name.clone(), message.to_vec()));
        Ok(())
    }
}

struct KeptUsb {
    slots: Mutex<Vec<u8>>,
}

impl UsbOut for KeptUsb {
    fn set(&self, slots: &[u8]) {
        *held(&self.slots) = slots.to_vec();
    }

    fn problem(&self) -> Option<String> {
        None
    }
}

struct KeptHue {
    bridge: hue::Bridge,
    want: Mutex<BTreeMap<String, State>>,
}

impl HueOut for KeptHue {
    fn bridge(&self) -> &hue::Bridge {
        &self.bridge
    }

    fn set(&self, want: BTreeMap<String, State>) {
        *held(&self.want) = want;
    }

    fn set_area(&self, _: Option<String>) {}

    fn look(&self) {}

    fn lights(&self) -> Vec<hue::Light> {
        Vec::new()
    }

    fn areas(&self) -> Vec<hue::Area> {
        Vec::new()
    }

    fn is_streaming(&self) -> bool {
        false
    }

    fn problem(&self) -> Option<String> {
        None
    }
}

impl Devices for StandIns {
    fn usb(&self, _: usb::Kind, _: &str) -> Box<dyn UsbOut> {
        Box::new(KeptUsb { slots: Mutex::new(vec![0; 512]) })
    }

    fn midi_output(&self, name: &str) -> Result<Box<dyn MidiOut>, String> {
        Ok(Box::new(KeptMidi { name: name.to_string(), sent: self.midi.clone() }))
    }

    fn midi_source(&self) -> Result<Box<dyn MidiOut>, String> {
        Ok(Box::new(KeptMidi { name: midi::PORT_NAME.to_string(), sent: self.midi.clone() }))
    }

    fn hue(&self, bridge: hue::Bridge, _: Arc<AtomicBool>) -> Box<dyn HueOut> {
        Box::new(KeptHue { bridge, want: Mutex::default() })
    }

    fn pair_hue(&self, host: &str) -> Result<hue::Pairing, String> {
        hue::parse_host(host)?;
        let host = host.trim().to_string();
        Ok(hue::Pairing::done(hue::Bridge { id: format!("stand-in {host}"), name: "Stand-in bridge".into(), host, key: String::new(), certificate: String::new(), client_key: String::new(), area: None }))
    }

    fn serial_ports(&self) -> Vec<serial::PortInfo> {
        Vec::new()
    }

    fn midi_outputs(&self) -> Vec<String> {
        Vec::new()
    }

    fn take_midi(&self) -> Vec<(String, Vec<u8>)> {
        std::mem::take(&mut *held(&self.midi))
    }
}
