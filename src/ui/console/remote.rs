//! Remote control: the OSC listener and whether it is on. What it hears is
//! carried out by playback on the DMX thread (`crate::playback`), not here,
//! so a remote's GO does not wait for the window. See [`crate::remote`] for
//! the addresses.

use super::*;
use crate::remote::{Commands, Listener, Settings};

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

    /// What is heard, while listening, for playback to carry out.
    pub fn commands(&self) -> Option<Commands> {
        self.listener.as_ref().map(Listener::commands)
    }

    /// The port listened on, while listening.
    pub fn port(&self) -> Option<u16> {
        self.listener.as_ref().map(|l| l.port)
    }
}

impl Console {
    pub(in crate::ui) fn set_remote_osc(&mut self, on: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.remote.settings.osc = on;
        self.remote.restart();
        self.playback.listen(self.remote.commands());
        self.remote.save();
        cx.notify();
    }

    pub(super) fn set_remote_port(&mut self, port: u16) {
        self.remote.settings.osc_port = port;
        self.remote.restart();
        self.playback.listen(self.remote.commands());
        self.remote.save();
    }
}
