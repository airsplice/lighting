//! Drawing the console.

use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, KeyContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, Rgba, Stateful,
    Window, div, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb,
};

use super::color;
use super::console::*;
use super::icons::Icon;
use super::theme::Theme;
use super::widgets::*;
use crate::engine::Source;
use crate::show::{FixtureKind, MscFormat, Param, Protocol};

const CUE_PANEL_WIDTH: f32 = 320.;
const PROGRAMMER_WIDTH: f32 = 272.;

/// Eos's colors for where a value comes from.
fn source_color(source: Source) -> Hsla {
    match source {
        Source::Manual => Theme::error(),
        Source::Up => Theme::accent(),
        Source::Down => Theme::success(),
        Source::Tracked => rgb(0xc678dd).into(),
        Source::Home => Theme::text_muted(),
    }
}

/// Color swatches: label, red, green, blue, white.
const SWATCHES: [(&str, [f32; 4]); 9] = [
    ("White", [1.0, 1.0, 1.0, 1.0]),
    ("Red", [1.0, 0.0, 0.0, 0.0]),
    ("Amber", [1.0, 0.5, 0.0, 0.0]),
    ("Yellow", [1.0, 0.9, 0.0, 0.0]),
    ("Green", [0.0, 1.0, 0.0, 0.0]),
    ("Cyan", [0.0, 1.0, 1.0, 0.0]),
    ("Blue", [0.0, 0.0, 1.0, 0.0]),
    ("Magenta", [1.0, 0.0, 1.0, 0.0]),
    ("Lavender", [0.6, 0.4, 1.0, 0.0]),
];

fn color_of(rgbw: [f32; 4]) -> Hsla {
    let w = rgbw[3] * 0.6;
    Rgba { r: (rgbw[0] + w).min(1.0), g: (rgbw[1] + w).min(1.0), b: (rgbw[2] + w).min(1.0), a: 1.0 }.into()
}

/// Channels as a desk writes them: "1 thru 3 + 7".
pub fn channel_list(channels: impl IntoIterator<Item = u32>) -> String {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for c in channels {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == c => *end = c,
            _ => runs.push((c, c)),
        }
    }
    runs.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a} thru {b}") }).collect::<Vec<_>>().join(" + ")
}

impl Console {
    fn field_el(&self, field: Field, placeholder: &str, cx: &mut Context<Self>) -> impl IntoElement {
        let (text, editing) = self.field_shown(field);
        super::widgets::field(field.id(), &text, placeholder, editing, self.invalid == Some(field)).debug_selector(move || field.id().to_string()).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.start_editing(field, cx);
            }),
        )
    }

    fn render_title_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = |id: &'static str, label: &'static str, glyph: Icon, view: View, cx: &mut Context<Self>| {
            let on = self.view == view;
            div()
                .id(id)
                .h(px(24.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(4.))
                .text_sm()
                .when(on, |el| el.bg(Theme::selected()))
                .text_color(if on { Theme::text() } else { Theme::text_muted() })
                .hover(|s| s.bg(Theme::hover()))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.show_view(view, cx)))
                .child(icon(glyph, px(13.), if on { Theme::accent() } else { Theme::text_muted() }))
                .child(label)
        };
        div()
            .id("title-bar")
            .h(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .bg(Theme::title_bar_bg())
            .border_b_1()
            .border_color(Theme::border_variant())
            .pl(if cfg!(target_os = "macos") { px(80.) } else { px(12.) })
            .pr(px(8.))
            .on_click(|e: &ClickEvent, window, _| {
                if e.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_sm()
                    .min_w_0()
                    .child(div().text_color(Theme::text()).font_weight(FontWeight::MEDIUM).child("airsplice-lighting"))
                    .child(icon(Icon::ChevronRight, px(12.), Theme::text_placeholder()))
                    .child(div().text_color(Theme::text_muted()).overflow_hidden().whitespace_nowrap().child(self.show_name()))
                    .when(self.dirty, |el| el.child(div().debug_selector(|| "unsaved".into()).size(px(6.)).flex_none().rounded_full().bg(Theme::text_muted())))
                    .child(
                        button("tb-save", if self.dirty { "Save" } else { "Saved" }, None, Tone::Plain, true)
                            .h(px(22.))
                            .ml(px(4.))
                            .text_xs()
                            .debug_selector(|| "save".into())
                            .on_click(cx.listener(|this, _, window, cx| this.save_show(&SaveShow, window, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(tab("tab-live", "Live", Icon::Bulb, View::Live, cx))
                    .child(tab("tab-patch", "Patch", Icon::Grid, View::Patch, cx))
                    .child(div().w(px(6.)))
                    .child(icon_button("tb-settings", Icon::Settings, self.settings_open, cx.listener(|this, _, window, cx| this.open_settings(&OpenSettings, window, cx)))),
            )
            .into_any_element()
    }

    fn render_cues(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = self.now();
        let active = self.engine.active();
        let pending = self.engine.pending(&self.show).map(|c| c.number);
        let progress = self.engine.progress(now);
        let rows = self.show.cues.iter().enumerate().map(|(ix, cue)| {
            let number = cue.number;
            let is_active = active == Some(number);
            let is_pending = pending == Some(number);
            let selected = self.cue_selected == Some(number);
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
        }).collect::<Vec<_>>();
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
                    .child(heading(format!("CUES  {}", self.show.cues.len())))
                    .child(div().flex_1())
                    .when(self.show.cues.len() > 1, |el| {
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
                    .overflow_y_scroll()
                    .when(self.show.cues.is_empty(), |el| {
                        el.child(div().px(px(10.)).py(px(8.)).text_sm().text_color(Theme::text_placeholder()).child("Set some levels, then press Record to make cue 1."))
                    })
                    .children(rows),
            )
            .children(editor)
            .into_any_element()
    }

    fn render_cue_editor(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let number = self.cue_selected?;
        self.show.cues.iter().find(|c| c.number == number)?;
        let row = |label: &str, field: Field, placeholder: &str, cx: &mut Context<Self>| {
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
                                    button("cue-blind", if self.blind { "Done" } else { "Edit blind" }, Some(Icon::Sliders), if self.blind { Tone::Primary } else { Tone::Plain }, true)
                                        .debug_selector(|| "blind".into())
                                        .on_click(cx.listener(|this, _, window, cx| this.toggle_blind(&Blind, window, cx))),
                                )
                                .child(button("cue-go-to", "Go to", Some(Icon::Play), Tone::Plain, true).on_click(cx.listener(move |this, _, _, cx| this.go_to(number, cx))))
                                .child(icon_button("cue-delete", Icon::Trash, false, cx.listener(move |this, _, _, cx| this.delete_cue(number, cx))))
                                .child(icon_button("cue-close", Icon::Close, false, cx.listener(|this, _, _, cx| {
                                    this.commit_editing(cx);
                                    this.cue_selected = None;
                                    this.blind = false;
                                    cx.notify();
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
                .child(div().text_xs().text_color(Theme::text_placeholder()).child("Fade and follow in seconds. Follow starts the next cue that long after this one."))
                .into_any_element(),
        )
    }

    fn render_live(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
        if self.show.patch.is_empty() {
            return self.render_welcome(window, cx);
        }
        let look = self.look();
        let tiles = self.show.patch.iter().map(|f| {
            let channel = f.channel;
            let selected = self.selected.contains(&channel);
            let get = |p: Param| look.get(&(channel, p)).copied().unwrap_or(p.home());
            let intensity = get(Param::Intensity);
            let source = self.source((channel, Param::Intensity));
            let color_source = [Param::Red, Param::Green, Param::Blue, Param::White, Param::Pan, Param::Tilt, Param::Clip, Param::Control, Param::Volume]
                .into_iter()
                .filter(|p| f.kind.params().contains(p))
                .map(|p| self.source((channel, p)))
                .find(|s| *s != Source::Home);
            let level = (intensity * 100.0).round() as u32;
            let detail = match f.kind {
                FixtureKind::MovingHead => Some(format!("P {} T {}", Param::Pan.format(get(Param::Pan)), Param::Tilt.format(get(Param::Tilt)))),
                FixtureKind::Player => Some(format!("Clip {}", Param::Clip.format(get(Param::Clip)))),
                _ => None,
            };
            let swatch = f.kind.has_color().then(|| color_of([get(Param::Red), get(Param::Green), get(Param::Blue), get(Param::White)]));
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
                        .when_some(color_source.filter(|_| f.kind.has_color()), |el, s| el.child(div().size(px(5.)).rounded_full().bg(source_color(s)))),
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

    fn render_welcome(&self, window: &Window, cx: &mut Context<Self>) -> AnyElement {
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

    /// A value that can be clicked and typed over, right-aligned.
    fn value_el(&self, field: Field, shown: String, color: Hsla, width: f32, cx: &mut Context<Self>) -> Stateful<gpui::Div> {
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
    fn param_color(&self, p: Param) -> Hsla {
        if self.blind_cue().is_some() {
            let source = self.selected.iter().filter(|c| self.show.fixture(**c).is_some_and(|f| f.kind.params().contains(&p))).map(|c| self.source((*c, p))).next();
            return source.filter(|s| *s != Source::Home).map_or(Theme::text(), source_color);
        }
        if self.selected.iter().any(|c| self.engine.programmer.contains_key(&(*c, p))) { Theme::error() } else { Theme::text() }
    }

    /// A parameter's label and typed value, over its slider.
    fn param_slider(&self, p: Param, cx: &mut Context<Self>) -> gpui::Div {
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
    fn param_ranges(&self, p: Param, ranges: &'static [crate::show::Range], cx: &mut Context<Self>) -> gpui::Div {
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

    fn render_color(&self, cx: &mut Context<Self>) -> gpui::Div {
        let modes = ColorMode::ALL.map(|m| {
            pill(gpui::SharedString::from(format!("color-mode-{m:?}")), m.label(), self.color_mode == m)
                .debug_selector(move || format!("color mode {}", m.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.set_color_mode(m, cx)))
        });
        let header = div().flex().items_center().justify_between().child(div().text_xs().text_color(Theme::text_muted()).child("Color")).child(div().flex().gap(px(4.)).children(modes));
        let body = match self.color_mode {
            ColorMode::Swatches => {
                let swatches = SWATCHES.iter().enumerate().map(|(i, (name, rgbw))| {
                    let rgbw = *rgbw;
                    div()
                        .id(("swatch", i))
                        .debug_selector(move || format!("swatch {name}"))
                        .size(px(22.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(Theme::border())
                        .bg(color_of(rgbw))
                        .cursor_pointer()
                        .hover(|s| s.border_color(Theme::text()))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_color(rgbw, cx)))
                });
                div().flex().flex_wrap().gap(px(4.)).children(swatches)
            }
            ColorMode::Hsv => self.render_hsv(cx),
            ColorMode::Rgb => {
                let params: Vec<Param> = self.selected_params().into_iter().filter(|p| p.is_color()).collect();
                let hex = self.shown_rgb().map(color::to_hex).unwrap_or_default();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(params.into_iter().map(|p| self.param_slider(p, cx)))
                    .child(div().flex().items_center().justify_between().text_xs().child(div().text_color(Theme::text_muted()).child("Hex")).child(self.value_el(Field::Hex, hex, Theme::text(), 72., cx)))
            }
        };
        div().flex().flex_col().gap(px(8.)).child(header).child(body)
    }

    fn render_hsv(&self, cx: &mut Context<Self>) -> gpui::Div {
        let [h, s, v] = self.shown_hsv();
        let rgba = |[r, g, b]: [f32; 3]| -> Hsla { Rgba { r, g, b, a: 1.0 }.into() };
        let pure = rgba(color::hsv_to_rgb(h, 1.0, 1.0));
        let white: Hsla = gpui::white();
        let black: Hsla = gpui::black();
        let handle = |border: Hsla| div().absolute().size(px(12.)).ml(px(-6.)).mt(px(-6.)).rounded_full().border_2().border_color(border).shadow_sm();
        let square = div()
            .id("color-square")
            .debug_selector(|| "color square".into())
            .relative()
            .w_full()
            .h(px(120.))
            .rounded(px(4.))
            .bg(pure)
            .cursor_crosshair()
            .child(div().absolute().inset_0().rounded(px(4.)).bg(linear_gradient(90., linear_color_stop(white, 0.), linear_color_stop(white.opacity(0.), 1.))))
            .child(div().absolute().inset_0().rounded(px(4.)).bg(linear_gradient(180., linear_color_stop(black.opacity(0.), 0.), linear_color_stop(black, 1.))))
            .child(bounds_probe(self.slider_bounds(Drag::SatVal)))
            .child(handle(if v > 0.6 && s < 0.4 { black } else { white }).left(relative(s)).top(relative(1.0 - v)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.start_drag(Drag::SatVal, e.position, e.modifiers.shift, cx);
            }));
        let hues = (0..6).map(|i| {
            let from = rgba(color::hsv_to_rgb(i as f32 * 60.0, 1.0, 1.0));
            let to = rgba(color::hsv_to_rgb((i + 1) as f32 * 60.0, 1.0, 1.0));
            div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)))
        });
        let strip = div()
            .id("hue-strip")
            .debug_selector(|| "hue strip".into())
            .relative()
            .w_full()
            .h(px(14.))
            .cursor_pointer()
            .child(div().size_full().flex().rounded(px(3.)).overflow_hidden().children(hues))
            .child(bounds_probe(self.slider_bounds(Drag::Hue)))
            .child(div().absolute().top(px(-2.)).bottom(px(-2.)).w(px(4.)).ml(px(-2.)).left(relative(h / 360.0)).rounded(px(2.)).border_1().border_color(black).bg(white))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.start_drag(Drag::Hue, e.position, e.modifiers.shift, cx);
            }));
        let labeled = |label: &'static str, field: Field, shown: String, cx: &mut Context<Self>| {
            div().flex().items_center().gap(px(2.)).text_xs().child(div().text_color(Theme::text_muted()).child(label)).child(self.value_el(field, shown, Theme::text(), 40., cx))
        };
        let hex = self.shown_rgb().map(color::to_hex).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(square)
            .child(strip)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(labeled("H", Field::Hue, format!("{}°", h.round() as u32 % 360), cx))
                    .child(labeled("S", Field::Saturation, format!("{}%", (s * 100.0).round() as u32), cx))
                    .child(labeled("B", Field::Brightness, format!("{}%", (v * 100.0).round() as u32), cx)),
            )
            .child(div().flex().items_center().justify_between().text_xs().child(div().text_color(Theme::text_muted()).child("Hex")).child(self.value_el(Field::Hex, hex, Theme::text(), 72., cx)))
    }

    fn render_pan_tilt(&self, cx: &mut Context<Self>) -> gpui::Div {
        let pan = self.shown_value(Param::Pan).unwrap_or(0.5);
        let tilt = self.shown_value(Param::Tilt).unwrap_or(0.5);
        let manual = self.param_color(Param::Pan) == Theme::error() || self.param_color(Param::Tilt) == Theme::error();
        let ring = if manual { Theme::error() } else { Theme::accent() };
        let dragging = self.drag == Some(Drag::PanTilt);
        let line = || div().absolute().bg(Theme::border_variant());
        let pad = div()
            .id("pan-tilt")
            .debug_selector(|| "pan tilt pad".into())
            .relative()
            .w_full()
            .h(px(150.))
            .rounded(px(6.))
            .border_1()
            .border_color(if dragging { Theme::accent() } else { Theme::border_variant() })
            .bg(Theme::editor_bg())
            .cursor_crosshair()
            // Center lines: where the head points straight.
            .child(line().left(relative(0.5)).top_0().bottom_0().w(px(1.)))
            .child(line().top(relative(0.5)).left_0().right_0().h(px(1.)))
            // Guides through the handle.
            .child(div().absolute().left(relative(pan)).top_0().bottom_0().w(px(1.)).bg(ring.opacity(0.35)))
            .child(div().absolute().top(relative(1.0 - tilt)).left_0().right_0().h(px(1.)).bg(ring.opacity(0.35)))
            .child(bounds_probe(self.slider_bounds(Drag::PanTilt)))
            .child(
                div()
                    .absolute()
                    .left(relative(pan))
                    .top(relative(1.0 - tilt))
                    .ml(px(-12.))
                    .mt(px(-12.))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(ring)
                    .bg(Theme::panel_bg())
                    .shadow_sm()
                    .cursor_grab()
                    .child(icon(Icon::Move, px(12.), ring)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.start_drag(Drag::PanTilt, e.position, e.modifiers.shift, cx);
            }));
        let labeled = |p: Param, cx: &mut Context<Self>| {
            let v = self.shown_value(p).unwrap_or(0.5);
            div().flex().items_center().gap(px(2.)).text_xs().child(div().text_color(Theme::text_muted()).child(p.label())).child(self.value_el(Field::Param(p), format!("{}%", p.typed(v)), self.param_color(p), 52., cx))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().flex().items_center().justify_between().child(div().text_xs().text_color(Theme::text_muted()).child("Position")).child(
                button("pt-center", "Center", None, Tone::Plain, true).h(px(20.)).text_xs().on_click(cx.listener(|this, _, _, cx| {
                    this.set_param(Param::Pan, 0.5, cx);
                    this.set_param(Param::Tilt, 0.5, cx);
                })),
            ))
            .child(pad)
            .child(div().flex().items_center().justify_between().child(labeled(Param::Pan, cx)).child(labeled(Param::Tilt, cx)))
            .child(div().text_xs().text_color(Theme::text_placeholder()).child("Drag the handle. Hold Shift for fine moves."))
    }

    fn render_programmer(&self, cx: &mut Context<Self>) -> AnyElement {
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

    fn render_patch(&self, cx: &mut Context<Self>) -> AnyElement {
        let conflicts = self.show.conflicts();
        let kinds = FixtureKind::ALL.iter().map(|&k| pill(gpui::SharedString::from(format!("kind-{k:?}")), k.label(), self.add.kind == k).on_click(cx.listener(move |this, _, _, cx| this.set_add_kind(k, cx)))).collect::<Vec<_>>();
        let labeled = |label: &str, field: Field, width: f32, cx: &mut Context<Self>| {
            div().w(px(width)).flex().flex_col().gap(px(2.)).child(div().text_xs().text_color(Theme::text_muted()).child(label.to_string())).child(self.field_el(field, "", cx))
        };
        let footprint = self.add.kind.footprint();
        let header = |text: &str, width: Option<f32>| {
            let el = div().text_xs().text_color(Theme::text_placeholder()).child(text.to_string());
            match width {
                Some(w) => el.w(px(w)).flex_none(),
                None => el.flex_1().min_w_0(),
            }
        };
        let rows = self.show.patch.iter().map(|f| {
            let channel = f.channel;
            let conflict = conflicts.contains(&channel);
            div()
                .id(("patch-row", channel as usize))
                .h(px(32.))
                .flex()
                .items_center()
                .gap(px(10.))
                .px(px(8.))
                .border_b_1()
                .border_color(Theme::border_variant())
                .text_sm()
                .child(mono(channel.to_string()).w(px(48.)).flex_none())
                .child(div().flex_1().min_w_0().child(self.field_el(Field::FixtureName(channel), "No name", cx)))
                .child(one_line(div().text_color(Theme::text_muted())).w(px(150.)).flex_none().child(f.kind.label()))
                .child(div().w(px(64.)).flex_none().child(self.field_el(Field::FixtureUniverse(channel), "", cx)))
                .child(div().w(px(64.)).flex_none().child(self.field_el(Field::FixtureAddress(channel), "", cx)))
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_xs()
                        .text_color(if conflict { Theme::error() } else { Theme::text_placeholder() })
                        .when(conflict, |el| el.child(icon(Icon::Warning, px(12.), Theme::error())))
                        .child(if conflict { "Overlaps".to_string() } else { format!("to {}", f.last_address()) }),
                )
                .child(icon_button(("unpatch", channel as usize), Icon::Close, false, cx.listener(move |this, _, _, cx| this.remove_fixture(channel, cx))))
        }).collect::<Vec<_>>();
        div()
            .id("patch")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .bg(Theme::editor_bg())
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(Theme::border_variant())
                    .bg(Theme::panel_bg())
                    .child(heading("ADD FIXTURES"))
                    .child(div().flex().flex_wrap().gap(px(6.)).children(kinds))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(10.))
                            .child(labeled("How many", Field::AddCount, 72., cx))
                            .child(labeled("From channel", Field::AddChannel, 96., cx))
                            .child(labeled("Universe", Field::AddUniverse, 72., cx))
                            .child(labeled("Address", Field::AddAddress, 72., cx))
                            .child(button("patch-add", "Add", Some(Icon::Plus), Tone::Primary, true).on_click(cx.listener(|this, _, _, cx| this.add_fixtures(cx)))),
                    )
                    .child(div().text_xs().text_color(Theme::text_placeholder()).child(format!(
                        "{} uses {footprint} DMX channel{} each. Fixtures are numbered and addressed one after another.",
                        self.add.kind.label(),
                        if footprint == 1 { "" } else { "s" }
                    )))
                    .children(self.add.kind.note().map(|n| div().text_xs().text_color(Theme::warning()).child(n))),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(8.))
                            .child(header("CHANNEL", Some(48.)))
                            .child(header("NAME", None))
                            .child(header("TYPE", Some(150.)))
                            .child(header("UNIVERSE", Some(64.)))
                            .child(header("ADDRESS", Some(64.)))
                            .child(header("", Some(84.)))
                            .child(div().w(px(24.)).flex_none()),
                    )
                    .when(self.show.patch.is_empty(), |el| el.child(div().px(px(8.)).py(px(8.)).text_sm().text_color(Theme::text_placeholder()).child("Nothing patched yet.")))
                    .children(rows),
            )
            .into_any_element()
    }

    fn render_playback(&self, cx: &mut Context<Self>) -> AnyElement {
        let now = self.now();
        let active = self.engine.active_cue(&self.show);
        let pending = self.engine.pending(&self.show);
        let describe = |c: Option<&crate::show::Cue>| c.map_or("None".to_string(), |c| if c.label.is_empty() { c.number.to_string() } else { format!("{}  {}", c.number, c.label) });
        let progress = self.engine.progress(now);
        let master = self.engine.grand_master;
        let blackout = self.engine.blackout;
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

    fn render_status_bar(&self) -> AnyElement {
        let out = &self.show.output;
        let universes: Vec<u16> = self.output.frame().universes.keys().copied().collect();
        let dmx = match self.output.dmx_error() {
            Some(e) => (e, true),
            None if universes.is_empty() => (format!("{}: nothing patched", out.protocol.label()), false),
            None => {
                let to = if out.dmx_host.trim().is_empty() {
                    if out.protocol == Protocol::ArtNet { "broadcast".to_string() } else { "multicast".to_string() }
                } else {
                    out.dmx_host.trim().to_string()
                };
                let list = universes.iter().map(u16::to_string).collect::<Vec<_>>().join(", ");
                (format!("{} {to}, universe {list}", out.protocol.label()), false)
            }
        };
        let item = |text: String, error: bool| div().flex_none().text_color(if error { Theme::error() } else { Theme::text_muted() }).child(text);
        div()
            .h(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(10.))
            .bg(Theme::status_bar_bg())
            .border_t_1()
            .border_color(Theme::border_variant())
            .text_xs()
            .child(div().flex().items_center().gap(px(6.)).child(icon(Icon::Remote, px(12.), if dmx.1 { Theme::error() } else { Theme::text_muted() })).child(item(dmx.0, dmx.1)))
            .child(item(format!("OSC {}:{}", out.osc_host, out.osc_port), false))
            .child(match self.output.midi_status() {
                Ok(_) => item(format!("MSC device {}", if out.msc_device == 127 { "all".to_string() } else { out.msc_device.to_string() }), false),
                Err(e) => item(e, false),
            })
            .child(div().flex_1())
            .children(self.notice.as_ref().map(|(text, error)| one_line(div().text_color(if *error { Theme::error() } else { Theme::text_muted() })).flex_initial().child(text.clone())))
            .into_any_element()
    }

    fn render_settings(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.settings_open {
            return None;
        }
        let out = &self.show.output;
        let row = |label: &str, content: AnyElement| {
            div().flex().items_center().gap(px(12.)).child(div().w(px(96.)).flex_none().text_sm().text_color(Theme::text_muted()).child(label.to_string())).child(div().flex_1().min_w_0().child(content))
        };
        let note = |text: String| div().pl(px(108.)).text_xs().text_color(Theme::text_placeholder()).child(text);
        let protocols = div().flex().gap(px(6.)).children([Protocol::ArtNet, Protocol::Sacn].map(|p| {
            pill(gpui::SharedString::from(format!("protocol-{p:?}")), p.label(), out.protocol == p).on_click(cx.listener(move |this, _, _, cx| this.set_protocol(p, cx)))
        }));
        let formats = div().flex().gap(px(6.)).children(MscFormat::ALL.map(|f| {
            pill(gpui::SharedString::from(format!("msc-format-{f:?}")), f.label(), out.msc_format == f).on_click(cx.listener(move |this, _, _, cx| this.set_msc_format(f, cx)))
        }));
        let empty_host = if out.protocol == Protocol::ArtNet { "Broadcast" } else { "Multicast" };
        let midi = match self.output.midi_status() {
            Ok(name) => format!("Other apps on this computer see the MIDI input \"{name}\"."),
            Err(e) => e,
        };
        let section = |title: &str| div().pt(px(6.)).child(heading(title.to_string()));
        Some(
            div()
                .id("settings-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .items_start()
                .justify_center()
                .pt(px(72.))
                .bg(gpui::rgba(0x00000066))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.commit_editing(cx);
                    this.settings_open = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("settings")
                        .debug_selector(|| "settings".into())
                        .w(px(540.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(px(16.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(Theme::border())
                        .bg(Theme::elevated_bg())
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.commit_editing(cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child("Output"))
                                .child(icon_button("settings-close", Icon::Close, false, cx.listener(|this, _, _, cx| {
                                    this.commit_editing(cx);
                                    this.settings_open = false;
                                    cx.notify();
                                }))),
                        )
                        .child(section("DMX"))
                        .child(row("Protocol", protocols.into_any_element()))
                        .child(row("Send to", self.field_el(Field::DmxHost, empty_host, cx).into_any_element()))
                        .child(note(match out.protocol {
                            Protocol::ArtNet => "Empty reaches every Art-Net device on the network. An IP address sends to one node only.".into(),
                            Protocol::Sacn => "Empty sends each universe to its multicast group, which sACN devices listen to. An IP address sends to one node only.".into(),
                        }))
                        .child(section("OSC"))
                        .child(row("Host", self.field_el(Field::OscHost, "127.0.0.1", cx).into_any_element()))
                        .child(row("Port", self.field_el(Field::OscPort, "8000", cx).into_any_element()))
                        .child(note("Where each cue's OSC messages go. airsplice-player listens on port 8000.".into()))
                        .child(section("MIDI SHOW CONTROL"))
                        .child(row("Device ID", self.field_el(Field::MscDevice, "127", cx).into_any_element()))
                        .child(note("0 to 111 for one device; 127 reaches every device.".into()))
                        .child(row("Format", formats.into_any_element()))
                        .child(note(midi))
                        .into_any_element(),
                )
                .into_any_element(),
        )
    }
}

fn secs(s: f64) -> String {
    let t = format!("{s:.2}");
    format!("{}s", t.trim_end_matches('0').trim_end_matches('.'))
}

impl Render for Console {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut context = KeyContext::new_with_defaults();
        context.add(CONSOLE_CONTEXT);
        if self.editing.is_some() {
            context.add("editing");
        }
        let center = match self.view {
            View::Live => self.render_live(window, cx),
            View::Patch => self.render_patch(cx),
        };
        let settings = self.render_settings(cx);
        div()
            .id("root")
            .key_context(context)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(Theme::editor_bg())
            .text_color(Theme::text())
            .on_key_down(cx.listener(Self::editing_key))
            .on_action(cx.listener(Self::go))
            .on_action(cx.listener(Self::back))
            .on_action(cx.listener(Self::release))
            .on_action(cx.listener(Self::record))
            .on_action(cx.listener(Self::update))
            .on_action(cx.listener(Self::clear_programmer))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::full))
            .on_action(cx.listener(Self::out))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::new_show))
            .on_action(cx.listener(Self::open_show))
            .on_action(cx.listener(Self::save_show))
            .on_action(cx.listener(Self::save_show_as))
            .on_action(cx.listener(Self::open_demo))
            .on_action(cx.listener(Self::renumber_cues))
            .on_action(cx.listener(Self::toggle_blind))
            .on_action(cx.listener(|this, _: &ShowLive, _, cx| this.show_view(View::Live, cx)))
            .on_action(cx.listener(|this, _: &ShowPatch, _, cx| this.show_view(View::Patch, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.commit_editing(cx);
                window.focus(&this.focus);
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    this.update_drag(e.position, e.modifiers.shift, cx);
                } else if this.drag.is_some() {
                    this.end_drag(cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, e: &MouseUpEvent, _, cx| {
                if this.drag.is_some() {
                    this.update_drag(e.position, e.modifiers.shift, cx);
                    this.end_drag(cx);
                }
            }))
            .child(self.render_title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.render_cues(cx))
                    .child(center)
                    .when(self.view == View::Live && !self.show.patch.is_empty(), |el| el.child(self.render_programmer(cx))),
            )
            .child(self.render_playback(cx))
            .child(self.render_status_bar())
            .children(settings)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn channel_lists_read_as_a_desk_writes_them() {
        assert_eq!(super::channel_list([1, 2, 3, 7, 9, 10]), "1 thru 3 + 7 + 9 thru 10");
        assert_eq!(super::channel_list([5]), "5");
    }
}
