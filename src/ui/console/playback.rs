//! Playback: GO, BACK, Release, Record and Update, the master and blackout.

use super::*;

impl Console {
    pub(in crate::ui) fn go(&mut self, _: &Go, _: &mut Window, cx: &mut Context<Self>) {
        self.go_next(cx);
    }

    /// GO, from the key, the button or a remote.
    pub(in crate::ui) fn go_next(&mut self, cx: &mut Context<Self>) {
        self.playing(|c| {
            let now = c.now();
            match c.engine.go(&c.show, now) {
                Some(n) => c.fire(n),
                None => c.set_notice(crate::playback::no_next(&c.show), false),
            }
        });
        cx.notify();
    }

    pub(in crate::ui) fn go_to(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        self.playing(|c| {
            let now = c.now();
            if let Some(n) = c.engine.go_to(&c.show, number, now) {
                c.fire(n);
            }
        });
        cx.notify();
    }

    pub(in crate::ui) fn back(&mut self, _: &Back, _: &mut Window, cx: &mut Context<Self>) {
        self.go_back(cx);
    }

    pub(in crate::ui) fn go_back(&mut self, cx: &mut Context<Self>) {
        self.playing(|c| {
            let now = c.now();
            c.engine.back(&c.show, now);
        });
        cx.notify();
    }

    pub(in crate::ui) fn release(&mut self, _: &Release, _: &mut Window, cx: &mut Context<Self>) {
        self.release_cues(cx);
    }

    pub(in crate::ui) fn release_cues(&mut self, cx: &mut Context<Self>) {
        self.playing(|c| {
            let now = c.now();
            c.engine.release(&c.show, now);
        });
        cx.notify();
    }

    pub(in crate::ui) fn record(&mut self, _: &Record, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if let Some(n) = self.blind_cue() {
            self.set_notice(format!("Editing cue {n} blind: changes are already in it"), false);
            cx.notify();
            return;
        }
        let after = self.cue_selected.filter(|n| self.show.cues.iter().any(|c| c.number == *n));
        match self.playing(|c| {
            let now = c.now();
            c.engine.record(&mut c.show, after, now)
        }) {
            Ok(n) => {
                self.cue_selected = Some(n);
                self.set_notice(self.stored_notice("Recorded", n), false);
            }
            Err(e) => self.set_notice(e.to_string(), true),
        }
        self.changed(cx);
    }

    /// The cue Update adds to: the one open in the cue editor, or else
    /// the active one.
    pub(in crate::ui) fn update_target(&self) -> Option<CueNumber> {
        self.cue_selected.filter(|n| self.show.cues.iter().any(|c| c.number == *n)).or(self.engine.active())
    }

    pub(in crate::ui) fn update(&mut self, _: &Update, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if let Some(n) = self.blind_cue() {
            self.set_notice(format!("Editing cue {n} blind: changes are already in it"), false);
            cx.notify();
            return;
        }
        let target = self.update_target();
        match self.playing(|c| {
            let now = c.now();
            c.engine.update(&mut c.show, target, now)
        }) {
            Ok(n) => self.set_notice(self.stored_notice("Updated", n), false),
            Err(e) => self.set_notice(e.to_string(), true),
        }
        self.changed(cx);
    }

    /// What Record or Update says: whether what was set is still on stage.
    pub(super) fn stored_notice(&self, what: &str, n: CueNumber) -> String {
        if self.engine.programmer.is_empty() {
            format!("{what} cue {n}")
        } else {
            format!("{what} cue {n}. What you set stays on stage until you Clear.")
        }
    }

    pub(in crate::ui) fn clear_programmer(&mut self, _: &ClearProgrammer, _: &mut Window, cx: &mut Context<Self>) {
        self.engine.programmer.clear();
        self.push_frame();
        cx.notify();
    }

    pub(in crate::ui) fn set_blackout(&mut self, on: bool, cx: &mut Context<Self>) {
        self.playing(|c| c.engine.blackout = on);
        cx.notify();
    }

    pub(in crate::ui) fn set_master(&mut self, level: f32, cx: &mut Context<Self>) {
        self.playing(|c| c.engine.grand_master = level.clamp(0.0, 1.0));
        cx.notify();
    }
}
