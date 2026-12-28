//! Blind: editing the cue open in the cue editor without playing it. The
//! desk keeps whether it is (`Desk::toggle_blind`); the window shows Live.

use super::*;

impl Console {
    pub(in crate::ui) fn toggle_blind(&mut self, _: &Blind, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let toggled = self.desk.as_mut(cx).toggle_blind();
        match toggled {
            Ok(true) => self.view = View::Live,
            Ok(false) => {}
            Err(why) => self.desk.as_mut(cx).set_notice(why, false),
        }
        cx.notify();
    }
}
