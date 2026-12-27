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
//! malformed, is ignored. Packets are read as `airsplice_remote::osc`
//! reads them.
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

use airsplice_file::store::Store;
use airsplice_remote::osc::{self, OscType, number, pressed};
use serde::{Deserialize, Serialize};

use crate::kept;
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

fn command(address: &str, args: &[OscType]) -> Option<Command> {
    let path = address.strip_prefix(PREFIX)?;
    let press = |c: Command| pressed(args).then_some(c);
    match path {
        "/go" => press(Command::Go),
        "/back" => press(Command::Back),
        "/release" => press(Command::Release),
        "/blackout" => match args {
            [] => Some(Command::Blackout(None)),
            // A number, or a bool as 1 or 0.
            [arg] => number(Some(arg)).map(|v| Command::Blackout(Some(v != 0.0))),
            _ => None,
        },
        "/master" => match args {
            [OscType::Bool(_)] => None,
            [arg] => number(Some(arg)).filter(|v| v.is_finite()).map(|v| Command::Master(v.clamp(0.0, 1.0) as f32)),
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

/// The commands in an OSC packet, in order; none if it is not OSC or not
/// for us.
pub fn commands(packet: &[u8]) -> Vec<Command> {
    osc::messages(packet).iter().filter_map(|m| command(&m.addr, &m.args)).collect()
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

    /// Those kept in `store`, or the defaults when there are none or they
    /// could not be read: then they are set aside, with what to tell the
    /// operator.
    pub fn open(store: &Store) -> (Settings, Option<String>) {
        kept::read(store.load(), "The remote control settings file")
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
    use airsplice_remote::osc::{OscType as OscArg, message as osc_message};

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
        assert_eq!(of("/airsplice/lighting/back", &[OscArg::String("x".into())]), []);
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
        let _ = std::fs::remove_dir_all(&dir);
        let store = Store::new(Settings::path(Some(&dir.join("working.json"))).unwrap(), kept::VERSION);
        assert_eq!(Settings::open(&store), (Settings::default(), None));
        let on = Settings { osc: true, osc_port: 9000 };
        store.save(&on).unwrap();
        assert_eq!(Settings::open(&store), (on, None));
        // As the build before this one kept them, with no version.
        std::fs::write(store.path(), "{\n  \"osc\": true,\n  \"osc_port\": 8201\n}").unwrap();
        assert_eq!(Settings::open(&store), (Settings { osc: true, osc_port: 8201 }, None));
        // Settings that cannot be read, or that a newer version kept, are
        // set aside: the defaults, with nothing listening, and a notice.
        std::fs::write(store.path(), r#"{"osc": true, "osc_port": "eight thousand"}"#).unwrap();
        let (settings, problem) = Settings::open(&store);
        assert_eq!(settings, Settings::default());
        assert!(problem.as_deref().is_some_and(|p| p.starts_with("The remote control settings file was not opened (") && p.ends_with("; it is set aside as remote.rejected.json")), "{problem:?}");
        assert_eq!(std::fs::read_to_string(dir.join("remote.rejected.json")).unwrap(), r#"{"osc": true, "osc_port": "eight thousand"}"#);
        std::fs::write(store.path(), r#"{"version": 2, "osc": true}"#).unwrap();
        let (settings, problem) = Settings::open(&store);
        assert_eq!(settings, Settings::default());
        assert!(problem.is_some_and(|p| p.contains("newer version") && p.ends_with("remote.rejected-2.json")));
        assert!(!store.path().exists());
        let _ = std::fs::remove_dir_all(dir);
    }
}
