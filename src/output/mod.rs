//! Sending: DMX levels 40 times a second over Art-Net, sACN or a USB
//! interface, OSC and MIDI fixtures' values and Philips Hue lights' states
//! as they change, and the OSC and MIDI Show Control a cue fires.
//!
//! DMX goes out continuously from its own thread, as desks do: receivers
//! hold the last levels they heard and give up on a source that goes quiet
//! for a few seconds. Before each send the thread asks whoever drives it
//! (`Output::drive`: playback) for the levels at that moment, so what is
//! on the wire never waits for the window. Nothing that can wait is done
//! on that thread: fixtures' OSC and MIDI and what a cue fires, which may
//! look a host name up or wait on a MIDI port, go out from a thread beside
//! it (`Wire::set_values`, `Wire::later`). A USB interface has a thread of
//! its own (`usb`), and so does each Hue bridge (`hue`).
//! Those devices, and MIDI, are opened through the `devices::Devices` the
//! output was made with: the real ones, or a manual output's stand-ins.

pub mod cid;
pub mod devices;
pub mod hue;
pub mod midi;
pub mod serial;
pub mod usb;

use std::collections::{BTreeMap, HashMap, VecDeque};
use std::net::{IpAddr, Ipv4Addr, SocketAddr, ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use airsplice_remote::{msc, osc};

use crate::show::{OutputSettings, Protocol};

use devices::{Devices, HueOut, MidiOut, UsbOut};

/// Who a console with component id `cid` says it is in the sACN packets it
/// sends: that id (see `cid`), its name and sACN's default priority.
pub fn sacn_source(cid: [u8; 16]) -> airsplice_dmx::SacnSource<'static> {
    airsplice_dmx::SacnSource { cid, name: "Airsplice Lighting", priority: 100 }
}

/// How often DMX is sent: under Art-Net's limit of 44 a second.
pub const DMX_INTERVAL: Duration = Duration::from_millis(25);

/// How long the DMX thread may go without sending before it is said to be
/// stuck: forty intervals, well before receivers give up on the source
/// (sACN's is 2.5 s), and long past any send that is merely slow.
const STALLED: Duration = Duration::from_secs(1);

/// What the DMX thread sends.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Frame {
    /// Levels by universe, numbered from 1.
    pub universes: BTreeMap<u16, [u8; 512]>,
    pub protocol: Option<Protocol>,
    /// Empty: broadcast (Art-Net) or multicast (sACN).
    pub host: String,
    /// The network interface broadcast and multicast go out of, by name or
    /// IPv4 address; empty for every network (broadcast) or the system's
    /// choice (multicast).
    pub interface: String,
    /// For a USB interface: its serial port, and the universe it sends.
    pub usb_port: String,
    pub usb_universe: u16,
}

/// Where DMX for `universe` (from 1) goes, and the universe number on the
/// wire: Art-Net counts from 0, sACN from 1. `host` is an IP address,
/// optionally with a port; empty is broadcast (255.255.255.255, sent on as
/// each network's own broadcast address) or multicast.
pub fn destination(protocol: Protocol, host: &str, universe: u16) -> Result<(SocketAddr, u16), String> {
    if !protocol.is_usb() && !(1..=protocol.max_universe()).contains(&universe) {
        return Err(format!("universe {universe} is not one {} can send: 1 to {}", protocol.label(), protocol.max_universe()));
    }
    let (default_ip, port, number): (IpAddr, u16, u16) = match protocol {
        Protocol::ArtNet => (Ipv4Addr::BROADCAST.into(), airsplice_dmx::ARTNET_PORT, universe.checked_sub(1).ok_or("universes start at 1")?),
        Protocol::Sacn => (airsplice_dmx::sacn_group(universe).into(), airsplice_dmx::SACN_PORT, universe),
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

/// A lock, even if the thread that held it panicked: what these guard is
/// plain data a half-finished update cannot corrupt, and the console must
/// stay up to report that a thread died.
fn held<T>(m: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    m.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
}

/// Says that a thread ended while the output was still running (it
/// panicked), by setting its flag when it is dropped.
struct Alive<'a> {
    flag: &'a AtomicBool,
    stop: &'a AtomicBool,
}

impl Drop for Alive<'_> {
    fn drop(&mut self) {
        if !self.stop.load(Ordering::Relaxed) {
            self.flag.store(true, Ordering::Release);
        }
    }
}

#[derive(Default)]
struct Shared {
    frame: Frame,
    /// The last send's error, or none.
    error: Option<String>,
}

/// How long a MIDI output that could not be opened waits to be tried again.
const RETRY: Duration = Duration::from_secs(2);

/// How long an OSC value that has not changed waits before it is sent
/// again: UDP loses datagrams, and a receiver that restarted knows nothing.
/// Each value is one small datagram every ten seconds, and at most
/// `RESEND_MOST` go in one call, so a big rig's are spread over the ticks.
const RESEND: Duration = Duration::from_secs(10);
const RESEND_MOST: usize = 32;

/// How long a host name's address is kept, and how long a name that did
/// not resolve is left alone before it is tried again: a show network often
/// has no DNS, and each failed lookup can take seconds.
const NAME_KEPT: Duration = Duration::from_secs(60);
const NAME_FAILED: Duration = Duration::from_secs(10);

/// Host names looked up, by name and port, with when. Behind its own lock,
/// so a lookup never holds up what is sent meanwhile.
struct Names {
    found: HashMap<(String, u16), (Result<SocketAddr, String>, Instant)>,
    kept: Duration,
    failed: Duration,
    /// How a name is looked up: the system's resolver, or a test's.
    lookup: fn(&str) -> Option<SocketAddr>,
}

impl Default for Names {
    fn default() -> Self {
        Names { found: HashMap::new(), kept: NAME_KEPT, failed: NAME_FAILED, lookup: |to| to.to_socket_addrs().ok().and_then(|mut a| a.find(SocketAddr::is_ipv4)) }
    }
}

/// OSC and MIDI fixtures: what was last sent, to send only changes, and
/// the MIDI outputs open.
struct Fixtures {
    /// The value last sent, and when.
    osc: HashMap<(String, u16, String), (f32, Instant)>,
    resend: Duration,
    midi: HashMap<MidiKey, Vec<u8>>,
    ports: HashMap<String, Result<Box<dyn MidiOut>, Failed>>,
    /// Why an OSC destination or MIDI output is not being reached, by name.
    problems: BTreeMap<String, String>,
}

/// Why a MIDI output could not be opened or sent to, and when.
type Failed = (String, Instant);

/// A USB interface's kind and port, and the interface.
type UsbOpen = ((usb::Kind, String), Box<dyn UsbOut>);

/// A MIDI output, a message's status and its first data byte: what a
/// later message replaces.
type MidiKey = (String, u8, u8);

impl Default for Fixtures {
    fn default() -> Self {
        Fixtures { osc: HashMap::new(), resend: RESEND, midi: HashMap::new(), ports: HashMap::new(), problems: BTreeMap::new() }
    }
}

impl Fixtures {
    /// A MIDI output was opened again: it knows nothing of what was sent
    /// to the one before, so everything for it is sent afresh.
    fn forget_port(&mut self, port: &str) {
        self.midi.retain(|k, _| k.0 != port);
    }
}

/// What the DMX thread runs before each send, to be given the levels to
/// send (`Wire::set_frame`) as they are at that moment.
type Driver = Box<dyn FnMut(&Wire) + Send>;

/// Something to send that may take a while (`Wire::later`).
type Job = Box<dyn FnOnce(&Wire) + Send>;

/// OSC fixtures' values (host, port, address, value), MIDI fixtures'
/// messages (output, message) and Hue lights' states (bridge, light,
/// state).
type Values = (Vec<(String, u16, String, f32)>, Vec<(String, Vec<u8>)>, Vec<(String, String, airsplice_fixture::hue::State)>);

/// What waits for the thread beside the DMX thread.
#[derive(Default)]
struct Side {
    /// In the order they were asked for.
    jobs: VecDeque<Job>,
    /// The newest only: values not sent before newer ones came are not
    /// worth sending.
    values: Option<Values>,
    /// A job, or values, taken from here are being sent.
    jobs_busy: bool,
    values_busy: bool,
}

/// Where datagrams go: a UDP socket, or (`Output::manual`) a list kept for
/// whoever asks, so a test reads the bytes that would be on the wire
/// without a socket.
enum Net {
    None,
    Udp(UdpSocket),
    Kept(Mutex<Vec<(SocketAddr, Vec<u8>)>>),
}

impl Net {
    fn send_to(&self, bytes: &[u8], to: SocketAddr) -> Result<(), String> {
        match self {
            Net::None => Err("no network socket".into()),
            Net::Udp(socket) => socket.send_to(bytes, to).map(drop).map_err(|e| e.to_string()),
            Net::Kept(sent) => {
                held(sent).push((to, bytes.to_vec()));
                Ok(())
            }
        }
    }

    fn is_none(&self) -> bool {
        matches!(self, Net::None)
    }

    /// Send multicast out of the interface with address `from` from now
    /// on (unspecified: the system's choice).
    fn multicast_from(&self, from: Ipv4Addr) -> std::io::Result<()> {
        match self {
            Net::Udp(socket) => socket2::SockRef::from(socket).set_multicast_if_v4(&from),
            _ => Ok(()),
        }
    }
}

/// The output and its threads. Everything that sends is in `Wire`, which
/// this derefs to.
pub struct Output {
    wire: Arc<Wire>,
    thread: Option<std::thread::JoinHandle<()>>,
    /// The threads beside it, for what may take a while to send: cues'
    /// triggers on one and fixtures' values on the other, so a cue's host
    /// name being looked up never holds fixtures' values back.
    beside: Vec<std::thread::JoinHandle<()>>,
}

/// Everything that sends, shared between the console and the DMX thread:
/// each part is behind its own lock, held only while it is used.
pub struct Wire {
    shared: Mutex<Shared>,
    stop: AtomicBool,
    /// The DMX thread, or the thread beside it, ended before the output
    /// was stopped.
    dmx_dead: AtomicBool,
    beside_dead: AtomicBool,
    /// When the DMX thread last went round its loop, in milliseconds from
    /// `started`, and how long it may go without before it is stuck: a
    /// thread that is alive but held up (a driver that waits, a send the
    /// system will not finish) sends nothing, and is not dead.
    started: Instant,
    beat: AtomicU64,
    stalled_after: AtomicU64,
    net: Net,
    /// What the DMX thread keeps from one send to the next.
    sender: Mutex<Sender>,
    /// This console's sACN component id.
    cid: [u8; 16],
    midi: Mutex<Result<Box<dyn MidiOut>, String>>,
    /// The USB interface sending, and which it is.
    usb: Mutex<Option<UsbOpen>>,
    fixtures: Mutex<Fixtures>,
    names: Mutex<Names>,
    /// The Philips Hue bridges paired, and whether their lights or problems
    /// have changed since last asked.
    hue: Mutex<Vec<Box<dyn HueOut>>>,
    hue_changed: Arc<AtomicBool>,
    driver: Mutex<Option<Driver>>,
    side: Mutex<Side>,
    side_wake: Condvar,
    /// There is a thread beside the DMX thread; without, what would be
    /// its work is done at once by whoever asks.
    beside: bool,
    /// What opens USB interfaces, MIDI outputs and Hue bridges: the real
    /// ones, or a manual output's stand-ins.
    devices: Box<dyn Devices>,
}

impl std::ops::Deref for Output {
    type Target = Wire;

    fn deref(&self) -> &Wire {
        &self.wire
    }
}

impl Output {
    /// Start the DMX thread and open the MIDI port, as a new sACN source.
    pub fn start() -> Self {
        Self::start_as(cid::make())
    }

    /// `start`, as the sACN source with component id `cid`.
    pub fn start_as(cid: [u8; 16]) -> Self {
        let socket = UdpSocket::bind("0.0.0.0:0").ok();
        if let Some(s) = &socket {
            let _ = s.set_broadcast(true);
        }
        let net = socket.map_or(Net::None, Net::Udp);
        let devices: Box<dyn Devices> = Box::new(devices::Real);
        let wire = Arc::new(Wire { net, cid, midi: Mutex::new(devices.midi_source()), devices, beside: true, ..Wire::bare() });
        wire.beat();
        let theirs = wire.clone();
        // With no socket too: a USB interface is still given its levels.
        let thread = std::thread::Builder::new().name("dmx-out".into()).spawn(move || {
            let _alive = Alive { flag: &theirs.dmx_dead, stop: &theirs.stop };
            run(&theirs)
        }).expect("spawn the DMX thread");
        let theirs = wire.clone();
        let values = std::thread::Builder::new().name("dmx-beside".into()).spawn(move || {
            let _alive = Alive { flag: &theirs.beside_dead, stop: &theirs.stop };
            run_beside(&theirs, false)
        }).expect("spawn the thread beside the DMX thread");
        let theirs = wire.clone();
        let jobs = std::thread::Builder::new().name("dmx-cues".into()).spawn(move || {
            let _alive = Alive { flag: &theirs.beside_dead, stop: &theirs.stop };
            run_beside(&theirs, true)
        }).expect("spawn the thread for cues' triggers");
        Output { wire, thread: Some(thread), beside: vec![values, jobs] }
    }

    /// Output with no threads, for tests: what it would put on the network
    /// is kept (`take_sent`) instead of sent, DMX whenever `send_now` is
    /// called, as the DMX thread would at each interval. Its devices are
    /// stand-ins (`devices::StandIns`): MIDI is kept (`take_midi`), and no
    /// interface, port or bridge is opened. Host names are never looked
    /// up: a name is not found.
    pub fn manual() -> Self {
        let devices: Box<dyn Devices> = Box::new(devices::StandIns::default());
        let wire = Wire { net: Net::Kept(Mutex::default()), midi: Mutex::new(devices.midi_source()), devices, ..Wire::bare() };
        held(&wire.names).lookup = |_| None;
        Output { wire: Arc::new(wire), thread: None, beside: Vec::new() }
    }

    /// Have the DMX thread run `driver` before each send, every
    /// `DMX_INTERVAL`, from now on: it is what calls `set_frame`.
    pub fn drive(&self, driver: impl FnMut(&Wire) + Send + 'static) {
        *held(&self.driver) = Some(Box::new(driver));
    }
}

impl Wire {
    /// With nothing open to send through.
    fn bare() -> Self {
        Wire {
            shared: Mutex::default(),
            stop: AtomicBool::new(false),
            dmx_dead: AtomicBool::new(false),
            beside_dead: AtomicBool::new(false),
            started: Instant::now(),
            beat: AtomicU64::new(0),
            stalled_after: AtomicU64::new(STALLED.as_millis() as u64),
            net: Net::None,
            sender: Mutex::new(Sender::new()),
            cid: [0; 16],
            midi: Mutex::new(Err("off".into())),
            usb: Mutex::new(None),
            fixtures: Mutex::default(),
            names: Mutex::default(),
            hue: Mutex::default(),
            hue_changed: Arc::default(),
            driver: Mutex::new(None),
            side: Mutex::default(),
            side_wake: Condvar::new(),
            beside: false,
            devices: Box::new(devices::StandIns::default()),
        }
    }

    /// Do `job`, which sends something and may take a while, off this
    /// thread: after the jobs asked for before it, on the thread beside the
    /// DMX thread. With no such thread (tests), now.
    pub fn later(&self, job: impl FnOnce(&Wire) + Send + 'static) {
        if !self.beside {
            return job(self);
        }
        held(&self.side).jobs.push_back(Box::new(job));
        self.side_wake.notify_all();
    }

    /// What OSC and MIDI fixtures and Hue lights should show from now on
    /// (`send_fixtures`, `send_hue`), sent off this thread as `later` does.
    pub fn set_values(&self, osc: Vec<(String, u16, String, f32)>, midi: Vec<(String, Vec<u8>)>, hue: Vec<(String, String, airsplice_fixture::hue::State)>) {
        if !self.beside {
            self.send_fixtures(&osc, &midi);
            self.send_hue(&hue);
            return;
        }
        held(&self.side).values = Some((osc, midi, hue));
        self.side_wake.notify_all();
    }

    /// Wait until everything handed to `later` and `set_values` so far has
    /// been sent.
    #[cfg(test)]
    pub fn sent(&self) {
        loop {
            let side = held(&self.side);
            if side.jobs.is_empty() && side.values.is_none() && !side.jobs_busy && !side.values_busy {
                return;
            }
            drop(side);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// The serial ports there are to choose for a USB interface.
    pub fn serial_ports(&self) -> Vec<serial::PortInfo> {
        self.devices.serial_ports()
    }

    /// The MIDI outputs there are to choose for MIDI fixtures.
    pub fn midi_outputs(&self) -> Vec<String> {
        self.devices.midi_outputs()
    }

    /// Pair with the Hue bridge at `host`.
    pub fn pair_hue(&self, host: &str) -> Result<hue::Pairing, String> {
        self.devices.pair_hue(host)
    }

    /// The MIDI messages a manual output's stand-ins were given since last
    /// asked, in order, each with the output's name.
    pub fn take_midi(&self) -> Vec<(String, Vec<u8>)> {
        self.devices.take_midi()
    }

    /// Send DMX now, as the DMX thread does at each interval: for a manual
    /// output, which has no such thread.
    pub fn send_now(&self) {
        held(&self.sender).interval(self);
    }

    /// The datagrams a manual output would have sent since last asked, in
    /// order, each with where it would have gone.
    pub fn take_sent(&self) -> Vec<(SocketAddr, Vec<u8>)> {
        match &self.net {
            Net::Kept(sent) => std::mem::take(&mut *held(sent)),
            _ => Vec::new(),
        }
    }

    /// There is a DMX thread, which steps whoever drives it; without one
    /// (a test's output), whoever holds the output steps playback itself.
    pub fn has_thread(&self) -> bool {
        self.beside
    }

    /// The levels to send from now on.
    pub fn set_frame(&self, frame: Frame) {
        self.drive_usb(&frame);
        held(&self.shared).frame = frame;
    }

    /// Start, change or stop the USB interface for `frame`, and hand it its
    /// universe.
    fn drive_usb(&self, frame: &Frame) {
        let mut usb = held(&self.usb);
        let want = match frame.protocol {
            Some(Protocol::UsbPro) if !frame.usb_port.is_empty() => Some((usb::Kind::Pro, frame.usb_port.clone())),
            Some(Protocol::OpenDmx) if !frame.usb_port.is_empty() => Some((usb::Kind::OpenDmx, frame.usb_port.clone())),
            _ => None,
        };
        if usb.as_ref().map(|(k, _)| k) != want.as_ref() {
            let old = std::mem::replace(&mut *usb, want.map(|(kind, port)| ((kind, port.clone()), self.devices.usb(kind, &port))));
            // Dropping an interface waits for its thread to let go of the
            // port: not here, on the DMX thread, which has time to keep.
            if let Some(old) = old {
                let _ = std::thread::Builder::new().name("dmx usb close".into()).spawn(move || drop(old));
            }
        }
        if let Some((_, iface)) = usb.as_ref() {
            iface.set(frame.universes.get(&frame.usb_universe.max(1)).map_or(&[0u8; 512][..], |u| &u[..]));
        }
    }

    /// Where OSC for `host` goes: an IP address as it is, a name looked up
    /// once, its answer kept for a minute, and a failure for ten seconds,
    /// so a name that does not resolve is not asked for at every step.
    fn resolve(&self, host: &str, port: u16) -> Result<SocketAddr, String> {
        let lookup = held(&self.names).lookup;
        self.resolve_with(host, port, lookup)
    }

    /// Look host names up with `lookup` from now on (a test's resolver).
    #[cfg(test)]
    pub fn look_names_up_with(&self, lookup: fn(&str) -> Option<SocketAddr>) {
        held(&self.names).lookup = lookup;
    }

    fn resolve_with(&self, host: &str, port: u16, lookup: impl FnOnce(&str) -> Option<SocketAddr>) -> Result<SocketAddr, String> {
        if let Ok(ip) = host.parse::<IpAddr>() {
            return Ok(SocketAddr::new(ip, port));
        }
        let key = (host.to_string(), port);
        {
            let names = held(&self.names);
            if let Some((found, at)) = names.found.get(&key)
                && at.elapsed() < if found.is_ok() { names.kept } else { names.failed }
            {
                return found.clone();
            }
        }
        // Not holding the lock: a lookup can take seconds.
        let found = lookup(&format!("{host}:{port}")).ok_or_else(|| format!("{host} not found"));
        held(&self.names).found.insert(key, (found.clone(), Instant::now()));
        found
    }

    /// Send OSC and MIDI fixtures' values that changed since last time.
    pub fn send_fixtures(&self, osc: &[(String, u16, String, f32)], midi: &[(String, Vec<u8>)]) {
        let mut f = held(&self.fixtures);
        let mut problems = BTreeMap::new();
        let mut resent = 0;
        for (host, port, path, v) in osc {
            let key = (host.clone(), *port, path.clone());
            if let Some((was, at)) = f.osc.get(&key)
                && was == v
            {
                // Unchanged: sent again only when it has been quiet a long while.
                if at.elapsed() < f.resend || resent >= RESEND_MOST {
                    continue;
                }
                resent += 1;
            }
            let to = format!("{host}:{port}");
            let sent = if self.net.is_none() {
                Err("no network socket".to_string())
            } else {
                self.resolve(host, *port).and_then(|addr| self.net.send_to(&osc::message(path, &[osc::OscType::Float(*v)]), addr))
            };
            match sent {
                Ok(()) => {
                    f.osc.insert(key, (*v, Instant::now()));
                }
                Err(e) => {
                    problems.insert(to, e);
                }
            }
        }
        // A port opened again (it was missing or unplugged) is sent what it
        // should be showing, even though that has not changed.
        for port in midi.iter().map(|(p, _)| p).collect::<std::collections::BTreeSet<_>>() {
            let retry = matches!(f.ports.get(port), Some(Err((_, at))) if at.elapsed() >= RETRY);
            if retry || !f.ports.contains_key(port) {
                let opened = self.devices.midi_output(port).map_err(|e| (e, Instant::now()));
                if opened.is_ok() {
                    f.forget_port(port);
                }
                f.ports.insert(port.clone(), opened);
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

    /// What OSC and MIDI fixtures were last sent is forgotten, so what they
    /// should show is sent afresh: another show was put in place, and its
    /// fixtures may have the same hosts and numbers as the last show's with
    /// other values, or none that this remembers right.
    pub fn forget_fixtures(&self) {
        let mut f = held(&self.fixtures);
        f.osc.clear();
        f.midi.clear();
    }

    /// The Hue bridges to send to. Those already connected stay so, and
    /// are told which of their entertainment areas to stream to.
    pub fn set_hue_bridges(&self, bridges: &[hue::Bridge]) {
        let same = |l: &dyn HueOut, b: &hue::Bridge| hue::Bridge { area: None, ..l.bridge().clone() } == hue::Bridge { area: None, ..b.clone() };
        let mut hue = held(&self.hue);
        hue.retain(|l| bridges.iter().any(|b| same(&**l, b)));
        for b in bridges {
            match hue.iter().find(|l| same(&***l, b)) {
                Some(l) => l.set_area(b.area.clone()),
                None => hue.push(self.devices.hue(b.clone(), self.hue_changed.clone())),
            }
        }
        self.hue_changed.store(true, Ordering::Relaxed);
    }

    /// What Hue lights should show: (bridge, light, state).
    pub fn send_hue(&self, states: &[(String, String, airsplice_fixture::hue::State)]) {
        let hue = held(&self.hue);
        // After `send_fixtures`, which starts the problems afresh.
        if states.iter().any(|(b, ..)| !hue.iter().any(|l| l.bridge().id == *b)) {
            held(&self.fixtures).problems.insert("Hue".into(), "a patched light's bridge is not paired with this computer".into());
        }
        for link in hue.iter() {
            link.set(states.iter().filter(|(b, ..)| *b == link.bridge().id).map(|(_, l, s)| (l.clone(), *s)).collect());
        }
    }

    /// Look for the bridges' lights again.
    pub fn look_for_hue_lights(&self) {
        held(&self.hue).iter().for_each(|l| l.look());
    }

    /// The lights on each bridge, by its id.
    pub fn hue_lights(&self) -> Vec<(String, hue::Light)> {
        held(&self.hue).iter().flat_map(|l| l.lights().into_iter().map(|light| (l.bridge().id.clone(), light))).collect()
    }

    /// The entertainment areas on each bridge, by its id.
    pub fn hue_areas(&self) -> Vec<(String, hue::Area)> {
        held(&self.hue).iter().flat_map(|l| l.areas().into_iter().map(|a| (l.bridge().id.clone(), a))).collect()
    }

    /// Whether a bridge is being streamed to.
    pub fn hue_streaming(&self, bridge: &str) -> bool {
        held(&self.hue).iter().any(|l| l.bridge().id == bridge && l.is_streaming())
    }

    /// Why a bridge, or a light on it, is not reached.
    pub fn hue_problem(&self, bridge: &str) -> Option<String> {
        held(&self.hue).iter().find(|l| l.bridge().id == bridge).and_then(|l| l.problem())
    }

    /// Whether the bridges' lights or problems changed since last asked.
    pub fn hue_changed(&self) -> bool {
        self.hue_changed.swap(false, Ordering::Relaxed)
    }

    /// Why OSC destinations, MIDI outputs or Hue bridges fixtures use are
    /// not reached.
    pub fn fixture_problems(&self) -> BTreeMap<String, String> {
        let mut problems = held(&self.fixtures).problems.clone();
        if self.beside_dead.load(Ordering::Acquire) {
            problems.insert("OSC, MIDI and Hue".into(), "output stopped: save and restart".into());
        }
        problems.extend(held(&self.hue).iter().filter_map(|l| Some((l.bridge().name.clone(), l.problem()?))));
        problems
    }

    pub fn frame(&self) -> Frame {
        held(&self.shared).frame.clone()
    }

    /// The DMX thread is going round its loop: it is not stuck.
    fn beat(&self) {
        self.beat.store(self.started.elapsed().as_millis() as u64, Ordering::Release);
    }

    /// How long the DMX thread has gone without sending, when that is long
    /// enough to say it is stuck.
    fn stalled(&self) -> Option<Duration> {
        // Without threads (a test's output) there is nothing to be stuck.
        if !self.beside {
            return None;
        }
        let quiet = Duration::from_millis((self.started.elapsed().as_millis() as u64).saturating_sub(self.beat.load(Ordering::Acquire)));
        (quiet >= Duration::from_millis(self.stalled_after.load(Ordering::Relaxed))).then_some(quiet)
    }

    /// Why DMX is not going out, if it is not.
    pub fn dmx_error(&self) -> Option<String> {
        // Before anything else: the last error stored is not the news.
        if self.dmx_dead.load(Ordering::Acquire) {
            return Some("the DMX output stopped: nothing is being sent, save and restart".into());
        }
        if let Some(quiet) = self.stalled() {
            return Some(format!("the DMX output is stuck: nothing sent for {:.0} s, save and restart if it does not recover", quiet.as_secs_f64().floor()));
        }
        if let Some((_, iface)) = held(&self.usb).as_ref() {
            return iface.problem();
        }
        let frame_usb = held(&self.shared).frame.protocol.is_some_and(Protocol::is_usb);
        if frame_usb {
            return Some("choose the interface's port in the settings".into());
        }
        if self.net.is_none() {
            return Some("no network socket".into());
        }
        held(&self.shared).error.clone()
    }

    /// Send a cue's OSC text; what was sent, for the status bar.
    pub fn send_osc(&self, settings: &OutputSettings, text: &str) -> Result<String, String> {
        let messages = osc::parse_text(text)?;
        if self.net.is_none() {
            return Err("no network socket".into());
        }
        // The host is looked up once for all the messages, not for each.
        let to = format!("{}:{}", settings.osc_host.trim(), settings.osc_port);
        let addr = self.resolve(settings.osc_host.trim(), settings.osc_port).map_err(|e| format!("OSC to {to}: {e}"))?;
        for (address, args) in &messages {
            self.net.send_to(&osc::message(address, args), addr).map_err(|e| format!("OSC to {to}: {e}"))?;
        }
        Ok(messages.iter().map(|(a, _)| a.as_str()).collect::<Vec<_>>().join(", "))
    }

    /// Send a cue's MIDI Show Control text.
    pub fn send_msc(&self, settings: &OutputSettings, text: &str) -> Result<String, String> {
        let message = msc::parse(text, settings.msc_device, settings.msc_format.byte())?;
        let mut midi = held(&self.midi);
        midi.as_mut().map_err(|e| e.clone())?.send(&message)?;
        Ok(text.trim().to_uppercase())
    }

    /// The MIDI port's name, or why there is none.
    pub fn midi_status(&self) -> Result<&'static str, String> {
        held(&self.midi).as_ref().map(|_| midi::PORT_NAME).map_err(|e| e.clone())
    }
}

impl Drop for Output {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // What drove it may hold more than this does: let go of it now.
        *held(&self.driver) = None;
        // What was still to be sent is, before the thread beside it ends.
        drop(held(&self.wire.side));
        self.side_wake.notify_all();
        for t in self.beside.drain(..) {
            let _ = t.join();
        }
    }
}

/// A network interface with an IPv4 address.
#[derive(Clone, Debug, PartialEq)]
pub struct Interface {
    pub name: String,
    pub ip: Ipv4Addr,
    pub broadcast: Option<Ipv4Addr>,
    pub loopback: bool,
}

/// This computer's network interfaces with IPv4 addresses.
pub fn interfaces() -> Vec<Interface> {
    if_addrs::get_if_addrs()
        .unwrap_or_default()
        .into_iter()
        .filter_map(|i| match &i.addr {
            if_addrs::IfAddr::V4(v4) => Some(Interface { name: i.name.clone(), ip: v4.ip, broadcast: v4.broadcast, loopback: i.is_loopback() }),
            _ => None,
        })
        .collect()
}

/// The interface `name` names, by its name or its address.
fn named<'a>(name: &str, all: &'a [Interface]) -> Result<&'a Interface, String> {
    let name = name.trim();
    all.iter().find(|i| i.name == name || i.ip.to_string() == name).ok_or_else(|| format!("no network interface {name} on this computer"))
}

/// Where Art-Net broadcast goes, out of `interface` (empty for every one):
/// each network's own broadcast address, as desks broadcast Art-Net, since
/// the all-ones address 255.255.255.255 is not delivered back to this
/// computer on macOS, so a receiver here (airsplice-player) would miss it.
/// Loopback when there is no network.
pub fn broadcast_targets(interface: &str, all: &[Interface]) -> Result<Vec<Ipv4Addr>, String> {
    if !interface.trim().is_empty() {
        let i = named(interface, all)?;
        return i.broadcast.map(|b| vec![b]).ok_or_else(|| format!("network interface {} has no broadcast address", interface.trim()));
    }
    let mut out: Vec<Ipv4Addr> = all.iter().filter(|i| !i.loopback).filter_map(|i| i.broadcast).collect();
    out.sort();
    out.dedup();
    if out.is_empty() {
        out.push(Ipv4Addr::LOCALHOST);
    }
    Ok(out)
}

/// The address multicast goes out from, for `interface`: unspecified (the
/// system's choice) when it is empty.
pub fn multicast_from(interface: &str, all: &[Interface]) -> Result<Ipv4Addr, String> {
    if interface.trim().is_empty() {
        return Ok(Ipv4Addr::UNSPECIFIED);
    }
    named(interface, all).map(|i| i.ip)
}

/// Every network's broadcast address (`broadcast_targets` for none named).
pub fn broadcast_addresses() -> Vec<Ipv4Addr> {
    broadcast_targets("", &interfaces()).unwrap_or_default()
}

/// A thread beside the DMX thread, until the output stops and nothing is
/// left for it: with `jobs`, what `Wire::later` hands it (cues' triggers),
/// in order; else the newest values `Wire::set_values` hands it.
fn run_beside(wire: &Wire, jobs: bool) {
    loop {
        let mut side = held(&wire.side);
        if jobs {
            side.jobs_busy = false;
        } else {
            side.values_busy = false;
        }
        while if jobs { side.jobs.is_empty() } else { side.values.is_none() } {
            if wire.stop.load(Ordering::Relaxed) {
                return;
            }
            side = wire.side_wake.wait(side).unwrap_or_else(std::sync::PoisonError::into_inner);
        }
        if jobs {
            side.jobs_busy = true;
            let todo = std::mem::take(&mut side.jobs);
            drop(side);
            for job in todo {
                job(wire);
            }
        } else {
            side.values_busy = true;
            let values = side.values.take();
            drop(side);
            if let Some((osc, midi, hue)) = values {
                wire.send_fixtures(&osc, &midi);
                wire.send_hue(&hue);
            }
        }
    }
}

/// Sequence numbers start at 1: Art-Net's 0 means none.
fn next(sequence: u8) -> u8 {
    sequence.wrapping_add(1).max(1)
}

/// What the DMX thread keeps from one send to the next: the sequence
/// number, what it last sent (to terminate what is no longer sent), and the
/// network interfaces.
struct Sender {
    sequence: u8,
    last: Frame,
    nets: Vec<Interface>,
    looked: Option<Instant>,
    /// The interface multicast was last set to go out from.
    multicast_set: Ipv4Addr,
}

impl Sender {
    fn new() -> Self {
        Sender { sequence: 0, last: Frame::default(), nets: Vec::new(), looked: None, multicast_set: Ipv4Addr::UNSPECIFIED }
    }

    /// One interval's send: the frame as it is now, after terminating the
    /// sACN universes no longer in it. The error, if any, is kept for
    /// `dmx_error`.
    fn interval(&mut self, wire: &Wire) {
        // Networks come and go (Wi-Fi, a cable plugged in).
        if self.looked.is_none_or(|at| at.elapsed() > Duration::from_secs(2)) {
            self.nets = interfaces();
            self.looked = Some(Instant::now());
        }
        let frame = held(&wire.shared).frame.clone();
        // sACN universes no longer sent are let go of straight away: all of
        // them when the protocol, the host or the interface changes, else
        // the ones the patch no longer has.
        if self.last.protocol == Some(Protocol::Sacn) {
            let last = &self.last;
            let moved = frame.protocol != last.protocol || frame.host != last.host || frame.interface != last.interface;
            let gone: BTreeMap<u16, [u8; 512]> = last.universes.iter().filter(|(u, _)| moved || !frame.universes.contains_key(u)).map(|(u, l)| (*u, *l)).collect();
            if !gone.is_empty() {
                self.terminate(wire, &Frame { universes: gone, ..last.clone() });
            }
        }
        self.sequence = next(self.sequence);
        let error = self.send(wire, &frame, false);
        held(&wire.shared).error = error;
        self.last = frame;
    }

    /// Tell receivers a source has stopped sending `frame`'s universes, as
    /// the standard asks: three packets, each with its own sequence number,
    /// since a receiver drops one that repeats the last.
    fn terminate(&mut self, wire: &Wire, frame: &Frame) {
        for _ in 0..3 {
            self.sequence = next(self.sequence);
            self.send(wire, frame, true);
        }
    }

    /// At the end: what was being sent over sACN is terminated.
    fn finish(&mut self, wire: &Wire) {
        if self.last.protocol == Some(Protocol::Sacn) {
            let last = self.last.clone();
            self.terminate(wire, &last);
        }
    }

    fn send(&mut self, wire: &Wire, frame: &Frame, terminated: bool) -> Option<String> {
        // A USB interface has its own thread.
        let protocol = frame.protocol.filter(|p| !p.is_usb())?;
        if wire.net.is_none() {
            return Some("no network socket".into());
        }
        // One universe that cannot be sent does not stop the others.
        let mut error = None;
        // Only broadcast and multicast are sent out of the interface named:
        // a node's own address is reached by the route to it.
        let broadcasts = broadcast_targets(&frame.interface, &self.nets);
        if protocol == Protocol::Sacn && frame.host.trim().is_empty() {
            match multicast_from(&frame.interface, &self.nets) {
                Ok(from) if from != self.multicast_set => match wire.net.multicast_from(from) {
                    Ok(()) => self.multicast_set = from,
                    Err(e) => return Some(format!("sACN multicast from {}: {e}", frame.interface.trim())),
                },
                Ok(_) => {}
                Err(e) => return Some(e),
            }
        }
        let source = sacn_source(wire.cid);
        for (universe, slots) in &frame.universes {
            let (to, number) = match destination(protocol, &frame.host, *universe) {
                Ok(d) => d,
                Err(e) => {
                    error.get_or_insert(e);
                    continue;
                }
            };
            let packet = match protocol {
                Protocol::Sacn => airsplice_dmx::sacn(&source, number, self.sequence, slots, terminated),
                _ => airsplice_dmx::artnet(number, self.sequence, slots),
            };
            let targets: Vec<SocketAddr> = if to.ip() == IpAddr::V4(Ipv4Addr::BROADCAST) {
                match &broadcasts {
                    Ok(b) => b.iter().map(|ip| SocketAddr::new((*ip).into(), to.port())).collect(),
                    Err(e) => return Some(e.clone()),
                }
            } else {
                vec![to]
            };
            for to in targets {
                if let Err(e) = wire.net.send_to(&packet, to) {
                    error.get_or_insert(format!("{} to {to}: {e}", protocol.label()));
                }
            }
        }
        error
    }
}

fn run(wire: &Wire) {
    // When the next send is due: every `DMX_INTERVAL` whatever a send takes.
    let mut due = Instant::now();
    while !wire.stop.load(Ordering::Relaxed) {
        wire.beat();
        // The levels as they are now, from whoever drives this.
        if let Some(driver) = held(&wire.driver).as_mut() {
            driver(wire);
        }
        wire.send_now();
        due += DMX_INTERVAL;
        match due.checked_duration_since(Instant::now()) {
            Some(wait) => std::thread::sleep(wait),
            // Held up for longer than an interval (the computer slept):
            // carry on from now, not in a burst to catch up.
            None => due = Instant::now(),
        }
    }
    held(&wire.sender).finish(wire);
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
        assert!(destination(Protocol::ArtNet, "", 0).is_err(), "universe 0 does not wrap to port-address 65535");
    }

    #[test]
    fn sacn_says_who_this_console_is() {
        let p = airsplice_dmx::sacn(&sacn_source(*b"airsplice-light!"), 1, 0, &[0; 512], false);
        assert_eq!((&p[22..38], &p[44..62], p[108]), (&b"airsplice-light!"[..], &b"Airsplice Lighting"[..], 100));
    }

    #[test]
    fn broadcast_and_multicast_go_out_of_the_interface_the_show_names() {
        let iface = |name: &str, ip: [u8; 4], broadcast: Option<[u8; 4]>, loopback| Interface { name: name.into(), ip: ip.into(), broadcast: broadcast.map(Ipv4Addr::from), loopback };
        let all = [
            iface("lo", [127, 0, 0, 1], None, true),
            iface("en0", [192, 168, 1, 20], Some([192, 168, 1, 255]), false),
            iface("en1", [10, 0, 0, 5], Some([10, 0, 0, 255]), false),
        ];
        // None named: as before, every network and the system's choice.
        assert_eq!(broadcast_targets("", &all), Ok(vec![Ipv4Addr::new(10, 0, 0, 255), Ipv4Addr::new(192, 168, 1, 255)]));
        assert_eq!(multicast_from(" ", &all), Ok(Ipv4Addr::UNSPECIFIED));
        // Named, by name or by address: that one only.
        assert_eq!(broadcast_targets("en1", &all), Ok(vec![Ipv4Addr::new(10, 0, 0, 255)]));
        assert_eq!(broadcast_targets(" 192.168.1.20 ", &all), Ok(vec![Ipv4Addr::new(192, 168, 1, 255)]));
        assert_eq!(multicast_from("en0", &all), Ok(Ipv4Addr::new(192, 168, 1, 20)));
        // One that is not there, or cannot broadcast, is said so.
        assert!(broadcast_targets("en7", &all).unwrap_err().contains("no network interface en7"));
        assert!(multicast_from("en7", &all).is_err());
        assert!(broadcast_targets("lo", &all).unwrap_err().contains("no broadcast address"));
    }

    #[test]
    fn an_interface_that_is_not_there_is_said_so_and_sends_nothing() {
        let output = Output::start();
        output.set_frame(Frame { interface: "no-such-interface".into(), ..sacn_frame(&[1], "") });
        let until = Instant::now() + Duration::from_secs(5);
        while output.dmx_error().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(output.dmx_error().is_some_and(|e| e.contains("no-such-interface")), "{:?}", output.dmx_error());
        // Multicast from the loopback interface is taken.
        output.set_frame(Frame { interface: "127.0.0.1".into(), ..sacn_frame(&[1], "") });
        let until = Instant::now() + Duration::from_secs(5);
        while output.dmx_error().is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(output.dmx_error(), None);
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
        assert_eq!(&buf[..n], osc::message("/airsplice/clip/2", &[]).as_slice());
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
        assert_eq!(&buf[..n], osc::message("/haze", &[osc::OscType::Float(0.5)]).as_slice());
        // The same value again: nothing sent.
        output.send_fixtures(&osc, &[]);
        assert!(receiver.recv_from(&mut buf).is_err());
        assert!(output.fixture_problems().is_empty());
        output.send_fixtures(&[], &[("No such output".into(), vec![0xb0, 7, 1])]);
        assert!(output.fixture_problems().contains_key("No such output"));
        output.send_hue(&[("a bridge".into(), "a light".into(), Default::default())]);
        assert!(output.fixture_problems().contains_key("Hue"));
    }

    #[test]
    fn a_dead_dmx_thread_is_said_so_not_hidden_behind_the_last_status() {
        let output = Output::start();
        assert_eq!(output.dmx_error(), None);
        // Whatever drives the thread panicking ends it.
        output.drive(|_| panic!("a test's driver panics, on purpose"));
        let until = Instant::now() + Duration::from_secs(5);
        while output.dmx_error().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(output.dmx_error().is_some_and(|e| e.contains("stopped")), "{:?}", output.dmx_error());
        // Stopping what is left of it does not panic on the poisoned lock.
        drop(output);
    }

    #[test]
    fn a_stuck_dmx_thread_is_said_so_and_then_that_it_recovered() {
        let output = Output::start();
        output.stalled_after.store(150, Ordering::Relaxed);
        let (release, held_up) = std::sync::mpsc::channel::<()>();
        // A driver that holds the thread up once, as a send the system
        // will not finish would: alive, and sending nothing.
        let mut once = Some(held_up);
        output.drive(move |_| {
            if let Some(held_up) = once.take() {
                let _ = held_up.recv_timeout(Duration::from_secs(5));
            }
        });
        let until = Instant::now() + Duration::from_secs(5);
        while output.dmx_error().is_none() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(output.dmx_error().is_some_and(|e| e.contains("stuck")), "{:?}", output.dmx_error());
        release.send(()).unwrap();
        let until = Instant::now() + Duration::from_secs(5);
        while output.dmx_error().is_some() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(output.dmx_error(), None, "going round again, it is no longer stuck");
    }

    #[test]
    fn fixtures_values_are_not_held_back_by_a_cues_host_being_looked_up() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let port = receiver.local_addr().unwrap().port();
        let output = Output::start();
        // A name server that takes its time.
        output.look_names_up_with(|_| {
            std::thread::sleep(Duration::from_millis(1500));
            None
        });
        let settings = OutputSettings { osc_host: "slow-to-answer".into(), ..OutputSettings::default() };
        output.later(move |wire| {
            let _ = wire.send_osc(&settings, "/cue");
        });
        std::thread::sleep(Duration::from_millis(50));
        let asked = Instant::now();
        output.set_values(vec![("127.0.0.1".into(), port, "/haze".into(), 0.5)], Vec::new(), Vec::new());
        let mut buf = [0u8; 64];
        let (n, _) = receiver.recv_from(&mut buf).unwrap();
        assert_eq!(&buf[..n], osc::message("/haze", &[osc::OscType::Float(0.5)]).as_slice());
        assert!(asked.elapsed() < Duration::from_millis(500), "the fixture's value waited {:?} for the cue's look-up", asked.elapsed());
    }

    #[test]
    fn a_dead_thread_beside_it_is_said_so_in_the_fixture_problems() {
        let output = Output::start();
        assert!(output.fixture_problems().is_empty());
        output.later(|_| panic!("a test's job panics, on purpose"));
        let until = Instant::now() + Duration::from_secs(5);
        while output.fixture_problems().is_empty() && Instant::now() < until {
            std::thread::sleep(Duration::from_millis(5));
        }
        assert!(output.fixture_problems().values().any(|e| e.contains("stopped")), "{:?}", output.fixture_problems());
        assert_eq!(output.dmx_error(), None, "the DMX thread is not the one that died");
        drop(output);
    }

    /// What a receiver heard: (is sACN, terminated, universe, sequence, cid).
    type Heard = (bool, bool, u16, u8, [u8; 16]);

    fn receiver() -> (UdpSocket, String) {
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.set_read_timeout(Some(Duration::from_millis(400))).unwrap();
        let host = format!("127.0.0.1:{}", socket.local_addr().unwrap().port());
        (socket, host)
    }

    /// Everything that is waiting, and what arrives in the next moment.
    fn heard(socket: &UdpSocket) -> Vec<Heard> {
        let mut out = Vec::new();
        let mut buf = [0u8; 700];
        let until = Instant::now() + Duration::from_millis(100);
        while Instant::now() < until && let Ok((n, _)) = socket.recv_from(&mut buf) {
            let p = &buf[..n];
            if p.starts_with(b"Art-Net\0") {
                out.push((false, false, u16::from_le_bytes([p[14], p[15]]) + 1, p[12], [0; 16]));
            } else {
                let mut cid = [0; 16];
                cid.copy_from_slice(&p[22..38]);
                out.push((true, p[112] & 0x40 != 0, u16::from_be_bytes([p[113], p[114]]), p[111], cid));
            }
        }
        out
    }

    fn sacn_frame(universes: &[u16], host: &str) -> Frame {
        Frame { universes: universes.iter().map(|u| (*u, [0u8; 512])).collect(), protocol: Some(Protocol::Sacn), host: host.into(), ..Frame::default() }
    }

    /// The terminate packets heard for `universe`, as their sequences.
    fn terminates(heard: &[Heard], universe: u16) -> Vec<u8> {
        heard.iter().filter(|h| h.0 && h.1 && h.2 == universe).map(|h| h.3).collect()
    }

    fn three_in_a_row(seqs: &[u8]) -> bool {
        seqs.len() == 3 && seqs.windows(2).all(|w| w[1] == w[0].wrapping_add(1).max(1))
    }

    fn settle() {
        std::thread::sleep(Duration::from_millis(150));
    }

    #[test]
    fn sacn_is_terminated_three_times_each_with_its_own_sequence_at_shutdown() {
        let (rx, host) = receiver();
        let cid = *b"a test console!!";
        let output = Output::start_as(cid);
        output.set_frame(sacn_frame(&[1], &host));
        settle();
        drop(output);
        let heard = heard(&rx);
        assert!(heard.iter().any(|h| h.0 && !h.1 && h.2 == 1), "data was sent");
        assert!(heard.iter().all(|h| h.4 == cid), "every packet is from this console's id");
        let last_data = heard.iter().rev().find(|h| !h.1).unwrap().3;
        let ended = terminates(&heard, 1);
        assert!(three_in_a_row(&ended), "{ended:?}");
        assert_eq!(ended[0], last_data.wrapping_add(1).max(1), "after the last data, not repeating it");
    }

    #[test]
    fn a_universe_that_leaves_the_patch_is_terminated_and_the_rest_carry_on() {
        let (rx, host) = receiver();
        let output = Output::start();
        output.set_frame(sacn_frame(&[1, 2], &host));
        settle();
        output.set_frame(sacn_frame(&[1], &host));
        settle();
        let heard = heard(&rx);
        let ended = terminates(&heard, 2);
        assert!(three_in_a_row(&ended), "{ended:?}");
        assert!(terminates(&heard, 1).is_empty(), "universe 1 is still being sent");
        let after = heard.iter().position(|h| h.1).unwrap();
        assert!(heard[after..].iter().any(|h| !h.1 && h.2 == 1), "and goes on being sent");
        assert!(heard[after + 3..].iter().all(|h| h.2 != 2), "nothing more for universe 2");
        drop(output);
    }

    #[test]
    fn changing_the_host_or_the_protocol_terminates_what_was_sent_to_the_old_one() {
        let (old, old_host) = receiver();
        let (new, new_host) = receiver();
        let output = Output::start();
        output.set_frame(sacn_frame(&[1], &old_host));
        settle();
        output.set_frame(sacn_frame(&[1], &new_host));
        settle();
        let (heard_old, heard_new) = (heard(&old), heard(&new));
        assert!(three_in_a_row(&terminates(&heard_old, 1)), "{heard_old:?}");
        assert!(terminates(&heard_new, 1).is_empty() && !heard_new.is_empty(), "the new host is sent data, not a terminate");
        // To Art-Net: the sACN stream to the new host ends.
        output.set_frame(Frame { protocol: Some(Protocol::ArtNet), ..sacn_frame(&[1], &new_host) });
        settle();
        let heard_new = heard(&new);
        assert!(three_in_a_row(&terminates(&heard_new, 1)), "{heard_new:?}");
        assert!(heard_new.iter().any(|h| !h.0), "and Art-Net follows");
        drop(output);
    }

    #[test]
    fn artnet_universes_past_its_15_bit_port_address_are_refused_not_aliased() {
        assert_eq!(destination(Protocol::ArtNet, "", 32768).map(|d| d.1), Ok(32767));
        assert!(destination(Protocol::ArtNet, "", 32769).unwrap_err().contains("1 to 32768"));
        assert!(destination(Protocol::ArtNet, "", 0).is_err());
        assert_eq!(destination(Protocol::Sacn, "", 63999).map(|d| d.1), Ok(63999));
        assert!(destination(Protocol::Sacn, "", 64000).is_err());
        // One bad universe is said so, and the others are still sent.
        let (rx, host) = receiver();
        let output = Output::start();
        output.set_frame(Frame { protocol: Some(Protocol::ArtNet), ..sacn_frame(&[1, 32769], &host) });
        settle();
        let heard = heard(&rx);
        assert!(heard.iter().all(|h| !h.0 && h.2 == 1) && !heard.is_empty(), "{heard:?}");
        assert!(output.dmx_error().is_some_and(|e| e.contains("32769")), "{:?}", output.dmx_error());
        drop(output);
    }

    #[test]
    fn osc_fixtures_are_sent_again_after_a_show_is_loaded_and_now_and_then() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver.set_read_timeout(Some(Duration::from_millis(300))).unwrap();
        let port = receiver.local_addr().unwrap().port();
        let output = Output::start();
        let osc = vec![("127.0.0.1".to_string(), port, "/haze".to_string(), 0.5f32)];
        let mut buf = [0u8; 64];
        output.send_fixtures(&osc, &[]);
        assert!(receiver.recv_from(&mut buf).is_ok());
        output.send_fixtures(&osc, &[]);
        assert!(receiver.recv_from(&mut buf).is_err(), "unchanged: not sent");
        // Another show is in place: the same value is sent again.
        output.forget_fixtures();
        output.send_fixtures(&osc, &[]);
        assert!(receiver.recv_from(&mut buf).is_ok(), "sent after the cache is cleared");
        // Quiet for the resend time: sent again, once.
        held(&output.fixtures).resend = Duration::from_millis(100);
        std::thread::sleep(Duration::from_millis(150));
        output.send_fixtures(&osc, &[]);
        assert!(receiver.recv_from(&mut buf).is_ok(), "resent when it has been quiet");
        output.send_fixtures(&osc, &[]);
        assert!(receiver.recv_from(&mut buf).is_err(), "and not again at once");
    }

    #[test]
    fn a_midi_output_opened_again_is_sent_its_state_again() {
        let mut f = Fixtures::default();
        for port in ["IAC", "Other"] {
            f.midi.insert((port.into(), 0xb0, 7), vec![0xb0, 7, 100]);
            f.midi.insert((port.into(), 0x90, 60), vec![0x90, 60, 1]);
        }
        f.forget_port("IAC");
        assert_eq!(f.midi.keys().map(|k| k.0.as_str()).collect::<Vec<_>>(), ["Other", "Other"]);
    }

    #[test]
    fn a_name_that_does_not_resolve_is_not_looked_up_at_every_step() {
        let wire = Wire::bare();
        let looked = std::cell::Cell::new(0);
        let fails = |_: &str| {
            looked.set(looked.get() + 1);
            None
        };
        for _ in 0..50 {
            assert_eq!(wire.resolve_with("desk.invalid", 8000, fails), Err("desk.invalid not found".into()));
        }
        assert_eq!(looked.get(), 1, "once, then the failure is kept");
        // After the backoff it is tried again.
        held(&wire.names).failed = Duration::ZERO;
        let _ = wire.resolve_with("desk.invalid", 8000, fails);
        assert_eq!(looked.get(), 2);
        // A name that resolves is kept, and an address is never looked up.
        let there = |_: &str| Some("10.0.0.7:8000".parse().unwrap());
        assert_eq!(wire.resolve_with("laptop.local", 8000, there), Ok("10.0.0.7:8000".parse().unwrap()));
        assert_eq!(wire.resolve_with("laptop.local", 8000, fails), Ok("10.0.0.7:8000".parse().unwrap()));
        assert_eq!(wire.resolve_with("10.1.2.3", 9, |_| unreachable!()), Ok("10.1.2.3:9".parse().unwrap()));
        assert_eq!(looked.get(), 2);
    }

    #[test]
    fn a_cues_several_osc_messages_look_their_host_up_once() {
        let receiver = UdpSocket::bind("127.0.0.1:0").unwrap();
        receiver.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
        let settings = OutputSettings { osc_host: "show-laptop".into(), osc_port: receiver.local_addr().unwrap().port(), ..OutputSettings::default() };
        let output = Output::start();
        // Its name already answered, as a first look-up would have.
        held(&output.names).found.insert(("show-laptop".into(), settings.osc_port), (Ok(SocketAddr::new(Ipv4Addr::LOCALHOST.into(), settings.osc_port)), Instant::now()));
        assert_eq!(output.send_osc(&settings, "/a; /b; /c"), Ok("/a, /b, /c".into()));
        let mut buf = [0u8; 64];
        for _ in 0..3 {
            receiver.recv_from(&mut buf).unwrap();
        }
        // A name that does not resolve is an error, said once.
        let nowhere = OutputSettings { osc_host: "nowhere.invalid".into(), ..settings };
        assert!(output.send_osc(&nowhere, "/a; /b").unwrap_err().contains("nowhere.invalid not found"));
    }

    #[test]
    fn a_manual_outputs_stand_ins_keep_midi_and_open_a_usb_interface_without_hardware() {
        let output = Output::manual();
        output.send_fixtures(&[], &[("Synth".into(), vec![0xb0, 7, 100])]);
        assert_eq!(output.take_midi(), [("Synth".to_string(), vec![0xb0, 7, 100])]);
        // The same value again: nothing sent.
        output.send_fixtures(&[], &[("Synth".into(), vec![0xb0, 7, 100])]);
        assert!(output.take_midi().is_empty());
        assert!(output.fixture_problems().is_empty());
        let usb = |port: &str| Frame { protocol: Some(Protocol::UsbPro), usb_port: port.into(), usb_universe: 1, ..Frame::default() };
        output.set_frame(usb(""));
        assert_eq!(output.dmx_error().as_deref(), Some("choose the interface's port in the settings"));
        output.set_frame(usb("/dev/no-such-port"));
        assert_eq!(output.dmx_error(), None, "a stand-in opens any port");
        assert!(output.serial_ports().is_empty() && output.midi_outputs().is_empty());
    }
}
