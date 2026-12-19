//! What was on stage when the console was last open, brought back when it
//! opens again: the cue gone to, what was set by hand, the grand master
//! and Blackout. Whether to, is this computer's to choose; it is kept, with
//! the stage, beside the working show (`stage.json`).

use std::time::{Duration, Instant};

use serde::{Deserialize, Serialize};

use super::*;
use crate::engine::Stage;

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
    /// Where it is kept; none in tests that keep nothing.
    store: Option<PathBuf>,
    /// Whether the stage is brought back.
    pub on: bool,
    /// The stage as last written, and when.
    kept: Stage,
    at: Option<Instant>,
}

impl Remembered {
    /// What is kept beside the working show at `store`, and the stage to
    /// bring back, if it is to be.
    pub fn open(store: Option<&Path>) -> (Self, Option<Stage>) {
        let store = store.and_then(Path::parent).map(|d| d.join("stage.json"));
        let kept: Kept = store
            .as_deref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|b| serde_json::from_slice(&b).map_err(|e| log::warn!("ignoring the unreadable stage: {e}")).ok())
            .unwrap_or_default();
        (Remembered { store, on: kept.remember, kept: kept.stage.clone(), at: None }, kept.remember.then_some(kept.stage))
    }

    fn write(&mut self, stage: Stage) {
        (self.kept, self.at) = (stage, Some(Instant::now()));
        let Some(path) = &self.store else { return };
        let write = || -> std::io::Result<()> {
            if let Some(dir) = path.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = path.with_extension("tmp");
            std::fs::write(&tmp, serde_json::to_vec_pretty(&Kept { remember: self.on, stage: self.kept.clone() })?)?;
            std::fs::rename(&tmp, path)
        };
        if let Err(e) = write() {
            log::warn!("could not keep the stage at {}: {e}", path.display());
        }
    }
}

impl Console {
    /// Keep the stage if it has changed, now or, when it was written a
    /// moment ago, at a tick soon.
    pub(super) fn keep_stage(&mut self, now: bool) {
        if !self.remembered.on || !(now || self.remembered.at.is_none_or(|at| at.elapsed() >= EVERY)) {
            return;
        }
        let stage = self.engine.stage();
        if stage != self.remembered.kept {
            self.remembered.write(stage);
        }
    }

    /// Bring the stage back at the next launch, or start dark.
    pub(in crate::ui) fn set_remember_stage(&mut self, on: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.remembered.on = on;
        // Off, nothing of the stage stays on disk.
        self.remembered.write(if on { self.engine.stage() } else { Stage::default() });
        cx.notify();
    }
}
