//! Remote control: the OSC listener, whether it is on, and carrying out
//! what it hears. See [`crate::remote`] for the addresses.

use super::*;
use crate::remote::{Command, Listener, Settings};

/// The most commands carried out at one tick, so a flood leaves the
/// console time to draw.
const AT_ONCE: usize = 32;

pub struct Remote {
    /// Where the settings are kept; none in tests that keep nothing.
    store: Option<PathBuf>,
    pub settings: Settings,
    listener: Option<Listener>,
    /// Why it is not listening though asked to.
    pub problem: Option<String>,
}

impl Remote {
    pub fn open(store: Option<&Path>) -> Remote {
        let store = Settings::path(store);
        let mut remote = Remote { settings: Settings::open(store.as_deref()), store, listener: None, problem: None };
        remote.restart();
        remote
    }

    /// Listen as the settings say, from now.
    fn restart(&mut self) {
        // The old one first, so its port is free for the new.
        self.listener = None;
        self.problem = None;
        if self.settings.osc {
            match Listener::start(self.settings.osc_port) {
                Ok(l) => self.listener = Some(l),
                Err(e) => self.problem = Some(e),
            }
        }
    }

    fn save(&self) {
        if let Some(path) = &self.store
            && let Err(e) = self.settings.save(path)
        {
            log::warn!("could not keep the remote settings at {}: {e}", path.display());
        }
    }

    /// The port listened on, while listening.
    pub fn port(&self) -> Option<u16> {
        self.listener.as_ref().map(|l| l.port)
    }
}

impl Console {
    /// Carry out what the remote has asked for. Whether anything was.
    pub(super) fn tick_remote(&mut self, cx: &mut Context<Self>) -> bool {
        let commands = self.remote.listener.as_ref().map_or(Vec::new(), |l| l.take(AT_ONCE));
        for command in &commands {
            match *command {
                Command::Go => self.go_next(cx),
                Command::GoTo(n) if self.show.cues.iter().any(|c| c.number == n) => self.go_to(n, cx),
                Command::GoTo(n) => self.set_notice(format!("OSC asked for cue {n}, which is not in the show"), true),
                Command::Back => self.go_back(cx),
                Command::Release => self.release_cues(cx),
                Command::Blackout(on) => self.set_blackout(on.unwrap_or(!self.engine.blackout), cx),
                Command::Master(level) => self.set_master(level, cx),
            }
        }
        !commands.is_empty()
    }

    pub(in crate::ui) fn set_remote_osc(&mut self, on: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.remote.settings.osc = on;
        self.remote.restart();
        self.remote.save();
        cx.notify();
    }

    pub(super) fn set_remote_port(&mut self, port: u16) {
        self.remote.settings.osc_port = port;
        self.remote.restart();
        self.remote.save();
    }
}
