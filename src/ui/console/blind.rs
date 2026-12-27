//! Blind: editing the cue open in the cue editor without playing it.

use super::*;

impl Console {
    /// The cue being edited blind.
    pub(in crate::ui) fn blind_cue(&self) -> Option<CueNumber> {
        self.cue_selected.filter(|n| self.blind && self.desk.show.cues.iter().any(|c| c.number == *n))
    }

    pub(in crate::ui) fn toggle_blind(&mut self, _: &Blind, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if self.blind {
            self.blind = false;
        } else if self.cue_selected.is_some() {
            self.blind = true;
            self.view = View::Live;
        } else {
            self.desk.set_notice("Click a cue first to edit it blind", false);
        }
        cx.notify();
    }

    /// The look the channels show: the cue being edited blind, or the stage.
    pub(in crate::ui) fn look(&self) -> Look {
        match self.blind_cue() {
            Some(n) => self.desk.engine.tracked_at(&self.desk.show, n),
            None => self.desk.engine.look(&self.desk.show, self.now()),
        }
    }
}
