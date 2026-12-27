//! Playback: GO, BACK, Release, Record and Update, the master and blackout.

use super::*;

impl Console {
    pub(in crate::ui) fn go(&mut self, _: &Go, _: &mut Window, cx: &mut Context<Self>) {
        self.go_next(cx);
    }

    /// GO, from the key, the button or a remote.
    pub(in crate::ui) fn go_next(&mut self, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).go();
    }

    pub(in crate::ui) fn go_to(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).go_to(number);
    }

    pub(in crate::ui) fn back(&mut self, _: &Back, _: &mut Window, cx: &mut Context<Self>) {
        self.go_back(cx);
    }

    pub(in crate::ui) fn go_back(&mut self, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).back();
    }

    pub(in crate::ui) fn release(&mut self, _: &Release, _: &mut Window, cx: &mut Context<Self>) {
        self.release_cues(cx);
    }

    pub(in crate::ui) fn release_cues(&mut self, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).release();
    }

    pub(in crate::ui) fn record(&mut self, _: &Record, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if self.desk.as_mut(cx).record() {
            self.changed(cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn update(&mut self, _: &Update, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if self.desk.as_mut(cx).update() {
            self.changed(cx);
        }
        cx.notify();
    }

    pub(in crate::ui) fn clear_programmer(&mut self, _: &ClearProgrammer, _: &mut Window, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).clear_programmer();
    }

    pub(in crate::ui) fn set_blackout(&mut self, on: bool, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).set_blackout(on);
    }

    pub(in crate::ui) fn set_master(&mut self, level: f32, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).set_master(level);
    }
}
