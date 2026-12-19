//! Sending: DMX levels 40 times a second over Art-Net, sACN or a USB
//! interface, OSC and MIDI fixtures' values and Philips Hue lights' states
//! as they change, and the OSC and MIDI Show Control a cue fires.
//!
//! DMX goes out continuously from its own thread, as desks do: receivers
//! hold the last levels they heard and give up on a source that goes quiet
//! for a few seconds. The console hands it each new frame of levels. A USB
//! interface has a thread of its own (`usb`), and so does each Hue bridge
//! (`hue`).

pub mod hue;
pub mod midi;
pub mod midi_out;
pub mod packets;
pub mod serial;
pub mod usb;

use std::collections::{BTreeMap, HashMap};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use crate::show::{OutputSettings, Protocol};

/// How often DMX is sent: under Art-Net's limit of 44 a second.
pub const DMX_INTERVAL: Duration = Duration::from_millis(25);

/// What the DMX thread sends.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Levels by universe, numbered from 1.
    pub universes: BTreeMap<u16, [u8; 512]>,
    pub protocol: Option<Protocol>,
    /// Empty: broadcast (Art-Net) or multicast (sACN).
    pub host: String,
    /// For a USB interface: its serial port, and the universe it sends.
    pub usb_port: String,
    pub usb_universe: u16,
}

/// Where DMX for `universe` (from 1) goes, and the universe number on the
/// wire: Art-Net counts from 0, sACN from 1. `host` is an IP address,
/// optionally with a port; empty is broadcast (255.255.255.255, sent on as
/// each network's own broadcast address) or multicast.
pub fn destination(protocol: Protocol, host: &str, universe: u16) -> Result<(SocketAddr, u16), String> {
    let (default_ip, port, number): (IpAddr, u16, u16) = match protocol {
        Protocol::ArtNet => (Ipv4Addr::BROADCAST.into(), packets::ARTNET_PORT, universe - 1),
        Protocol::Sacn => (packets::sacn_group(universe).into(), packets::SACN_PORT, universe),
        Protocol::UsbPro | Protocol::OpenDmx => return Err("a USB interface, not the network".into()),
    };
    let host = host.trim();
    let to = if host.is_empty() {
        SocketAddr::new(default_ip, port)
    } else if let Ok(ip) = host.parse::<IpAddr>() {
        SocketAddr::new(ip, port)
    } else {
        host.parse().map_err(|_| format!("not an IP address: {host}"))?
    };
    Ok((to, number))
}

#[derive(Default)]
struct Shared {
    frame: Frame,
    /// The last send's error, or none.
    error: Option<String>,
}

/// How long a MIDI output that could not be opened waits to be tried again.
const RETRY: Duration = Duration::from_secs(2);

/// OSC and MIDI fixtures: what was last sent, to send only changes, and
/// the MIDI outputs open.
#[derive(Default)]
struct Fixtures {
    osc: HashMap<(String, u16, String), f32>,
    midi: HashMap<(String, u8, u8), Vec<u8>>,
    ports: HashMap<String, Result<midi_out::MidiOut, (String, Instant)>>,
    /// Why an OSC destination or MIDI output is not being reached, by name.
    problems: BTreeMap<String, String>,
}

pub struct Output {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    socket: Option<UdpSocket>,
    midi: Result<midi::Out, String>,
    /// The USB interface sending, and which it is.
    usb: Mutex<Option<((usb::Kind, String), usb::Interface)>>,
    fixtures: Mutex<Fixtures>,
    /// The Philips Hue bridges paired, and whether their lights or problems
    /// have changed since last asked.
    hue: Vec<hue::Link>,
    hue_changed: Arc<AtomicBool>,
    /// Sends nothing (tests).
    silent: bool,
}

impl Output {
    /// Start the DMX thread and open the MIDI port.
    pub fn start() -> Self {
        let shared = Arc::new(Mutex::new(Shared::default()));
        let stop = Arc::new(AtomicBool::new(false));
        let socket = UdpSocket::bind("0.0.0.0:0").ok();
        if let Some(s) = &socket {
            let _ = s.set_broadcast(true);
        }
        let thread = socket.as_ref().and_then(|s| s.try_clone().ok()).map(|socket| {
            let (shared, stop) = (shared.clone(), stop.clone());
            std::thread::Builder::new().name("dmx-out".into()).spawn(move || run(socket, shared, stop)).expect("spawn the DMX thread")
        });
        Output { shared, stop, thread, socket, midi: midi::Out::open(), usb: Mutex::new(None), fixtures: Mutex::default(), hue: Vec::new(), hue_changed: Arc::default(), silent: false }
    }

    /// Output that sends nothing, for tests.
    pub fn silent() -> Self {
        Output {
            shared: Arc::default(),
            stop: Arc::default(),
            thread: None,
            socket: None,
            midi: Err("off".into()),
            usb: Mutex::new(None),
            fixtures: Mutex::default(),
            hue: Vec::new(),
            hue_changed: Arc::default(),
            silent: true,
        }
    }

    /// Sends nothing (a test's).
    pub fn is_silent(&self) -> bool {
        self.silent
    }

    /// The levels to send from now on.
    pub fn set_frame(&self, frame: Frame) {
        if !self.silent {
            self.drive_usb(&frame);
        }
        self.shared.lock().unwrap().frame = frame;
    }

    /// Start, change or stop the USB interface for `frame`, and hand it its
    /// universe.
    fn drive_usb(&self, frame: &Frame) {
        let mut usb = self.usb.lock().unwrap();
        let want = match frame.protocol {
            Some(Protocol::UsbPro) if !frame.usb_port.is_empty() => Some((usb::Kind::Pro, frame.usb_port.clone())),
            Some(Protocol::OpenDmx) if !frame.usb_port.is_empty() => Some((usb::Kind::OpenDmx, frame.usb_port.clone())),
            _ => None,
        };
        if usb.as_ref().map(|(k, _)| k) != want.as_ref() {
            *usb = want.map(|(kind, port)| ((kind, port.clone()), usb::Interface::start(kind, &port)));
        }
        if let Some((_, iface)) = usb.as_ref() {
            iface.set(frame.universes.get(&frame.usb_universe.max(1)).map_or(&[0u8; 512][..], |u| &u[..]));
        }
    }

    /// Send OSC and MIDI fixtures' values that changed since last time.
    pub fn send_fixtures(&self, osc: &[(String, u16, String, f32)], midi: &[(String, Vec<u8>)]) {
        if self.silent {
            return;
        }
        let mut f = self.fixtures.lock().unwrap();
        let mut problems = BTreeMap::new();
        for (host, port, path, v) in osc {
            let key = (host.clone(), *port, path.clone());
            if f.osc.get(&key) == Some(v) {
                continue;
            }
            let to = format!("{host}:{port}");
            let sent = self.socket.as_ref().ok_or_else(|| "no network socket".to_string()).and_then(|s| {
                let addr = to.to_socket_addrs().ok().and_then(|mut a| a.find(SocketAddr::is_ipv4)).ok_or_else(|| format!("{host} not found"))?;
                s.send_to(&packets::osc_message(path, &[packets::OscArg::Float(*v)]), addr).map(|_| ()).map_err(|e| e.to_string())
            });
            match sent {
                Ok(()) => {
                    f.osc.insert(key, *v);
                }
                Err(e) => {
                    problems.insert(to, e);
                }
            }
        }
        for (port, bytes) in midi {
            // A note's on and off are the same thing changing.
            let status = if bytes[0] & 0xe0 == 0x80 { 0x90 | (bytes[0] & 0x0f) } else { bytes[0] };
            let data = if matches!(bytes[0] & 0xf0, 0xc0 | 0xe0) { 0 } else { bytes.get(1).copied().unwrap_or(0) };
            let key = (port.clone(), status, data);
            if f.midi.get(&key) == Some(bytes) {
                continue;
            }
            let retry = matches!(f.ports.get(port), Some(Err((_, at))) if at.elapsed() >= RETRY);
            if retry || !f.ports.contains_key(port) {
                f.ports.insert(port.clone(), midi_out::MidiOut::open(port).map_err(|e| (e, Instant::now())));
            }
            let sent = match f.ports.get_mut(port) {
                Some(Ok(out)) => out.send(bytes),
                Some(Err((e, _))) => Err(e.clone()),
                None => Err("not open".into()),
            };
            match sent {
                Ok(()) => {
                    f.midi.insert(key, bytes.clone());
                }
                Err(e) => {
                    // Unplugged: opened again next time.
                    if matches!(f.ports.get(port), Some(Ok(_))) {
                        f.ports.insert(port.clone(), Err((e.clone(), Instant::now())));
                    }
                    problems.insert(port.clone(), e);
                }
            }
        }
        f.problems = problems;
    }

    /// The Hue bridges to send to. Those already connected stay so, and
    /// are told which of their entertainment areas to stream to.
    pub fn set_hue_bridges(&mut self, bridges: &[hue::Bridge]) {
        if self.silent {
            return;
        }
        let same = |l: &hue::Link, b: &hue::Bridge| hue::Bridge { area: None, ..l.bridge().clone() } == hue::Bridge { area: None, ..b.clone() };
        self.hue.retain(|l| bridges.iter().any(|b| same(l, b)));
        for b in bridges {
            match self.hue.iter().find(|l| same(l, b)) {
                Some(l) => l.set_area(b.area.clone()),
                None => self.hue.push(hue::Link::start(b.clone(), self.hue_changed.clone())),
            }
        }
        self.hue_changed.store(true, Ordering::Relaxed);
    }

    /// What Hue lights should show: (bridge, light, state).
    pub fn send_hue(&self, states: &[(String, String, airsplice_fixture::hue::State)]) {
        // After `send_fixtures`, which starts the problems afresh.
        if !self.silent && states.iter().any(|(b, ..)| !self.hue.iter().any(|l| l.bridge().id == *b)) {
            self.fixtures.lock().unwrap().problems.insert("Hue".into(), "a patched light's bridge is not paired with this computer".into());
        }
        for link in &self.hue {
            link.set(states.iter().filter(|(b, ..)| *b == link.bridge().id).map(|(_, l, s)| (l.clone(), *s)).collect());
        }
    }

    /// Look for the bridges' lights again.
    pub fn look_for_hue_lights(&self) {
        self.hue.iter().for_each(hue::Link::look);
    }

    /// The lights on each bridge, by its id.
    pub fn hue_lights(&self) -> Vec<(String, hue::Light)> {
        self.hue.iter().flat_map(|l| l.lights().into_iter().map(|light| (l.bridge().id.clone(), light))).collect()
    }

    /// The entertainment areas on each bridge, by its id.
    pub fn hue_areas(&self) -> Vec<(String, hue::Area)> {
        self.hue.iter().flat_map(|l| l.areas().into_iter().map(|a| (l.bridge().id.clone(), a))).collect()
    }

    /// Whether a bridge is being streamed to.
    pub fn hue_streaming(&self, bridge: &str) -> bool {
        self.hue.iter().any(|l| l.bridge().id == bridge && l.is_streaming())
    }

    /// Why a bridge, or a light on it, is not reached.
    pub fn hue_problem(&self, bridge: &str) -> Option<String> {
        self.hue.iter().find(|l| l.bridge().id == bridge).and_then(hue::Link::problem)
    }

    /// Whether the bridges' lights or problems changed since last asked.
    pub fn hue_changed(&self) -> bool {
        self.hue_changed.swap(false, Ordering::Relaxed)
    }

    /// Why OSC destinations, MIDI outputs or Hue bridges fixtures use are
    /// not reached.
    pub fn fixture_problems(&self) -> BTreeMap<String, String> {
        let mut problems = self.fixtures.lock().unwrap().problems.clone();
        problems.extend(self.hue.iter().filter_map(|l| Some((l.bridge().name.clone(), l.problem()?))));
        problems
    }

    pub fn frame(&self) -> Frame {
        self.shared.lock().unwrap().frame.clone()
    }

    /// Why DMX is not going out, if it is not.
    pub fn dmx_error(&self) -> Option<String> {
        if let Some((_, iface)) = self.usb.lock().unwrap().as_ref() {
            return iface.problem();
        }
        let frame_usb = self.shared.lock().unwrap().frame.protocol.is_some_and(Protocol::is_usb);
        if frame_usb && !self.silent {
            return Some("choose the interface's port in the settings".into());
        }
        if self.socket.is_none() {
            return Some("no network socket".into());
        }
        self.shared.lock().unwrap().error.clone()
    }

    /// Send a cue's OSC text; what was sent, for the status bar.
    pub fn send_osc(&self, settings: &OutputSettings, text: &str) -> Result<String, String> {
        let messages = packets::parse_osc(text)?;
        let socket = self.socket.as_ref().ok_or("no network socket")?;
        let to = format!("{}:{}", settings.osc_host.trim(), settings.osc_port);
        for (address, args) in &messages {
            socket.send_to(&packets::osc_message(address, args), &to).map_err(|e| format!("OSC to {to}: {e}"))?;
        }
        Ok(messages.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>().join(", "))
    }

    /// Send a cue's MIDI Show Control text.
    pub fn send_msc(&mut self, settings: &OutputSettings, text: &str) -> Result<String, String> {
        let message = packets::parse_msc(text, settings.msc_device, settings.msc_format.byte())?;
        let midi = self.midi.as_mut().map_err(|e| e.clone())?;
        midi.send(&message)?;
        Ok(text.trim().to_uppercase())
    }

    /// The MIDI port's name, or why there is none.
    pub fn midi_status(&self) -> Result<&'static str, String> {
        self.midi.as_ref().map(|_| midi::PORT_NAME).map_err(|e| e.clone())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

/// Each network's broadcast address, as desks broadcast Art-Net: the
/// all-ones address 255.255.255.255 is not delivered back to this
/// computer on macOS, so a receiver here (airsplice-player) would miss it.
/// Loopback when there is no network.
pub fn broadcast_addresses() -> Vec<Ipv4Addr> {
    let mut out: Vec<Ipv4Addr> = if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter(|i| !i.is_loopback())
        .filter_map(|i| match i.addr {
            if_addrs::IfAddr::V4(v4) => v4.broadcast,
            _ => None,
        })
        .collect();
    out.sort();
    out.dedup();
    if out.is_empty() {
        out.push(Ipv4Addr::LOCALHOST);
    }
    out
}

fn run(socket: UdpSocket, shared: Arc<Mutex<Shared>>, stop: Arc<AtomicBool>) {
    let mut sequence: u8 = 0;
    let mut last = Frame::default();
    let mut broadcasts = broadcast_addresses();
    let mut looked = Instant::now();
    let send = |frame: &Frame, sequence: u8, terminated: bool, broadcasts: &[Ipv4Addr]| -> Option<String> {
        // A USB interface has its own thread.
        let protocol = frame.protocol.filter(|p| !p.is_usb())?;
        for (universe, slots) in &frame.universes {
            let (to, number) = match destination(protocol, &frame.host, *universe) {
                Ok(d) => d,
                Err(e) => return Some(e),
            };
            let packet = match protocol {
                Protocol::Sacn => packets::sacn(number, sequence, slots, terminated),
                _ => packets::artnet(number, sequence, slots),
            };
            let targets: Vec<SocketAddr> = if to.ip() == IpAddr::V4(Ipv4Addr::BROADCAST) {
                broadcasts.iter().map(|ip| SocketAddr::new((*ip).into(), to.port())).collect()
            } else {
                vec![to]
            };
            for to in targets {
                if let Err(e) = socket.send_to(&packet, to) {
                    return Some(format!("{} to {to}: {e}", protocol.label()));
                }
            }
        }
        None
    };
    while !stop.load(Ordering::Relaxed) {
        // Networks come and go (Wi-Fi, a cable plugged in).
        if looked.elapsed() > Duration::from_secs(2) {
            broadcasts = broadcast_addresses();
            looked = Instant::now();
        }
        let frame = shared.lock().unwrap().frame.clone();
        // sACN universes no longer sent are let go of straight away.
        if last.protocol == Some(Protocol::Sacn) && (frame.protocol != last.protocol || frame.host != last.host) {
            send(&last, sequence, true, &broadcasts);
        }
        // Sequence numbers start at 1: Art-Net's 0 means none.
        sequence = sequence.wrapping_add(1).max(1);
        let error = send(&frame, sequence, false, &broadcasts);
        shared.lock().unwrap().error = error;
        last = frame;
        std::thread::sleep(DMX_INTERVAL);
    }
    if last.protocol == Some(Protocol::Sacn) {
        for _ in 0..3 {
            send(&last, sequence.wrapping_add(1).max(1), true, &broadcasts);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn universes_go_where_each_protocol_expects() {
        assert_eq!(destination(Protocol::ArtNet, "", 1), Ok(("255.255.255.255:6454".parse().unwrap(), 0)));
        assert_eq!(destination(Protocol::Sacn, "", 2), Ok(("239.255.0.2:5568".parse().unwrap(), 2)));
        assert_eq!(destination(Protocol::Sacn, " 10.0.0.5 ", 2), Ok(("10.0.0.5:5568".parse().unwrap(), 2)));
        assert_eq!(destination(Protocol::ArtNet, "127.0.0.1:7000", 1), Ok(("127.0.0.1:7000".parse().unwrap(), 0)));
        assert!(destination(Protocol::ArtNet, "desk", 1).is_err());
    }

    #[test]
    fn broadcast_goes_to_each_network() {
        let all = broadcast_addresses();
        assert!(!all.is_empty());
        assert!(all.iter().all(|ip| *ip != Ipv4Addr::BROADCAST), "{all:?}");
    }

    #[test]
    fn dmx_goes_out_continuously_to_a_receiver() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let port = receiver.local_addr().unwrap().port();
        let output = Output::start();
        let mut slots = [0u8; 512];
        slots[0] = 200;
        // On its own port, so nothing reaches a real receiver on this
        // computer (such as a running airsplice-player).
        output.set_frame(Frame { universes: [(2, slots)].into(), protocol: Some(Protocol::ArtNet), host: format!("127.0.0.1:{port}"), ..Frame::default() });
        let mut buf = [0u8; 600];
        let mut sequences = Vec::new();
        while sequences.len() < 3 {
            let (n, _) = receiver.recv_from(&mut buf).unwrap();
            assert_eq!((n, buf[14], buf[18]), (530, 1, 200), "universe 2 is Art-Net 1");
            sequences.push(buf[12]);
        }
        assert!(sequences.windows(2).all(|w| w[1] == w[0].wrapping_add(1).max(1)), "{sequences:?}");
        assert_eq!(output.dmx_error(), None);
    }

    #[test]
    fn a_cues_osc_reaches_its_target() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let settings = OutputSettings { osc_port: receiver.local_addr().unwrap().port(), ..OutputSettings::default() };
        let output = Output::start();
        assert_eq!(output.send_osc(&settings, "/airsplice/clip/2; /b 1"), Ok("/airsplice/clip/2, /b".into()));
        let mut buf = [0u8; 64];
        let (n, _) = receiver.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], packets::osc_message("/airsplice/clip/2", &[]).as_slice());
        assert!(output.send_osc(&settings, "nope").is_err());
    }

    #[test]
    fn osc_fixtures_are_sent_their_values_when_they_change() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let port = receiver.local_addr().unwrap().port();
        let output = Output::start();
        let osc = vec![("127.0.0.1".to_string(), port, "/haze".to_string(), 0.5f32)];
        output.send_fixtures(&osc, &[]);
        let mut buf = [0u8; 64];
        let (n, _) = receiver.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], packets::osc_message("/haze", &[packets::OscArg::Float(0.5)]).as_slice());
        // The same value again: nothing sent.
        output.send_fixtures(&osc, &[]);
        assert!(receiver.recv_from(&mut buf).is_err());
        assert!(output.fixture_problems().is_empty());
        output.send_fixtures(&[], &[("No such output".into(), vec![0xb0, 7, 1])]);
        assert!(output.fixture_problems().contains_key("No such output"));
        output.send_hue(&[("a bridge".into(), "a light".into(), Default::default())]);
        assert!(output.fixture_problems().contains_key("Hue"));
    }
}
