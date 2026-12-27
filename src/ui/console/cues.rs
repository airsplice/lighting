//! The cue list: opening, renumbering and deleting cues.

use super::*;

impl Console {
    pub(in crate::ui) fn select_cue(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.cue_selected = Some(number);
        cx.notify();
    }

    /// Number every cue 1, 2, 3 and on, after asking.
    pub(in crate::ui) fn renumber_cues(&mut self, _: &RenumberCues, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let count = self.desk.show.cues.len();
        if self.desk.show.cues.iter().enumerate().all(|(i, c)| c.number == CueNumber::whole(i as u32 + 1)) {
            self.desk.set_notice(if count == 0 { "No cues to renumber".to_string() } else { format!("Cues are already 1 to {count}") }, false);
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
                    let moved = this.playing(|c| c.desk.engine.renumber_all(&mut c.desk.show));
                    if let Some(sel) = this.cue_selected {
                        this.cue_selected = moved.iter().find(|(from, _)| *from == sel).map_or(Some(sel), |(_, to)| Some(*to));
                    }
                    this.desk.set_notice(format!("Renumbered the cues 1 to {}", this.desk.show.cues.len()), false);
                    this.changed(cx);
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn delete_cue(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        self.playing(|c| {
            let now = c.now();
            c.desk.engine.delete(&mut c.desk.show, number, now);
        });
        if self.cue_selected == Some(number) {
            self.cue_selected = None;
            self.blind = false;
        }
        self.desk.set_notice(format!("Deleted cue {number}"), false);
        self.changed(cx);
    }
}
