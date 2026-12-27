//! The playback bar: GO, Back, the active and next cues, Release, the master and blackout.

use super::*;

impl Console {
    pub(super) fn render_playback(&self, cx: &Context<Self>) -> AnyElement {
        let desk = self.desk.read(cx);
        let now = self.now(cx);
        let active = desk.engine.active_cue(&desk.show);
        let pending = desk.engine.pending(&desk.show);
        let describe = |c: Option<&crate::show::Cue>| c.map_or("None".to_string(), |c| if c.label.is_empty() { c.number.to_string() } else { format!("{}  {}", c.number, c.label) });
        let progress = desk.engine.progress(now);
        let master = desk.engine.grand_master;
        let blackout = desk.engine.blackout;
        div()
            .h(px(64.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(12.))
            .bg(Theme::panel_bg())
            .border_t_1()
            .border_color(Theme::border_variant())
            .child(
                div()
                    .id("go")
                    .debug_selector(|| "go".into())
                    .h(px(44.))
                    .w(px(96.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .rounded(px(6.))
                    .bg(Theme::success())
                    .text_color(Theme::editor_bg())
                    .font_weight(FontWeight::BOLD)
                    .cursor_pointer()
                    .hover(|s| s.opacity(0.9))
                    .on_click(cx.listener(|this, _, window, cx| this.go(&Go, window, cx)))
                    .child(icon(Icon::Play, px(14.), Theme::editor_bg()))
                    .child("GO"),
            )
            .child(button("back", "Back", Some(Icon::SkipBack), Tone::Plain, active.is_some()).h(px(44.)).on_click(cx.listener(|this, _, window, cx| this.back(&Back, window, cx))))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .text_sm()
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().w(px(56.)).flex_none().text_xs().text_color(Theme::success()).child("ACTIVE"))
                            .child(one_line(div()).child(describe(active))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(div().w(px(56.)).flex_none().text_xs().text_color(Theme::warning()).child("NEXT"))
                            .child(one_line(div().text_color(Theme::text_muted())).child(describe(pending))),
                    )
                    .child(div().h(px(3.)).w_full().rounded_full().bg(Theme::track()).child(div().h_full().rounded_full().bg(Theme::success()).w(gpui::relative(progress.unwrap_or(if active.is_some() { 1.0 } else { 0.0 }))))),
            )
            .child(button("release", "Release", Some(Icon::Stop), Tone::Plain, active.is_some()).on_click(cx.listener(|this, _, window, cx| this.release(&Release, window, cx))))
            .child(
                div()
                    .w(px(150.))
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(2.))
                    .child(div().flex().justify_between().text_xs().child(div().text_color(Theme::text_muted()).child("Master")).child(mono(format!("{}%", (master * 100.0).round() as u32))))
                    .child(slider("master", master, self.slider_bounds(Drag::Master), Theme::accent()).on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.start_drag(Drag::Master, e.position, false, cx);
                    }))),
            )
            .child(
                div()
                    .id("blackout")
                    .debug_selector(|| "blackout".into())
                    .h(px(44.))
                    .px(px(10.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .rounded(px(6.))
                    .border_1()
                    .border_color(if blackout { Theme::error() } else { Theme::border() })
                    .bg(if blackout { Theme::error() } else { Theme::panel_bg() })
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(if blackout { Theme::editor_bg() } else { Theme::text_muted() })
                    .cursor_pointer()
                    .on_click(cx.listener(move |this, _, _, cx| this.set_blackout(!blackout, cx)))
                    .child("Blackout"),
            )
            .into_any_element()
    }
}
