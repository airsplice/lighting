//! Remote control: the OSC listener and whether it is on. What it hears is
//! carried out by playback on the DMX thread (`crate::playback`), not here,
//! so a remote's GO does not wait for the window. See [`crate::remote`] for
//! the addresses.

use std::sync::Arc;

use airsplice_file::store::Store;

use super::*;
use crate::kept::{self, Busy, Keeper};
use crate::remote::{Commands, Listener, Settings};

pub struct Remote {
    /// The thread that keeps the settings; none in tests that keep nothing.
    keeper: Option<Keeper<Settings>>,
    pub settings: Settings,
    listener: Option<Listener>,
    /// Why it is not listening though asked to.
    pub problem: Option<String>,
    /// Why the settings kept last time were not used, for the notice.
    pub set_aside: Option<String>,
}

impl Remote {
    pub fn open(store: Option<&Path>) -> Remote {
        let store = Settings::path(store).map(|path| Store::new(path, kept::VERSION));
        let (settings, set_aside) = store.as_ref().map_or_else(Default::default, Settings::open);
        let keeper = store.map(|store| Keeper::start("remote-settings", store));
        let mut remote = Remote { keeper, settings, listener: None, problem: None, set_aside };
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

    /// Keep the settings, on their writer's thread.
    fn save(&self) {
        if let Some(keeper) = &self.keeper {
            keeper.keep(self.settings.clone());
        }
    }

    /// What the writer is doing, to wait for it at quit.
    pub fn writes(&self) -> Option<Arc<dyn Busy>> {
        self.keeper.as_ref().map(Keeper::writes)
    }

    /// Wait until what was handed over is written.
    #[cfg(test)]
    pub fn flush(&self) {
        if let Some(keeper) = &self.keeper {
            keeper.flush();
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
        self.desk.read(cx).playback.listen(self.remote.commands());
        self.remote.save();
        cx.notify();
    }

    pub(super) fn set_remote_port(&mut self, port: u16, cx: &mut App) {
        self.remote.settings.osc_port = port;
        self.remote.restart();
        self.desk.read(cx).playback.listen(self.remote.commands());
        self.remote.save();
    }
}
