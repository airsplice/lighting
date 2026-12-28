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

    /// Listen for OSC, or stop; kept.
    pub fn set_osc(&mut self, on: bool) {
        self.settings.osc = on;
        self.restart();
        self.save();
    }

    /// Listen on `port` from now; kept.
    pub fn set_port(&mut self, port: u16) {
        self.settings.osc_port = port;
        self.restart();
        self.save();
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
        self.remote.set_osc(on);
        self.desk.read(cx).playback.listen(self.remote.commands());
        cx.notify();
    }

    pub(super) fn set_remote_port(&mut self, port: u16, cx: &mut App) {
        self.remote.set_port(port);
        self.desk.read(cx).playback.listen(self.remote.commands());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn osc_listens_on_the_port_set_only_while_switched_on_and_the_settings_are_kept() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-remote-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = dir.join("working.json");
        let mut remote = Remote::open(Some(&store));
        assert_eq!((remote.settings.osc, remote.port()), (false, None));
        // Any free port.
        remote.set_port(0);
        assert_eq!(remote.port(), None, "not until switched on");
        remote.set_osc(true);
        assert!(remote.port().is_some_and(|p| p != 0) && remote.commands().is_some() && remote.problem.is_none());
        remote.set_osc(false);
        assert_eq!((remote.port(), remote.commands().is_some()), (None, false));
        remote.flush();
        let again = Remote::open(Some(&store));
        assert_eq!((again.settings.osc, again.settings.osc_port), (false, 0));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn a_port_in_use_is_said_and_listening_starts_once_it_is_free() {
        let taken = std::net::UdpSocket::bind("0.0.0.0:0").unwrap();
        let port = taken.local_addr().unwrap().port();
        let mut remote = Remote::open(None);
        remote.set_port(port);
        remote.set_osc(true);
        let problem = remote.problem.clone().unwrap();
        assert!(problem.contains("in use"), "{problem}");
        assert_eq!(remote.port(), None);
        drop(taken);
        remote.set_port(port);
        assert_eq!((remote.problem.clone(), remote.port()), (None, Some(port)));
    }
}
