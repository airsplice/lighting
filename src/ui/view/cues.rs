//! The cue list, and the editor for the cue open in it.

use super::*;
use crate::show::{Cue, CueNumber};

/// What a cue does to effects, in words: "Starts Wave on 1 thru 6. Stops
/// effects on 11." None when it does nothing to them.
fn effects_said(cue: &Cue, show: &crate::show::Show) -> Option<String> {
    let starts: Vec<String> = cue.effects.iter().map(|s| format!("{} on {}", show.preset_label(s.effect.preset), channel_list(s.on()))).collect();
    let stops: std::collections::BTreeSet<u32> = cue.release.values().flatten().copied().collect();
    let mut said = Vec::new();
    if !starts.is_empty() {
        said.push(format!("Starts {}.", starts.join(", ")));
    }
    if !stops.is_empty() {
        said.push(format!("Stops effects on {}.", channel_list(stops)));
    }
    (!said.is_empty()).then(|| said.join(" "))
}

impl Console {
    pub(super) fn render_cues(&self, cx: &Context<Self>) -> AnyElement {
        let desk = self.desk.read(cx);
        // Only the rows in sight are made: a festival's list is thousands of cues,
        // and each would be made again every frame a fade runs.
        let list = gpui::uniform_list("cue-list", desk.show.cues.len(), cx.processor(|this, range: std::ops::Range<usize>, _, cx| {
            let now = this.now(cx);
            let active = this.desk.read(cx).engine.active();
            let pending = this.desk.read(cx).engine.pending(&this.desk.read(cx).show).map(|c| c.number);
            let progress = this.desk.read(cx).engine.progress(now);
            let end = range.end.min(this.desk.read(cx).show.cues.len());
            let start = range.start.min(end);
            this.desk.read(cx).show.cues[start..end].iter().enumerate().map(|(i, cue)| this.cue_row(start + i, cue, active, pending, progress, cx)).collect::<Vec<_>>()
        }))
        .flex_1()
        .min_h_0();
        let editor = self.render_cue_editor(cx);
        div()
            .w(px(CUE_PANEL_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .bg(Theme::panel_bg())
            .border_r_1()
            .border_color(Theme::border_variant())
            .child(
                div()
                    .h(px(32.))
                    .flex_none()
                    .px(px(10.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap(px(8.))
                    .child(heading(format!("CUES  {}", desk.show.cues.len())))
                    .child(div().flex_1())
                    .when(desk.show.cues.len() > 1, |el| {
                        el.child(
                            div()
                                .id("renumber")
                                .debug_selector(|| "renumber".into())
                                .text_xs()
                                .text_color(Theme::text_muted())
                                .cursor_pointer()
                                .hover(|s| s.text_color(Theme::text()))
                                .on_click(cx.listener(|this, _, window, cx| this.renumber_cues(&RenumberCues, window, cx)))
                                .child("Renumber"),
                        )
                    })
                    .child(mono("FADE").text_xs().text_color(Theme::text_placeholder())),
            )
            .child(
                div()
                    .id("cue-list")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .when(desk.show.cues.is_empty(), |el| {
                        el.child(div().px(px(10.)).py(px(8.)).text_sm().text_color(Theme::text_placeholder()).child("Set some levels, then press Record to make cue 1."))
                    })
                    .child(list),
            )
            .children(editor)
            .into_any_element()
    }

    /// One row of the cue list.
    fn cue_row(&self, ix: usize, cue: &Cue, active: Option<CueNumber>, pending: Option<CueNumber>, progress: Option<f32>, cx: &Context<Self>) -> gpui::Stateful<gpui::Div> {
        let number = cue.number;
        let is_active = active == Some(number);
        let is_pending = pending == Some(number);
        let selected = self.desk.read(cx).cue_selected == Some(number);
        let triggers = !cue.osc.trim().is_empty() || !cue.msc.trim().is_empty();
        div()
            .id(("cue", ix))
            .debug_selector(move || format!("cue {number}"))
            .relative()
            .h(px(28.))
            .flex()
            .items_center()
            .gap(px(8.))
            .px(px(8.))
            .text_sm()
            .border_l_2()
            .border_color(if is_active { Theme::success() } else if is_pending { Theme::warning() } else { gpui::transparent_black() })
            .when(selected, |el| el.bg(Theme::selected()))
            .hover(|s| s.bg(Theme::hover()))
            .cursor_pointer()
            .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                if e.click_count() == 2 {
                    this.go_to(number, cx);
                } else {
                    this.select_cue(number, cx);
                }
            }))
            .when_some(progress.filter(|_| is_active), |el, p| {
                el.child(div().absolute().left_0().top_0().bottom_0().w(gpui::relative(p)).bg(Theme::success().opacity(0.15)))
            })
            .child(mono(number.to_string()).w(px(44.)).flex_none().text_color(if is_active { Theme::success() } else { Theme::text() }))
            .child(one_line(div().text_color(if cue.label.is_empty() { Theme::text_placeholder() } else { Theme::text() })).child(if cue.label.is_empty() {
                "No label".to_string()
            } else {
                cue.label.clone()
            }))
            .when(triggers, |el| el.child(icon(Icon::Remote, px(12.), Theme::text_muted())))
            .when_some(cue.follow, |el, f| el.child(div().flex_none().text_xs().text_color(Theme::warning()).child(format!("F {}", secs(f)))))
            .child(mono(secs(cue.fade)).flex_none().w(px(40.)).flex().justify_end().text_xs().text_color(Theme::text_muted()))
    }

    pub(super) fn render_cue_editor(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let desk = self.desk.read(cx);
        let number = desk.cue_selected?;
        let cue = desk.show.cues.iter().find(|c| c.number == number)?;
        let row = |label: &str, field: Field, placeholder: &str, cx: &Context<Self>| {
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(div().w(px(52.)).flex_none().text_xs().text_color(Theme::text_muted()).child(label.to_string()))
                .child(div().flex_1().min_w_0().child(self.field_el(field, placeholder, cx)))
        };
        Some(
            div()
                .flex_none()
                .flex()
                .flex_col()
                .gap(px(6.))
                .p(px(10.))
                .border_t_1()
                .border_color(Theme::border_variant())
                .child(
                    div()
                        .flex()
                        .items_center()
                        .justify_between()
                        .child(heading(format!("CUE {number}")))
                        .child(
                            div()
                                .flex()
                                .gap(px(4.))
                                .child(
                                    button("cue-blind", if desk.blind { "Done" } else { "Edit blind" }, Some(Icon::Sliders), if desk.blind { Tone::Primary } else { Tone::Plain }, true)
                                        .debug_selector(|| "blind".into())
                                        .on_click(cx.listener(|this, _, window, cx| this.toggle_blind(&Blind, window, cx))),
                                )
                                .child(button("cue-go-to", "Go to", Some(Icon::Play), Tone::Plain, true).on_click(cx.listener(move |this, _, _, cx| this.go_to(number, cx))))
                                .child(icon_button("cue-delete", Icon::Trash, false, cx.listener(move |this, _, _, cx| this.delete_cue(number, cx))))
                                .child(icon_button("cue-close", Icon::Close, false, cx.listener(|this, _, _, cx| {
                                    this.commit_editing(cx);
                                    this.desk.as_mut(cx).cue_selected = None;
                                    this.desk.as_mut(cx).blind = false;
                                }))),
                        ),
                )
                .child(row("Number", Field::CueNumber, "", cx))
                .child(row("Label", Field::CueLabel, "No label", cx))
                .child(
                    div()
                        .flex()
                        .gap(px(8.))
                        .child(div().flex_1().child(row("Fade", Field::CueFade, "0", cx)))
                        .child(div().flex_1().child(row("Follow", Field::CueFollow, "Off", cx))),
                )
                .child(row("OSC", Field::CueOsc, "/airsplice/clip/2", cx))
                .child(row("MSC", Field::CueMsc, "GO 2", cx))
                .children(effects_said(cue, &desk.show).map(|said| div().debug_selector(|| "cue effects".into()).text_xs().text_color(Theme::text_muted()).child(said)))
                .child(div().text_xs().text_color(Theme::text_placeholder()).child("Fade and follow in seconds. Follow starts the next cue that long after this one."))
                .into_any_element(),
        )
    }
}
