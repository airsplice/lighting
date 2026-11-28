//! Sending: DMX levels 40 times a second over Art-Net or sACN, and the OSC
//! and MIDI Show Control a cue fires.
//!
//! DMX goes out continuously from its own thread, as desks do: receivers
//! hold the last levels they heard and give up on a source that goes quiet
//! for a few seconds. The console hands it each new frame of levels.

pub mod midi;
pub mod packets;

use std::collections::BTreeMap;
use std::net::{IpAddr, Ipv4Addr, SocketAddr, UdpSocket};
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
}

/// Where DMX for `universe` (from 1) goes, and the universe number on the
/// wire: Art-Net counts from 0, sACN from 1. `host` is an IP address,
/// optionally with a port; empty is broadcast (255.255.255.255, sent on as
/// each network's own broadcast address) or multicast.
pub fn destination(protocol: Protocol, host: &str, universe: u16) -> Result<(SocketAddr, u16), String> {
    let (default_ip, port, number): (IpAddr, u16, u16) = match protocol {
        Protocol::ArtNet => (Ipv4Addr::BROADCAST.into(), packets::ARTNET_PORT, universe - 1),
        Protocol::Sacn => (packets::sacn_group(universe).into(), packets::SACN_PORT, universe),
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

pub struct Output {
    shared: Arc<Mutex<Shared>>,
    stop: Arc<AtomicBool>,
    thread: Option<std::thread::JoinHandle<()>>,
    socket: Option<UdpSocket>,
    midi: Result<midi::Out, String>,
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
        Output { shared, stop, thread, socket, midi: midi::Out::open() }
    }

    /// Output that sends nothing, for tests.
    pub fn silent() -> Self {
        Output { shared: Arc::default(), stop: Arc::default(), thread: None, socket: None, midi: Err("off".into()) }
    }

    /// The levels to send from now on.
    pub fn set_frame(&self, frame: Frame) {
        self.shared.lock().unwrap().frame = frame;
    }

    pub fn frame(&self) -> Frame {
        self.shared.lock().unwrap().frame.clone()
    }

    /// Why DMX is not going out, if it is not.
    pub fn dmx_error(&self) -> Option<String> {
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
        let protocol = frame.protocol?;
        for (universe, slots) in &frame.universes {
            let (to, number) = match destination(protocol, &frame.host, *universe) {
                Ok(d) => d,
                Err(e) => return Some(e),
            };
            let packet = match protocol {
                Protocol::ArtNet => packets::artnet(number, sequence, slots),
                Protocol::Sacn => packets::sacn(number, sequence, slots, terminated),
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
        output.set_frame(Frame { universes: [(2, slots)].into(), protocol: Some(Protocol::ArtNet), host: format!("127.0.0.1:{port}") });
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
}
