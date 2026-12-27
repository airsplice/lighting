//! What the console keeps for itself between launches, beside the working
//! show: each a JSON file read and written through
//! `airsplice_file::store::Store`, so a file that cannot be read, or that a
//! newer version wrote, is set aside and said so, never taken as empty and
//! written over.
//!
//! Writing is a thread's work ([`Keeper`]): a write is synced before it is
//! renamed into place, which the window does not wait for.

use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use airsplice_file::store::{Loaded, Store};
use serde::Serialize;

/// The version of every kept file this build writes.
pub const VERSION: u64 = 1;

/// What was read from a kept file, or its default when there is none or it
/// was set aside, and then what to tell the operator. `what` names the
/// document, as in "The show kept from last time".
pub fn read<T: Default>(loaded: Loaded<T>, what: &str) -> (T, Option<String>) {
    match loaded {
        Loaded::Read(document) => (document, None),
        Loaded::Missing => (T::default(), None),
        Loaded::SetAside(aside) => {
            let notice = aside.notice(what);
            log::warn!("{notice}");
            (T::default(), Some(notice))
        }
    }
}

/// What waits to be written to a kept file, and whether a write is under
/// way.
struct Slot<T> {
    /// The newest only: a copy not written before a newer came is not
    /// worth writing.
    pending: Option<T>,
    writing: bool,
    stop: bool,
    /// How many writes were made.
    written: usize,
}

/// What a writer's thread and those who hand it work share.
pub struct Writes<T>(Mutex<Slot<T>>, Condvar);

/// What a writer is doing, to wait for it at quit whatever it writes.
pub trait Busy: Send + Sync {
    /// Nothing is waiting and nothing is being written.
    fn idle(&self) -> bool;
    /// How many writes were made.
    fn written(&self) -> usize;
}

impl<T> Writes<T> {
    fn slot(&self) -> std::sync::MutexGuard<'_, Slot<T>> {
        self.0.lock().unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// Wait, up to `limit`, until everything handed over is written.
    fn flush(&self, limit: Duration) {
        let until = Instant::now() + limit;
        let mut slot = self.slot();
        while slot.pending.is_some() || slot.writing {
            let Some(left) = until.checked_duration_since(Instant::now()) else { return };
            slot = self.1.wait_timeout(slot, left).unwrap_or_else(std::sync::PoisonError::into_inner).0;
        }
    }
}

impl<T: Serialize> Writes<T> {
    fn run(&self, store: &Store) {
        loop {
            let mut slot = self.slot();
            while slot.pending.is_none() {
                if slot.stop {
                    return;
                }
                slot = self.1.wait(slot).unwrap_or_else(std::sync::PoisonError::into_inner);
            }
            let document = slot.pending.take().expect("checked above");
            slot.writing = true;
            drop(slot);
            if let Err(e) = store.save(&document) {
                log::warn!("could not keep {}: {e}", store.path().display());
            }
            let mut slot = self.slot();
            (slot.writing, slot.written) = (false, slot.written + 1);
            drop(slot);
            self.1.notify_all();
        }
    }
}

impl<T: Send> Busy for Writes<T> {
    fn idle(&self) -> bool {
        let slot = self.slot();
        slot.pending.is_none() && !slot.writing
    }

    fn written(&self) -> usize {
        self.slot().written
    }
}

/// How long [`Keeper::flush`] waits for the last write.
const FLUSH: Duration = Duration::from_secs(10);

/// The writer of one kept file: a thread that takes the newest document
/// handed to it and writes it, so an edit (or each update of a drag) never
/// waits for pretty-printing, a sync and a rename.
pub struct Keeper<T> {
    writes: Arc<Writes<T>>,
    thread: Option<std::thread::JoinHandle<()>>,
}

impl<T: Serialize + Send + 'static> Keeper<T> {
    /// A writer to `store`, the one the file was read through: it knows
    /// whether a file that could not be set aside is still in the way. Its
    /// thread is called `name`.
    pub fn start(name: &str, store: Store) -> Self {
        let writes = Arc::new(Writes(Mutex::new(Slot { pending: None, writing: false, stop: false, written: 0 }), Condvar::new()));
        let theirs = writes.clone();
        let thread = std::thread::Builder::new().name(name.into()).spawn(move || theirs.run(&store)).expect("spawn a kept file's writer");
        Keeper { writes, thread: Some(thread) }
    }

    /// Hand `document` over to be written, without waiting. One still
    /// waiting when a newer comes is not written, only the newest is.
    pub fn keep(&self, document: T) {
        self.writes.slot().pending = Some(document);
        self.writes.1.notify_all();
    }

    /// What the writer is doing, to wait for it at quit.
    pub fn writes(&self) -> Arc<dyn Busy> {
        self.writes.clone()
    }

    /// Wait until what was handed to `keep` is written.
    pub fn flush(&self) {
        self.writes.flush(FLUSH);
    }
}

impl<T> Drop for Keeper<T> {
    /// What was last handed to `keep` is written before the writer goes.
    fn drop(&mut self) {
        if let Some(thread) = self.thread.take() {
            self.writes.slot().stop = true;
            self.writes.1.notify_all();
            let _ = thread.join();
        }
    }
}
