//! The cue list: opening, renumbering and deleting cues.

use super::*;

impl Console {
    pub(in crate::ui) fn select_cue(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.desk.as_mut(cx).cue_selected = Some(number);
    }

    /// Number every cue 1, 2, 3 and on, after asking.
    pub(in crate::ui) fn renumber_cues(&mut self, _: &RenumberCues, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let count = self.desk.read(cx).show.cues.len();
        if self.desk.read(cx).show.cues.iter().enumerate().all(|(i, c)| c.number == CueNumber::whole(i as u32 + 1)) {
            self.desk.as_mut(cx).set_notice(if count == 0 { "No cues to renumber".to_string() } else { format!("Cues are already 1 to {count}") }, false);
            cx.notify();
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Renumber the cues 1 to {count}?"),
            Some("Point cues become whole numbers. Cue numbers written in a script or sent by other cues' MSC will no longer match."),
            &["Renumber", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| {
                    this.desk.as_mut(cx).renumber_all();
                    this.changed(cx);
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn delete_cue(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).delete_cue(number);
        self.changed(cx);
    }
}
