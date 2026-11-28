//! The programmer: the selected channels' values, typed or set with sliders and buttons, and Record and Update.

use super::*;

impl Console {
    /// A value that can be clicked and typed over, right-aligned.
    pub(super) fn value_el(&self, field: Field, shown: String, color: Hsla, width: f32, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
        let editing = self.editing.as_ref().filter(|e| e.field == field);
        let invalid = self.invalid == Some(field);
        div()
            .id(field.id())
            .debug_selector(move || field.id().to_string())
            .w(px(width))
            .h(px(20.))
            .px(px(4.))
            .flex()
            .flex_none()
            .items_center()
            .justify_end()
            .rounded(px(3.))
            .border_1()
            .border_color(if editing.is_some() {
                Theme::accent()
            } else if invalid {
                Theme::error()
            } else {
                gpui::transparent_black()
            })
            .when(editing.is_some(), |el| el.bg(Theme::editor_bg()))
            .hover(|s| s.border_color(Theme::border()))
            .cursor_text()
            .text_xs()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.start_editing(field, cx);
                }),
            )
            .map(|el| match editing {
                Some(e) if e.fresh => el.child(mono(e.text.clone()).rounded(px(2.)).bg(Theme::accent().opacity(0.35)).text_color(Theme::text())),
                Some(e) => el.child(mono(e.text.clone()).text_color(Theme::text())).child(caret()),
                None => el.child(mono(shown).text_color(color)),
            })
    }

    /// Where the selected channels' `param` comes from, for its color.
    pub(super) fn param_color(&self, p: Param) -> Hsla {
        if self.blind_cue().is_some() {
            let source = self.selected.iter().filter(|c| self.show.fixture(**c).is_some_and(|f| f.kind.params().contains(&p))).map(|c| self.source((*c, p))).next();
            return source.filter(|s| *s != Source::Home).map_or(Theme::text(), source_color);
        }
        if self.selected.iter().any(|c| self.engine.programmer.contains_key(&(*c, p))) { Theme::error() } else { Theme::text() }
    }

    /// A parameter's label and typed value, over its slider.
    pub(super) fn param_slider(&self, p: Param, cx: &mut Context<Self>) -> gpui::Div {
        let value = self.shown_value(p).unwrap_or(p.home());
        let manual = self.selected.iter().any(|c| self.engine.programmer.contains_key(&(*c, p)));
        let drag = Drag::Param(p);
        div()
            .flex()
            .flex_col()
            .gap(px(2.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .child(div().text_color(Theme::text_muted()).child(p.label()))
                    .child(self.value_el(Field::Param(p), p.format(value), self.param_color(p), 64., cx)),
            )
            .child(
                slider(gpui::SharedString::from(format!("slider-{}", p.label())), value, self.slider_bounds(drag), if manual { Theme::error() } else { Theme::accent() })
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.start_drag(drag, e.position, e.modifiers.shift, cx);
                    })),
            )
    }

    /// A parameter with named ranges: a button for each, and its level.
    pub(super) fn param_ranges(&self, p: Param, ranges: &'static [crate::show::Range], cx: &mut Context<Self>) -> gpui::Div {
        let value = self.shown_value(p).unwrap_or(p.home());
        let level = (value * 255.0).round() as u8;
        let buttons = ranges.iter().enumerate().map(|(i, r)| {
            let on = (r.low..=r.high).contains(&level);
            let v = r.value();
            pill(gpui::SharedString::from(format!("range-{}-{i}", p.label())), r.label, on)
                .debug_selector(move || format!("range {}", r.label))
                .on_click(cx.listener(move |this, _, _, cx| this.set_param(p, v, cx)))
        }).collect::<Vec<_>>();
        div()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_xs()
                    .child(div().text_color(Theme::text_muted()).child(p.label()))
                    .child(self.value_el(Field::Param(p), p.format(value), self.param_color(p), 64., cx)),
            )
            .child(div().flex().flex_wrap().gap(px(4.)).children(buttons))
    }

    pub(super) fn render_programmer(&self, cx: &mut Context<Self>) -> AnyElement {
        let params = self.selected_params();
        let manual = self.engine.programmer.len();
        let has_color = self.selected.iter().filter_map(|c| self.show.fixture(*c)).any(|f| f.kind.has_color());
        let has_position = params.contains(&Param::Pan) || params.contains(&Param::Tilt);
        let target = self.update_target();
        let can_update = target.is_some() && manual > 0;
        let ranges_of = |p: Param| self.selected.iter().filter_map(|c| self.show.fixture(*c)).map(|f| f.kind.ranges(p)).find(|r| !r.is_empty());
        let mut sections: Vec<AnyElement> = Vec::new();
        for &p in &params {
            if p.is_color() || p == Param::Pan || p == Param::Tilt {
                continue;
            }
            let el = match ranges_of(p) {
                Some(r) => self.param_ranges(p, r, cx),
                None => self.param_slider(p, cx),
            };
            let el = el.when(p == Param::Intensity, |el| {
                el.child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .child(button("int-out", "Out", None, Tone::Plain, true).on_click(cx.listener(|this, _, window, cx| this.out(&Out, window, cx))))
                        .child(button("int-half", "50", None, Tone::Plain, true).on_click(cx.listener(|this, _, _, cx| this.set_param(Param::Intensity, 0.5, cx))))
                        .child(button("int-full", "Full", None, Tone::Plain, true).on_click(cx.listener(|this, _, window, cx| this.full(&Full, window, cx)))),
                )
            });
            sections.push(el.into_any_element());
            // Color and position follow intensity, as on a desk.
            if p == Param::Intensity {
                if has_color {
                    sections.push(self.render_color(cx).into_any_element());
                }
                if has_position {
                    sections.push(self.render_pan_tilt(cx).into_any_element());
                }
            }
        }
        div()
            .w(px(PROGRAMMER_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .bg(Theme::panel_bg())
            .border_l_1()
            .border_color(Theme::border_variant())
            .child(div().h(px(32.)).flex_none().px(px(10.)).flex().items_center().child(match self.blind_cue() {
                Some(n) => heading(format!("BLIND  CUE {n}")).text_color(Theme::warning()),
                None => heading("PROGRAMMER"),
            }))
            .child(
                div()
                    .id("programmer")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .px(px(12.))
                    .pb(px(12.))
                    .flex()
                    .flex_col()
                    .gap(px(14.))
                    .map(|el| {
                        if self.selected.is_empty() {
                            el.child(div().text_sm().text_color(Theme::text_placeholder()).child("Click channels to select them. Shift-click adds to the selection."))
                        } else {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(div().text_sm().child(format!("Channel {}", channel_list(self.selected.iter().copied()))))
                                    .child(div().text_xs().text_color(Theme::text_placeholder()).child("Click a value to type it. Type a number for intensity.")),
                            )
                            .children(sections)
                        }
                    }),
            )
            .when_some(self.blind_cue(), |el, n| {
                el.child(
                    div()
                        .flex_none()
                        .p(px(10.))
                        .flex()
                        .flex_col()
                        .gap(px(8.))
                        .border_t_1()
                        .border_color(Theme::border_variant())
                        .child(div().text_xs().text_color(Theme::warning()).child(format!("What you set goes straight into cue {n}.")))
                        .child(div().flex().child(div().flex_1()).child(button("prog-blind-done", "Done", None, Tone::Primary, true).on_click(cx.listener(|this, _, window, cx| this.toggle_blind(&Blind, window, cx))))),
                )
            })
            .when(self.blind_cue().is_none(), |el| el.child(
                div()
                    .flex_none()
                    .p(px(10.))
                    .flex()
                    .flex_col()
                    .gap(px(8.))
                    .border_t_1()
                    .border_color(Theme::border_variant())
                    .child(div().text_xs().text_color(if manual > 0 { Theme::error() } else { Theme::text_placeholder() }).child(match manual {
                        0 => "Nothing set by hand".to_string(),
                        1 => "1 value set by hand".to_string(),
                        n => format!("{n} values set by hand"),
                    }))
                    .child(
                        div()
                            .flex()
                            .gap(px(6.))
                            .child(button("prog-clear", "Clear", None, Tone::Plain, manual > 0).on_click(cx.listener(|this, _, window, cx| this.clear_programmer(&ClearProgrammer, window, cx))))
                            .child(
                                button("prog-update", target.map_or("Update".to_string(), |n| format!("Update {n}")), None, Tone::Plain, can_update)
                                    .debug_selector(|| "update".into())
                                    .on_click(cx.listener(|this, _, window, cx| this.update(&Update, window, cx))),
                            )
                            .child(div().flex_1())
                            .child(button("prog-record", "Record", Some(Icon::Record), Tone::Primary, true).on_click(cx.listener(|this, _, window, cx| this.record(&Record, window, cx)))),
                    )
                    .child(div().text_xs().text_color(Theme::text_placeholder()).child(match (self.cue_selected.filter(|n| self.show.cues.iter().any(|c| c.number == *n)), self.engine.active()) {
                        (Some(n), _) => format!("Record adds a cue after cue {n}, the cue open on the left. Update adds to cue {n}."),
                        (None, Some(n)) => format!("Record adds a cue after cue {n}, the active cue. Update adds to it."),
                        (None, None) => "Record adds a cue at the end of the list.".to_string(),
                    })),
            ))
            .into_any_element()
    }
}
