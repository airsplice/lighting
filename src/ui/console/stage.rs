//! What was on stage when the console was last open, brought back when it
//! opens again: the cue gone to, what was set by hand, the grand master
//! and Blackout. Whether to, is this computer's to choose; it is kept, with
//! the stage, beside the working show (`stage.json`).

use std::sync::Arc;
use std::time::{Duration, Instant};

use airsplice_file::store::Store;
use serde::{Deserialize, Serialize};

use super::*;
use crate::engine::Stage;
use crate::kept::{self, Busy, Keeper};

/// How often the stage is written while it changes (a fader being moved).
const EVERY: Duration = Duration::from_secs(1);

#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Kept {
    remember: bool,
    stage: Stage,
}

impl Default for Kept {
    fn default() -> Self {
        Kept { remember: true, stage: Stage::default() }
    }
}

pub struct Remembered {
    /// The thread that keeps it; none in tests that keep nothing.
    keeper: Option<Keeper<Kept>>,
    /// Whether the stage is brought back.
    pub on: bool,
    /// The stage as last handed over to be written, and when.
    kept: Stage,
    at: Option<Instant>,
    /// Why the stage kept last time was not used, for the notice.
    pub problem: Option<String>,
}

impl Remembered {
    /// What is kept beside the working show at `store`, and the stage to
    /// bring back, if it is to be. A file that cannot be read is set aside
    /// and the console starts dark.
    pub fn open(store: Option<&Path>) -> (Self, Option<Stage>) {
        let store = store.and_then(Path::parent).map(|d| Store::new(d.join("stage.json"), kept::VERSION));
        let (kept, problem): (Kept, _) = store.as_ref().map_or_else(Default::default, |store| kept::read(store.load(), "The stage kept from last time"));
        let keeper = store.map(|store| Keeper::start("stage", store));
        (Remembered { keeper, on: kept.remember, kept: kept.stage.clone(), at: None, problem }, kept.remember.then_some(kept.stage))
    }

    /// Hand the stage to the writer's thread: a fader being moved does not
    /// wait for the file.
    fn write(&mut self, stage: Stage) {
        (self.kept, self.at) = (stage, Some(Instant::now()));
        if let Some(keeper) = &self.keeper {
            keeper.keep(Kept { remember: self.on, stage: self.kept.clone() });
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
}

impl Console {
    /// Keep the stage if it has changed, now or, when it was written a
    /// moment ago, at a tick soon.
    pub(super) fn keep_stage(&mut self, now: bool, cx: &App) {
        if !self.remembered.on || !(now || self.remembered.at.is_none_or(|at| at.elapsed() >= EVERY)) {
            return;
        }
        let stage = self.desk.read(cx).engine.stage();
        if stage != self.remembered.kept {
            self.remembered.write(stage);
        }
    }

    /// Bring the stage back at the next launch, or start dark.
    pub(in crate::ui) fn set_remember_stage(&mut self, on: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.remembered.on = on;
        // Off, nothing of the stage stays on disk.
        self.remembered.write(if on { self.desk.read(cx).engine.stage() } else { Stage::default() });
        cx.notify();
    }
}
