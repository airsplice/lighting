//! Remote control over OSC, from show software, control surfaces and
//! tests: GO, BACK and the rest of playback, without the keyboard.
//!
//! Everything is under `/airsplice/lighting`:
//!
//! | Address | Arguments | Does |
//! |---------|-----------|------|
//! | `/go` | none, or a press | GO: the next cue |
//! | `/go/<cue>` | none, or a press | go to that cue, such as `/go/2` or `/go/2.5` |
//! | `/back` | none, or a press | BACK: the cue before |
//! | `/release` | none, or a press | fade the cue list out |
//! | `/blackout` | 1 or 0; none flips it | Blackout on or off |
//! | `/master` | 0 to 1 | the grand master |
//!
//! Buttons on control surfaces send 1 when pressed and 0 when released,
//! so a lone 0 (or false) does nothing where a press is asked for. That is
//! also why a cue is named in the address and not as an argument: a
//! button's 1 on `/go` is GO, not cue 1. Bundles run at once, in order;
//! their time tags are not waited for. Anything else, or anything
//! malformed, is ignored.
//!
//! Nothing listens until it is switched on in Settings. Whether it is,
//! and the port, are this computer's to choose, kept beside the working
//! show (`remote.json`), not in the show.

use std::net::UdpSocket;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, Sender, channel};
use std::thread::JoinHandle;
use std::time::Duration;

use serde::{Deserialize, Serialize};

use crate::show::CueNumber;

/// What every address starts with.
pub const PREFIX: &str = "/airsplice/lighting";

/// The port unless set otherwise: not airsplice-player's 8000 nor
/// airsplice-graphics' 8100, so all three can run on one computer.
pub const OSC_PORT: u16 = 8200;

/// How long the listener waits for a packet before checking whether to
/// stop.
const POLL: Duration = Duration::from_millis(50);

/// What a remote asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Command {
    Go,
    GoTo(CueNumber),
    Back,
    Release,
    /// On or off; none flips it.
    Blackout(Option<bool>),
    /// The grand master, 0 to 1.
    Master(f32),
}

#[derive(Clone, Debug, PartialEq)]
enum Arg {
    Number(f64),
    Bool(bool),
    Other,
}

/// A string padded to four bytes, and what follows it.
fn string(bytes: &[u8]) -> Option<(&str, &[u8])> {
    let end = bytes.iter().position(|b| *b == 0)?;
    let text = std::str::from_utf8(&bytes[..end]).ok()?;
    Some((text, bytes.get((end + 4) & !3..)?))
}

fn take<const N: usize>(bytes: &[u8]) -> Option<([u8; N], &[u8])> {
    Some((bytes.get(..N)?.try_into().ok()?, &bytes[N..]))
}

/// One message's address and arguments.
fn message(bytes: &[u8]) -> Option<(&str, Vec<Arg>)> {
    let (address, rest) = string(bytes)?;
    // Old senders leave the type tags out when there are no arguments.
    if rest.is_empty() {
        return Some((address, Vec::new()));
    }
    let (tags, mut rest) = string(rest)?;
    let mut args = Vec::new();
    for tag in tags.strip_prefix(',')?.chars() {
        args.push(match tag {
            'i' => {
                let (v, r) = take::<4>(rest)?;
                rest = r;
                Arg::Number(i32::from_be_bytes(v) as f64)
            }
            'f' => {
                let (v, r) = take::<4>(rest)?;
                rest = r;
                Arg::Number(f32::from_be_bytes(v) as f64)
            }
            'h' => {
                let (v, r) = take::<8>(rest)?;
                rest = r;
                Arg::Number(i64::from_be_bytes(v) as f64)
            }
            'd' => {
                let (v, r) = take::<8>(rest)?;
                rest = r;
                Arg::Number(f64::from_be_bytes(v))
            }
            'T' => Arg::Bool(true),
            'F' => Arg::Bool(false),
            's' | 'S' => {
                rest = string(rest)?.1;
                Arg::Other
            }
            'N' | 'I' => Arg::Other,
            // A type whose length is not known: the rest cannot be read.
            _ => return None,
        });
    }
    Some((address, args))
}

/// A trigger: no arguments, or a button's press (anything but 0).
fn pressed(args: &[Arg]) -> bool {
    match args.first() {
        None => true,
        Some(Arg::Number(v)) => *v != 0.0,
        Some(Arg::Bool(on)) => *on,
        Some(Arg::Other) => false,
    }
}

fn command(address: &str, args: &[Arg]) -> Option<Command> {
    let path = address.strip_prefix(PREFIX)?;
    let press = |c: Command| pressed(args).then_some(c);
    match path {
        "/go" => press(Command::Go),
        "/back" => press(Command::Back),
        "/release" => press(Command::Release),
        "/blackout" => match args {
            [] => Some(Command::Blackout(None)),
            [Arg::Number(v)] => Some(Command::Blackout(Some(*v != 0.0))),
            [Arg::Bool(on)] => Some(Command::Blackout(Some(*on))),
            _ => None,
        },
        "/master" => match args {
            [Arg::Number(v)] if v.is_finite() => Some(Command::Master(v.clamp(0.0, 1.0) as f32)),
            _ => None,
        },
        _ => {
            let cue = path.strip_prefix("/go/")?;
            // Digits and a point only: `CueNumber` would also take spaces.
            if !cue.bytes().all(|b| b.is_ascii_digit() || b == b'.') {
                return None;
            }
            press(Command::GoTo(CueNumber::parse(cue)?))
        }
    }
}

fn collect(bytes: &[u8], depth: u8, out: &mut Vec<Command>) {
    let Some(mut rest) = bytes.strip_prefix(b"#bundle\0") else {
        out.extend(message(bytes).and_then(|(address, args)| command(address, &args)));
        return;
    };
    // Bundles in bundles, but not without end.
    if depth >= 8 {
        return;
    }
    // Past the time tag.
    let Some(elements) = rest.get(8..) else { return };
    rest = elements;
    while let Some((size, after)) = take::<4>(rest) {
        let size = u32::from_be_bytes(size) as usize;
        let Some(element) = after.get(..size) else { return };
        collect(element, depth + 1, out);
        rest = &after[size..];
    }
}

/// The commands in an OSC packet, in order; none if it is not OSC or not
/// for us.
pub fn commands(packet: &[u8]) -> Vec<Command> {
    let mut out = Vec::new();
    collect(packet, 0, &mut out);
    out
}

/// Whether to listen, and where. This computer's, not the show's.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Settings {
    pub osc: bool,
    pub osc_port: u16,
}

impl Default for Settings {
    fn default() -> Self {
        Settings { osc: false, osc_port: OSC_PORT }
    }
}

impl Settings {
    /// Where they are kept, beside the working show at `store`.
    pub fn path(store: Option<&Path>) -> Option<PathBuf> {
        store.and_then(Path::parent).map(|d| d.join("remote.json"))
    }

    pub fn open(path: Option<&Path>) -> Settings {
        path.and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).map_err(|e| log::warn!("ignoring the unreadable remote settings: {e}")).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(self)?)?;
        std::fs::rename(&tmp, path)
    }
}

/// What a listener has heard and nobody has carried out yet. Playback
/// takes from it on its own thread, so a GO does not wait for the window.
#[derive(Clone)]
pub struct Commands(Arc<Mutex<Receiver<Command>>>);

impl Commands {
    /// What has been asked for since the last call, in order. At most
    /// `most`, so a flood cannot hold playback up; the rest wait.
    pub fn take(&self, most: usize) -> Vec<Command> {
        self.0.lock().unwrap().try_iter().take(most).collect()
    }
}

/// The OSC listener. Dropping it stops it.
pub struct Listener {
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    commands: Commands,
    /// The port listened on: the one asked for, or the one given when 0
    /// was asked for.
    pub port: u16,
}

impl Listener {
    /// Listen on UDP `port`, on every interface.
    pub fn start(port: u16) -> Result<Listener, String> {
        let socket = UdpSocket::bind(("0.0.0.0", port)).map_err(|e| match e.kind() {
            std::io::ErrorKind::AddrInUse => format!("Port {port} is in use by another program"),
            _ => format!("Can't listen on port {port} ({e})"),
        })?;
        socket.set_read_timeout(Some(POLL)).map_err(|e| e.to_string())?;
        let port = socket.local_addr().map_or(port, |a| a.port());
        let stop = Arc::new(AtomicBool::new(false));
        let (tx, commands): (Sender<Command>, _) = channel();
        let stopped = stop.clone();
        let thread = std::thread::Builder::new()
            .name("remote-osc".into())
            .spawn(move || {
                let mut buf = [0u8; 8192];
                while !stopped.load(Ordering::Relaxed) {
                    match socket.recv(&mut buf) {
                        Ok(n) => {
                            for c in self::commands(&buf[..n]) {
                                if tx.send(c).is_err() {
                                    return;
                                }
                            }
                        }
                        Err(e) if matches!(e.kind(), std::io::ErrorKind::WouldBlock | std::io::ErrorKind::TimedOut | std::io::ErrorKind::ConnectionReset) => {}
                        Err(e) => {
                            log::warn!("OSC remote: {e}");
                            std::thread::sleep(POLL);
                        }
                    }
                }
            })
            .map_err(|e| format!("Can't start ({e})"))?;
        Ok(Listener { stop, thread: Some(thread), commands: Commands(Arc::new(Mutex::new(commands))), port })
    }

    /// What it hears, for whoever carries it out.
    pub fn commands(&self) -> Commands {
        self.commands.clone()
    }

    /// What has been asked for since the last call, in order, at most
    /// `most`.
    pub fn take(&self, most: usize) -> Vec<Command> {
        self.commands.take(most)
    }
}

impl Drop for Listener {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::output::packets::{OscArg, osc_message};

    fn of(address: &str, args: &[OscArg]) -> Vec<Command> {
        commands(&osc_message(address, args))
    }

    #[test]
    fn playback_is_asked_for_by_address() {
        assert_eq!(of("/airsplice/lighting/go", &[]), [Command::Go]);
        assert_eq!(of("/airsplice/lighting/back", &[]), [Command::Back]);
        assert_eq!(of("/airsplice/lighting/release", &[]), [Command::Release]);
        assert_eq!(of("/airsplice/lighting/go/2", &[]), [Command::GoTo(CueNumber::whole(2))]);
        assert_eq!(of("/airsplice/lighting/go/2.5", &[]), [Command::GoTo(CueNumber::parse("2.5").unwrap())]);
        assert_eq!(of("/airsplice/lighting/master", &[OscArg::Float(0.25)]), [Command::Master(0.25)]);
        assert_eq!(of("/airsplice/lighting/master", &[OscArg::Int(7)]), [Command::Master(1.0)]);
        assert_eq!(of("/airsplice/lighting/blackout", &[OscArg::Int(1)]), [Command::Blackout(Some(true))]);
        assert_eq!(of("/airsplice/lighting/blackout", &[OscArg::Float(0.0)]), [Command::Blackout(Some(false))]);
        assert_eq!(of("/airsplice/lighting/blackout", &[]), [Command::Blackout(None)]);
    }

    #[test]
    fn a_button_fires_on_its_press_and_not_on_its_release() {
        assert_eq!(of("/airsplice/lighting/go", &[OscArg::Int(1)]), [Command::Go], "a press is GO, not cue 1");
        assert_eq!(of("/airsplice/lighting/go", &[OscArg::Float(0.0)]), []);
        assert_eq!(of("/airsplice/lighting/go/3", &[OscArg::Int(0)]), []);
        assert_eq!(of("/airsplice/lighting/back", &[OscArg::Str("x".into())]), []);
    }

    #[test]
    fn what_is_not_for_us_or_not_osc_is_ignored() {
        assert_eq!(of("/airsplice/graphics/take/1", &[]), []);
        assert_eq!(of("/airsplice/lighting", &[]), []);
        assert_eq!(of("/airsplice/lighting/go/", &[]), []);
        assert_eq!(of("/airsplice/lighting/go/ 2", &[]), []);
        assert_eq!(of("/airsplice/lighting/go/two", &[]), []);
        assert_eq!(of("/airsplice/lighting/master", &[]), []);
        assert_eq!(of("/airsplice/lighting/master", &[OscArg::Float(f32::NAN)]), []);
        assert_eq!(commands(b""), []);
        assert_eq!(commands(b"/airsplice/lighting/go"), [], "no end to the address");
        assert_eq!(commands(&[0xff; 64]), []);
        // Arguments cut short.
        let mut short = osc_message("/airsplice/lighting/master", &[OscArg::Float(0.5)]);
        short.truncate(short.len() - 2);
        assert_eq!(commands(&short), []);
        // An address alone, as old senders write it.
        assert_eq!(commands(b"/airsplice/lighting/go\0\0"), [Command::Go]);
    }

    #[test]
    fn a_bundle_runs_in_order() {
        let mut bundle = b"#bundle\0".to_vec();
        bundle.extend([0u8; 8]);
        for m in [osc_message("/airsplice/lighting/go", &[]), osc_message("/other", &[]), osc_message("/airsplice/lighting/back", &[])] {
            bundle.extend((m.len() as u32).to_be_bytes());
            bundle.extend(m);
        }
        assert_eq!(commands(&bundle), [Command::Go, Command::Back]);
        // An element longer than the packet.
        let mut bad = b"#bundle\0".to_vec();
        bad.extend([0u8; 8]);
        bad.extend(900u32.to_be_bytes());
        assert_eq!(commands(&bad), []);
    }

    #[test]
    fn the_listener_hears_what_is_sent_to_its_port() {
        let listener = Listener::start(0).unwrap();
        let socket = UdpSocket::bind("127.0.0.1:0").unwrap();
        socket.send_to(&osc_message("/airsplice/lighting/go", &[]), ("127.0.0.1", listener.port)).unwrap();
        socket.send_to(b"noise", ("127.0.0.1", listener.port)).unwrap();
        socket.send_to(&osc_message("/airsplice/lighting/go/4", &[]), ("127.0.0.1", listener.port)).unwrap();
        let mut heard = Vec::new();
        let until = std::time::Instant::now() + Duration::from_secs(5);
        while heard.len() < 2 && std::time::Instant::now() < until {
            heard.extend(listener.take(1));
            std::thread::sleep(Duration::from_millis(5));
        }
        assert_eq!(heard, [Command::Go, Command::GoTo(CueNumber::whole(4))]);
        // The port is taken while it listens.
        assert!(Listener::start(listener.port).err().is_some_and(|e| e.contains("in use")));
    }

    #[test]
    fn settings_default_to_off_and_survive_a_save() {
        assert_eq!(Settings::default(), Settings { osc: false, osc_port: 8200 });
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-remote-{}", std::process::id()));
        let path = Settings::path(Some(&dir.join("working.json"))).unwrap();
        assert_eq!(Settings::open(Some(&path)), Settings::default());
        let on = Settings { osc: true, osc_port: 9000 };
        on.save(&path).unwrap();
        assert_eq!(Settings::open(Some(&path)), on);
        let _ = std::fs::remove_dir_all(dir);
    }
}
