//! The programmer: the selected channels' values, typed or set with sliders and buttons, and Record and Update.

use super::*;

impl Console {
    /// A value that can be clicked and typed over, right-aligned.
    pub(super) fn value_el(&self, field: Field, shown: String, color: Hsla, width: f32, cx: &Context<Self>) -> Stateful<gpui::Div> {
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
    pub(super) fn param_color(&self, p: Param, cx: &gpui::App) -> Hsla {
        let desk = self.desk.read(cx);
        if desk.blind_cue().is_some() {
            let source = desk.selected.iter().find_map(|c| desk.targets(*c, p).first().map(|t| desk.source((*c, *t))));
            return source.filter(|s| *s != Source::Home).map_or(Theme::text(), source_color);
        }
        if desk.is_manual(p) { Theme::error() } else { Theme::text() }
    }

    /// A parameter's label and typed value, over its slider.
    pub(super) fn param_slider(&self, p: Param, cx: &Context<Self>) -> gpui::Div {
        let desk = self.desk.read(cx);
        let info = desk.info(p);
        let value = desk.shown_value(p).unwrap_or(info.home);
        let manual = desk.is_manual(p);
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
                    .child(div().text_color(Theme::text_muted()).child(p.name()))
                    .child(self.value_el(Field::Param(p), info.format(value), self.param_color(p, cx), 64., cx)),
            )
            .child(
                slider(gpui::SharedString::from(format!("slider-{}", p.name())), value, self.slider_bounds(drag), if manual { Theme::error() } else { Theme::accent() })
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                        cx.stop_propagation();
                        this.start_drag(drag, e.position, e.modifiers.shift, cx);
                    })),
            )
    }

    /// A parameter with named ranges: a button for each, and its level.
    pub(super) fn param_ranges(&self, p: Param, cx: &Context<Self>) -> gpui::Div {
        let desk = self.desk.read(cx);
        let info = desk.info(p);
        let value = desk.shown_value(p).unwrap_or(info.home);
        let buttons = info.ranges.iter().enumerate().map(|(i, r)| {
            let on = r.contains(value);
            let v = r.value();
            let label = r.label.clone();
            let selector = format!("range {}", r.label);
            pill(gpui::SharedString::from(format!("range-{}-{i}", p.name())), if label.is_empty() { format!("{}-{}", r.low, r.high) } else { label }, on)
                .debug_selector(move || selector.clone())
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
                    .child(div().text_color(Theme::text_muted()).child(p.name()))
                    .child(self.value_el(Field::Param(p), info.format(value), self.param_color(p, cx), 64., cx)),
            )
            .child(div().flex().flex_wrap().gap(px(4.)).children(buttons))
    }

    /// Effects: the built-in presets the selected channels can run, the
    /// show's custom presets and the control that makes one, and the
    /// rate, size and spread of each effect running on the selection.
    pub(super) fn render_effects(&self, cx: &Context<Self>) -> Option<gpui::Div> {
        let desk = self.desk.read(cx);
        let presets = desk.presets();
        let running = desk.selected_effects();
        let pills = presets.into_iter().map(|preset| {
            // A preset that is running is clicked again to stop it.
            let on = running.iter().any(|(run, _)| run.effect.preset == preset);
            pill(gpui::SharedString::from(format!("effect-{preset:?}")), preset.label(), on)
                .debug_selector(move || format!("effect {}", preset.label()))
                .on_click(cx.listener(move |this, _, _, cx| if on { this.stop_effects(Some(preset.drives()), cx) } else { this.start_effect(preset, cx) }))
                .into_any_element()
        });
        // The show's custom presets after them, each with the control
        // that opens it in the timeline, and then the one that makes one.
        let custom = desk.show.presets.iter().flat_map(|preset| {
            let (id, name, open) = (preset.id, preset.name.clone(), self.timeline.preset == Some(preset.id));
            let (start, edit) = (format!("effect {name}"), format!("edit {name}"));
            [
                pill(gpui::SharedString::from(format!("effect-custom-{id}")), name, desk.custom_running(id))
                    .debug_selector(move || start.clone())
                    .on_click(cx.listener(move |this, _, _, cx| this.toggle_custom(id, cx)))
                    .into_any_element(),
                icon_button(gpui::SharedString::from(format!("effect-edit-{id}")), Icon::Sliders, open, cx.listener(move |this, _, _, cx| this.open_timeline(id, cx)))
                    .debug_selector(move || edit.clone())
                    .into_any_element(),
            ]
        });
        let new = pill("effect-new", "+ New", false).debug_selector(|| "effect new".into()).on_click(cx.listener(|this, _, _, cx| this.new_preset(cx))).into_any_element();
        let pills = pills.chain(custom).chain([new]).collect::<Vec<_>>();
        let knob = |label: &'static str, field: Field, shown: String, color: Hsla| {
            div().flex().items_center().justify_between().text_xs().child(div().text_color(Theme::text_muted()).child(label)).child(self.value_el(field, shown, color, 64., cx))
        };
        let rows = running.iter().map(|(run, by_hand)| {
            let (drives, effect) = (run.drives(), &run.effect);
            let color = if *by_hand { Theme::error() } else { Theme::text() };
            let text = |field: Field| self.field_text(field, cx);
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .child(one_line(div().text_xs().text_color(color)).child(format!("{} on {}", desk.show.preset_label(effect.preset), channel_list(effect.channels.iter().copied()))))
                        // A built-in preset that can be drawn as points is
                        // copied into a custom one, to change in the timeline.
                        .when(crate::show::Custom::from_builtin(effect.preset, 1).is_some(), |el| {
                            let (copied, label) = ((**effect).clone(), effect.preset.label());
                            el.child(
                                pill(gpui::SharedString::from(format!("effect-copy-{drives:?}")), "Copy to edit", false)
                                    .debug_selector(move || format!("copy {label}"))
                                    .on_click(cx.listener(move |this, _, _, cx| this.duplicate_preset(&copied, cx))),
                            )
                        }),
                )
                .child(knob("Rate", Field::EffectRate(drives), format!("{}/s", text(Field::EffectRate(drives))), color))
                .child(knob("Size", Field::EffectSize(drives), format!("{}%", text(Field::EffectSize(drives))), color))
                .child(knob("Spread", Field::EffectSpread(drives), text(Field::EffectSpread(drives)), color))
        }).collect::<Vec<_>>();
        let header = div()
            .flex()
            .items_center()
            .justify_between()
            .child(div().text_xs().text_color(Theme::text_muted()).child("Effects"))
            .child(button("effects-stop", "Stop", None, Tone::Plain, !running.is_empty()).debug_selector(|| "effects stop".into()).on_click(cx.listener(|this, _, _, cx| this.stop_effects(None, cx))));
        Some(div().flex().flex_col().gap(px(8.)).child(header).child(div().flex().flex_wrap().gap(px(4.)).children(pills)).children(rows))
    }

    pub(super) fn render_programmer(&self, cx: &Context<Self>) -> AnyElement {
        let desk = self.desk.read(cx);
        let params = desk.selected_params();
        let manual = desk.engine.set_by_hand();
        let has_color = desk.selected.iter().any(|c| desk.has_color(*c));
        let has_position = params.contains(&Param::PAN) || params.contains(&Param::TILT);
        let target = desk.update_target();
        let can_update = target.is_some() && manual > 0;
        let mut sections: Vec<AnyElement> = Vec::new();
        // Color and position come after intensity, as on a desk; a fixture
        // without intensity gets them first.
        let mut placed = !params.contains(&Param::INTENSITY);
        if placed {
            if has_color {
                sections.push(self.render_color(cx).into_any_element());
            }
            if has_position {
                sections.push(self.render_pan_tilt(cx).into_any_element());
            }
        }
        for &p in &params {
            if PICKER.contains(&p) || p == Param::PAN || p == Param::TILT {
                continue;
            }
            let el = if desk.info(p).ranges.is_empty() { self.param_slider(p, cx) } else { self.param_ranges(p, cx) };
            let el = el.when(p == Param::INTENSITY, |el| {
                el.child(
                    div()
                        .flex()
                        .gap(px(4.))
                        .child(button("int-out", "Out", None, Tone::Plain, true).on_click(cx.listener(|this, _, window, cx| this.out(&Out, window, cx))))
                        .child(button("int-half", "50", None, Tone::Plain, true).on_click(cx.listener(|this, _, _, cx| this.set_param(Param::INTENSITY, 0.5, cx))))
                        .child(button("int-full", "Full", None, Tone::Plain, true).on_click(cx.listener(|this, _, window, cx| this.full(&Full, window, cx)))),
                )
            });
            sections.push(el.into_any_element());
            if p == Param::INTENSITY && !placed {
                placed = true;
                if has_color {
                    sections.push(self.render_color(cx).into_any_element());
                }
                if has_position {
                    sections.push(self.render_pan_tilt(cx).into_any_element());
                }
            }
        }
        sections.extend(self.render_effects(cx).map(IntoElement::into_any_element));
        div()
            .w(px(PROGRAMMER_WIDTH))
            .flex_none()
            .flex()
            .flex_col()
            .bg(Theme::panel_bg())
            .border_l_1()
            .border_color(Theme::border_variant())
            .child(div().h(px(32.)).flex_none().px(px(10.)).flex().items_center().child(match desk.blind_cue() {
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
                        if desk.selected.is_empty() {
                            el.child(div().text_sm().text_color(Theme::text_placeholder()).child("Click channels to select them. Shift-click adds to the selection."))
                        } else {
                            el.child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap(px(2.))
                                    .child(div().text_sm().child(format!("Channel {}", channel_list(desk.selected.iter().copied()))))
                                    .child(div().text_xs().text_color(Theme::text_placeholder()).child("Click a value to type it. Type a number for intensity.")),
                            )
                            .children(sections)
                        }
                    }),
            )
            .when_some(desk.blind_cue(), |el, n| {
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
            .when(desk.blind_cue().is_none(), |el| el.child(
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
                    .child(div().text_xs().text_color(Theme::text_placeholder()).child(match (desk.cue_selected.filter(|n| desk.show.cues.iter().any(|c| c.number == *n)), desk.engine.active()) {
                        (Some(n), _) => format!("Record adds a cue after cue {n}, the cue open on the left. Update adds to cue {n}."),
                        (None, Some(n)) => format!("Record adds a cue after cue {n}, the active cue. Update adds to it."),
                        (None, None) => "Record adds a cue at the end of the list.".to_string(),
                    })),
            ))
            .into_any_element()
    }
}
