//! Live: a tile per channel, or the welcome on an empty show.

use super::*;

impl Console {
    pub(super) fn render_live(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.show.patch.is_empty() {
            return self.render_welcome(window, cx);
        }
        let look = self.look();
        let tiles = self.show.patch.iter().map(|f| {
            let channel = f.channel;
            let selected = self.selected.contains(&channel);
            // The first control doing each shared parameter's job.
            let first = |p: Param| self.targets(channel, p).first().copied();
            let info = |p: Param| first(p).and_then(|t| self.show.info(channel, t));
            let get = |p: Param, home: f32| first(p).and_then(|t| look.get(&(channel, t)).copied()).unwrap_or(home);
            let intensity = get(Param::INTENSITY, 0.0);
            let source = first(Param::INTENSITY).map_or(Source::Home, |t| self.source((channel, t)));
            // Where the rest comes from, for the dot under the level.
            let color_source = self.show.params(f).into_iter().filter(|i| i.attribute != airsplice_fixture::Attribute::Intensity).map(|i| self.source((channel, i.param))).find(|s| *s != Source::Home);
            let level = (intensity * 100.0).round() as u32;
            let detail = match (info(Param::PAN), info(Param::TILT), info(Param::CLIP)) {
                (Some(pan), Some(tilt), _) => Some(format!("P {} T {}", pan.format(get(Param::PAN, pan.home)), tilt.format(get(Param::TILT, tilt.home)))),
                (_, _, Some(clip)) => Some(format!("Clip {}", clip.format(get(Param::CLIP, 0.0)))),
                _ => None,
            };
            let has_color = self.has_color(channel);
            let swatch = has_color.then(|| {
                match self.shown_rgb_of(channel) {
                    Some([r, g, b]) => color_of([r, g, b, 0.0]),
                    None => color_of([1.0, 1.0, 1.0, 0.0]),
                }
            });
            div()
                .id(("tile", channel as usize))
                .debug_selector(move || format!("tile {channel}"))
                .w(px(88.))
                .h(px(74.))
                .flex()
                .flex_col()
                .justify_between()
                .p(px(6.))
                .rounded(px(6.))
                .border_1()
                .border_color(if selected { Theme::accent() } else { Theme::border_variant() })
                .bg(if selected { Theme::selected() } else { Theme::panel_bg() })
                .cursor_pointer()
                .hover(|s| s.border_color(Theme::border()))
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.commit_editing(cx);
                    this.click_channel(channel, e.modifiers.shift || e.modifiers.platform || e.modifiers.control, cx);
                }))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(mono(channel.to_string()).text_xs().font_weight(FontWeight::SEMIBOLD).text_color(if selected { Theme::accent() } else { Theme::text_muted() }))
                        .child(one_line(div().text_xs().text_color(Theme::text_placeholder())).child(f.name.clone())),
                )
                .child(
                    div()
                        .text_lg()
                        .font_weight(FontWeight::SEMIBOLD)
                        .text_color(if level == 0 && source == Source::Home { Theme::text_placeholder() } else { source_color(source) })
                        .child(if level == 100 { "Full".to_string() } else { level.to_string() }),
                )
                .child(
                    div()
                        .h(px(12.))
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .when_some(swatch, |el, c| el.child(div().w(px(18.)).h(px(6.)).rounded_full().bg(c)))
                        .when_some(detail, |el, d| el.child(one_line(div().text_xs().text_color(color_source.map_or(Theme::text_placeholder(), source_color))).child(d)))
                        .when_some(color_source.filter(|_| has_color), |el, s| el.child(div().size(px(5.)).rounded_full().bg(source_color(s)))),
                )
        }).collect::<Vec<_>>();
        div()
            .id("live")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .bg(Theme::editor_bg())
            .p(px(12.))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                if !(e.modifiers.shift || e.modifiers.platform) {
                    this.selected.clear();
                    cx.notify();
                }
            }))
            .children(self.blind_cue().map(|n| {
                let on_stage = self.engine.active() == Some(n);
                div()
                    .mb(px(12.))
                    .px(px(10.))
                    .py(px(6.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(Theme::warning())
                    .bg(Theme::warning().opacity(0.12))
                    .text_sm()
                    .child(div().font_weight(FontWeight::SEMIBOLD).text_color(Theme::warning()).child(format!("BLIND  Cue {n}")))
                    .child(one_line(div().text_color(Theme::text_muted())).child(if on_stage {
                        "This cue is on stage, so changes show live."
                    } else {
                        "Showing this cue's look. Changes go into the cue; the stage is not affected."
                    }))
                    .child(button("blind-done", "Done", None, Tone::Plain, true).on_click(cx.listener(|this, _, window, cx| this.toggle_blind(&Blind, window, cx))))
            }))
            .child(div().flex().flex_wrap().gap(px(8.)).children(tiles))
            .into_any_element()
    }

    pub(super) fn render_welcome(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        let key = |action: &dyn gpui::Action| Console::key_for(window, action);
        let hint = |k: String, what: &str| {
            div()
                .flex()
                .gap(px(10.))
                .child(mono(k).w(px(96.)).flex_none().text_color(Theme::text_muted()))
                .child(div().text_color(Theme::text_placeholder()).child(what.to_string()))
        };
        div()
            .flex_1()
            .min_w_0()
            .bg(Theme::editor_bg())
            .flex()
            .items_center()
            .justify_center()
            .child(
                div()
                    .w(px(420.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .child(div().text_xl().font_weight(FontWeight::SEMIBOLD).child("Start with your rig"))
                    .child(div().text_sm().text_color(Theme::text_muted()).child(
                        "Patch your fixtures, select channels and set their levels, then Record a cue. GO plays the cues in order.",
                    ))
                    .child(
                        div()
                            .flex()
                            .gap(px(8.))
                            .child(button("welcome-patch", "Add fixtures", Some(Icon::Plus), Tone::Primary, true).debug_selector(|| "welcome-patch-button".into()).on_click(cx.listener(|this, _, _, cx| this.show_view(View::Patch, cx))))
                            .child(button("welcome-demo", "Open the demo show", Some(Icon::Bulb), Tone::Plain, true).debug_selector(|| "welcome-demo-button".into()).on_click(cx.listener(|this, _, window, cx| this.open_demo(&OpenDemo, window, cx)))),
                    )
                    .child(
                        div()
                            .mt(px(8.))
                            .flex()
                            .flex_col()
                            .gap(px(4.))
                            .text_sm()
                            .child(hint(key(&Go), "GO: the next cue"))
                            .child(hint(key(&Back), "BACK: the cue before"))
                            .child(hint(key(&Record), "Record what you set as a new cue"))
                            .child(hint(key(&Full), "Selected channels to full"))
                            .child(hint(key(&Out), "Selected channels out"))
                            .child(hint(key(&ClearProgrammer), "Clear what you set by hand")),
                    ),
            )
            .into_any_element()
    }
}
