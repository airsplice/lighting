//! The timeline across the window, over playback: the custom preset open in it, one
//! cycle across a ruler, with a row for each track and the track's points
//! on it. Laid out as Airsplice Graphics lays out its own: a heading that
//! is all that shows when it is folded, a ruler with ticks and the
//! seconds, the tracks' names down the left, and a playhead. Zoomed in,
//! the ruler and the rows show the same part of the cycle and the names
//! stay where they are. See
//! `console::timeline` for what pressing and dragging do.

use gpui::CursorStyle;

use super::color_picker::{hue_strip, sat_val_square};
use super::*;
use crate::show::custom::{self, Value};
use crate::show::{Curve, Track};

/// The heading's height: all that shows when the timeline is folded.
const HEADING: f32 = 34.;
/// The height of the row of the preset's fields, and of the point's.
const FIELDS: f32 = 30.;
/// The ruler's height, and a row's: a track of levels is tall enough to
/// show a value as a height, a color track only as tall as its swatches.
const RULER: f32 = 34.;
const LEVEL_ROW: f32 = 76.;
const COLOR_ROW: f32 = 34.;
/// The column of track names, left of the ruler.
const NAMES: f32 = 148.;
/// Room either side of the cycle, and over and under a row's range, so a
/// point at an end is drawn whole.
const EDGE: f32 = 8.;
/// The least room a label on the ruler is given, so no two overlap.
const LABEL: f32 = 64.;
/// The color picker's width.
const PICKER: f32 = 236.;

/// The colors the picker always offers, before the ones the preset uses.
const QUICK: [(&str, [f32; 3]); 8] = [
    ("Red", [1.0, 0.0, 0.0]),
    ("Amber", [1.0, 0.5, 0.0]),
    ("Yellow", [1.0, 0.9, 0.0]),
    ("Green", [0.0, 1.0, 0.0]),
    ("Cyan", [0.0, 1.0, 1.0]),
    ("Blue", [0.0, 0.0, 1.0]),
    ("Magenta", [1.0, 0.0, 1.0]),
    ("White", [1.0, 1.0, 1.0]),
];

/// A number of seconds, as short as it can be written, to a thousandth.
fn seconds(t: f64) -> String {
    let r = (t * 1000.0).round() / 1000.0;
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") }
}

/// A level track's curve over the part of the cycle in view (from
/// `scroll`, at `zoom`), as a line with a faint fill to the middle. It is
/// worked out with the function the engine plays from, at every other
/// device pixel, and at each point and just before it, so a step is square.
fn curve(points: Vec<custom::Point>, scroll: f32, zoom: f32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let (w, h) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
            if w < 1.0 || h < 1.0 {
                return;
            }
            let span = 1.0 / zoom;
            let pieces = ((w * window.scale_factor() / 2.0).ceil() as usize).clamp(2, 4096);
            let mut moments: Vec<f32> = (0..=pieces).map(|i| scroll + span * i as f32 / pieces as f32).collect();
            for p in points.iter().filter(|p| p.at > scroll && p.at < scroll + span) {
                moments.extend([(p.at - 1e-5).max(scroll), p.at]);
            }
            moments.sort_by(f32::total_cmp);
            let spot = |at: f32, v: f32| bounds.origin + gpui::point(px((at - scroll) * zoom * w), px(h * (1.0 - v.clamp(-1.0, 1.0)) * 0.5));
            let line: Vec<_> = moments.iter().filter_map(|at| custom::sample(&points, *at).map(|v| spot(*at, v[0]))).collect();
            let (Some(first), Some(last)) = (line.first().copied(), line.last().copied()) else { return };
            // Between the curve and nothing, faintly.
            let middle = bounds.origin.y + px(h * 0.5);
            let mut area = gpui::PathBuilder::fill();
            area.move_to(gpui::point(first.x, middle));
            line.iter().for_each(|p| area.line_to(*p));
            area.line_to(gpui::point(last.x, middle));
            area.close();
            if let Ok(area) = area.build() {
                window.paint_path(area, Theme::accent().opacity(0.12));
            }
            let mut stroke = gpui::PathBuilder::stroke(px(1.75));
            stroke.move_to(first);
            line[1..].iter().for_each(|p| stroke.line_to(*p));
            if let Ok(stroke) = stroke.build() {
                window.paint_path(stroke, Theme::accent());
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// A color track's blend over the part of the cycle in view: a strip a
/// device pixel at a time, so it has no bands.
fn blend(points: Vec<custom::Point>, scroll: f32, zoom: f32) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |bounds, _, window, _| {
            let w = f32::from(bounds.size.width);
            if w < 1.0 {
                return;
            }
            let strips = ((w * window.scale_factor()).ceil() as usize).clamp(1, 8192);
            let wide = w / strips as f32;
            for i in 0..strips {
                let at = scroll + (i as f32 + 0.5) / strips as f32 / zoom;
                let Some(rgb) = custom::sample(&points, at) else { return };
                let strip = gpui::Bounds { origin: bounds.origin + gpui::point(px(i as f32 * wide), px(1.)), size: gpui::size(px(wide), bounds.size.height - px(2.)) };
                window.paint_quad(gpui::fill(strip, rgb_of(rgb)));
            }
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

fn rgb_of([r, g, b]: [f32; 3]) -> Hsla {
    Rgba { r, g, b, a: 1.0 }.into()
}

/// The playhead's line, `x` of the way along what is in view.
fn playhead(at: Option<f32>) -> Option<AnyElement> {
    at.filter(|x| (0.0..=1.0).contains(x)).map(|x| div().absolute().top_0().bottom_0().left(relative(x)).w(px(1.)).bg(Theme::error()).into_any_element())
}

impl Console {
    /// The timeline, when a custom preset is open in it.
    pub(super) fn render_timeline(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let preset = self.timeline_preset(cx)?;
        let folded = self.timeline.folded;
        let playing = self.preview_running(cx);
        // Where it is drawn: how far across what is in view.
        let at = self.playhead(cx).map(|x| self.timeline.place(x));
        let moment = self.playhead(cx);
        let zoom = self.timeline.zoom;
        let cycle = (preset.rate > 0.0).then(|| 1.0 / preset.rate as f64);
        let says = match (cycle, moment) {
            (Some(c), Some(x)) => format!("{} s a cycle, at {:.2} s", seconds(c), c * x as f64),
            (Some(c), None) => format!("{} s a cycle", seconds(c)),
            (None, _) => "Rate 0: it does not move".to_string(),
        };
        let changed = self.timeline.original.as_ref() != Some(preset);
        let heading = div()
            .h(px(HEADING))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(6.))
            .px(px(6.))
            .child(
                button("timeline-toggle", "Timeline", Some(if folded { Icon::ChevronRight } else { Icon::ChevronDown }), Tone::Plain, true)
                    .debug_selector(|| "timeline-toggle".into())
                    .on_click(cx.listener(|this, _, _, cx| this.fold_timeline(cx))),
            )
            .child(
                button("timeline-play", if playing { "Stop" } else { "Play" }, Some(if playing { Icon::Stop } else { Icon::Play }), Tone::Plain, true)
                    .debug_selector(|| "timeline-play".into())
                    .on_click(cx.listener(|this, _, _, cx| this.play_timeline(cx))),
            )
            .child(one_line(div().text_sm()).child(preset.name.clone()))
            .child(div().flex_none().debug_selector(|| "timeline-time".into()).text_xs().text_color(Theme::text_muted()).child(says))
            .child(icon_button("timeline-zoom-out", Icon::Minus, false, cx.listener(|this, _, _, cx| this.zoom_timeline(0.5, cx))).debug_selector(|| "timeline-zoom-out".into()))
            .child(mono(format!("{}%", (zoom * 100.0).round() as u32)).flex_none().debug_selector(|| "timeline-zoom".into()).text_xs().text_color(Theme::text_muted()))
            .child(icon_button("timeline-zoom-in", Icon::Plus, false, cx.listener(|this, _, _, cx| this.zoom_timeline(2.0, cx))).debug_selector(|| "timeline-zoom-in".into()))
            .child(button("timeline-fit", "Fit", None, Tone::Plain, zoom > 1.0).debug_selector(|| "timeline-fit".into()).on_click(cx.listener(|this, _, _, cx| this.fit_timeline(cx))))
            .child(button("timeline-revert", "Revert", Some(Icon::Refresh), Tone::Plain, changed).debug_selector(|| "timeline-revert".into()).when(changed, |el| el.on_click(cx.listener(|this, _, _, cx| this.revert_preset(cx)))))
            .child(button("timeline-duplicate", "Duplicate", None, Tone::Plain, true).debug_selector(|| "timeline-duplicate".into()).on_click(cx.listener(|this, _, _, cx| this.duplicate_open_preset(cx))))
            .child(button("timeline-delete", "Delete", Some(Icon::Trash), Tone::Danger, true).debug_selector(|| "timeline-delete".into()).on_click(cx.listener(|this, _, window, cx| this.delete_preset(window, cx))))
            .child(icon_button("timeline-close", Icon::Close, false, cx.listener(|this, _, _, cx| this.close_timeline(cx))).debug_selector(|| "timeline-close".into()));
        let panel = div()
            .id("timeline")
            .relative()
            .h(px(if folded { HEADING } else { self.timeline.height }))
            .flex_none()
            .flex()
            .flex_col()
            .bg(Theme::panel_bg())
            .border_t_1()
            .border_color(Theme::border_variant())
            // A press in the panel is not one on the channels behind it.
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.commit_editing(cx);
                window.focus(&this.focus);
            }))
            .child(heading);
        if folded {
            return Some(panel.into_any_element());
        }
        let rows = preset.tracks.iter().map(|(track, points)| self.timeline_row(*track, points, at, cx)).collect::<Vec<_>>();
        // Under them, the tracks it could still be given.
        let missing = Track::ALL.into_iter().filter(|t| !preset.tracks.contains_key(t)).map(|track| {
            pill(gpui::SharedString::from(format!("timeline-add-{track:?}")), track.label(), false)
                .debug_selector(move || format!("timeline-add-{}", track.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.add_track(track, cx)))
        }).collect::<Vec<_>>();
        let add = (!missing.is_empty()).then(|| {
            let says = if preset.tracks.is_empty() { "No tracks yet. Add one for what the preset is to drive:" } else { "Add a track:" };
            div().h(px(RULER)).flex_none().flex().items_center().gap(px(6.)).px(px(10.)).child(div().flex_none().text_xs().text_color(Theme::text_placeholder()).child(says)).children(missing)
        });
        let edge = div()
            .id("timeline-edge")
            .debug_selector(|| "timeline-edge".into())
            .absolute()
            .left_0()
            .right_0()
            .top(px(-3.))
            .h(px(6.))
            .cursor(CursorStyle::ResizeUpDown)
            .hover(|s| s.bg(Theme::accent().opacity(0.5)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.timeline_edge_down(f32::from(e.position.y), e.click_count >= 2, cx);
            }));
        Some(
            panel
                .child(self.timeline_fields(cx))
                .child(self.timeline_point_fields(cx))
                .child(div().h(px(RULER)).flex_none().flex().border_t_1().border_b_1().border_color(Theme::border_variant()).child(div().w(px(NAMES)).flex_none().border_r_1().border_color(Theme::border_variant())).child(self.timeline_ruler(cycle, at, cx)))
                .child(div().id("timeline-rows").flex_1().min_h_0().overflow_y_scroll().flex().flex_col().children(rows).children(add))
                .child(edge)
                .into_any_element(),
        )
    }

    /// The preset's own fields: its name, and the rate, size and spread it
    /// starts with.
    fn timeline_fields(&self, cx: &Context<Self>) -> gpui::Div {
        let labeled = |label: &'static str, field: Field, shown: String, width: f32| {
            div().flex().flex_none().items_center().gap(px(2.)).text_xs().child(div().text_color(Theme::text_muted()).child(label)).child(self.value_el(field, shown, Theme::text(), width, cx))
        };
        let text = |field: Field| self.field_text(field, cx);
        div()
            .h(px(FIELDS))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(10.))
            .px(px(10.))
            .child(div().flex_none().text_xs().text_color(Theme::text_muted()).child("Name"))
            .child(div().w(px(150.)).flex_none().child(self.field_el(Field::PresetName, "Preset", cx)))
            .child(labeled("Rate", Field::PresetRate, format!("{}/s", text(Field::PresetRate)), 56.))
            .child(labeled("Size", Field::PresetSize, format!("{}%", text(Field::PresetSize)), 48.))
            .child(labeled("Spread", Field::PresetSpread, text(Field::PresetSpread), 44.))
            .child(one_line(div().text_xs().text_color(Theme::text_placeholder())).child("What an effect running it starts with. Rate as cycles a second, or 4s for the seconds a cycle takes."))
    }

    /// The selected point's fields: where it is, its value or color, and
    /// how it gets to the next. With none selected, how to make one.
    fn timeline_point_fields(&self, cx: &Context<Self>) -> gpui::Div {
        let row = div().h(px(FIELDS)).flex_none().flex().items_center().gap(px(10.)).px(px(10.)).text_xs();
        let Some((track, _, point)) = self.timeline_point(cx) else {
            return row.child(one_line(div().text_color(Theme::text_placeholder())).child("Click a track to add a point. Drag a point sideways for its time and up or down for its value; hold Shift for small steps. Control and the wheel zooms."));
        };
        let labeled = |label: &'static str, field: Field, width: f32| {
            div().flex().flex_none().items_center().gap(px(2.)).child(div().text_color(Theme::text_muted()).child(label)).child(self.value_el(field, self.field_text(field, cx), Theme::text(), width, cx))
        };
        let curves = Curve::ALL.map(|curve| {
            pill(gpui::SharedString::from(format!("curve-{curve:?}")), curve.label(), point.curve == curve)
                .debug_selector(move || format!("curve {}", curve.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.set_curve(curve, cx)))
        });
        row.child(div().flex_none().text_color(Theme::text()).child(format!("{} point", track.label())))
            .child(labeled("At", Field::PointAt, 52.))
            .map(|el| match point.value {
                Value::Level(_) => el.child(labeled("Value", Field::PointValue, 52.)),
                // Its swatch opens the picker, which has the hex field while it is open.
                Value::Color(rgb) => el
                    .child(
                        div()
                            .id("point-swatch")
                            .debug_selector(|| "point-swatch".into())
                            .relative()
                            .w(px(28.))
                            .h(px(18.))
                            .flex_none()
                            .rounded(px(3.))
                            .border_1()
                            .border_color(if self.timeline.picker { Theme::accent() } else { Theme::border() })
                            .bg(rgb_of(rgb))
                            .cursor_pointer()
                            .hover(|s| s.border_color(Theme::text()))
                            .child(bounds_probe(self.timeline.swatch.clone()))
                            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                                cx.stop_propagation();
                                this.toggle_picker(cx);
                            })),
                    )
                    .when(!self.timeline.picker, |el| el.child(labeled("Hex", Field::PointColor, 72.))),
            })
            .child(div().flex_none().text_color(Theme::text_muted()).child("To the next"))
            .children(curves)
            .child(div().flex_1())
            .child(button("timeline-point-remove", "Remove", None, Tone::Plain, true).debug_selector(|| "timeline-point-remove".into()).on_click(cx.listener(|this, _, _, cx| {
                this.delete_point(cx);
            })))
    }

    /// The ruler: one cycle, a tick at every sixteenth (what a dragged
    /// point keeps to) with the seconds written at the quarters, and the
    /// playhead. A press or a drag on it moves the playhead.
    fn timeline_ruler(&self, cycle: Option<f64>, at: Option<f32>, cx: &Context<Self>) -> AnyElement {
        let mut marks: Vec<AnyElement> = Vec::new();
        let t = &self.timeline;
        let ticks = t.ticks();
        // A label at every so many ticks: as many as have room for one
        // each, so zoomed in they fill in and none overlap.
        let wide = t.ruler.get().map_or(600.0, |b| f32::from(b.size.width));
        let every = (0..=8).map(|i| 1usize << i).find(|n| *n as f32 / ticks * t.zoom * wide >= LABEL).unwrap_or(256);
        let (first, last) = ((t.scroll * ticks).floor() as usize, ((t.scroll + 1.0 / t.zoom) * ticks).ceil() as usize);
        for i in first..=last.min(ticks as usize) {
            let moment = i as f32 / ticks;
            let x = t.place(moment);
            if !(-0.001..=1.001).contains(&x) {
                continue;
            }
            let labeled = i % every == 0;
            marks.push(div().absolute().bottom_0().left(relative(x)).w(px(1.)).h(px(if labeled { 9. } else { 4. })).bg(Theme::border()).into_any_element());
            // Not at the end of the cycle, where it would run off the ruler.
            if labeled && moment < 1.0 {
                let label = match cycle {
                    Some(c) => format!("{} s", seconds(c * moment as f64)),
                    None => format!("{moment}"),
                };
                marks.push(div().absolute().bottom(px(1.)).left(relative(x)).pl(px(3.)).text_size(px(10.)).text_color(Theme::text_placeholder()).whitespace_nowrap().child(label).into_any_element());
            }
        }
        marks.push(div().absolute().top(px(1.)).left_0().pl(px(3.)).text_xs().text_color(Theme::text_muted()).whitespace_nowrap().child(if t.zoom > 1.0 { format!("{} to {} of the cycle", seconds(t.scroll as f64), seconds((t.scroll + 1.0 / t.zoom) as f64)) } else { "One cycle".to_string() }).into_any_element());
        if let Some(x) = at {
            // The playhead's line, with a head to take hold of.
            marks.push(div().absolute().top(px(16.)).left(relative(x)).ml(px(-4.)).w(px(9.)).h(px(7.)).rounded(px(2.)).bg(Theme::error()).into_any_element());
        }
        marks.extend(playhead(at));
        div()
            .id("timeline-ruler")
            .relative()
            .flex_1()
            .min_w_0()
            .overflow_hidden()
            .cursor(CursorStyle::ResizeLeftRight)
            .child(div().debug_selector(|| "timeline-ruler".into()).absolute().top_0().bottom_0().left(px(EDGE)).right(px(EDGE)).child(bounds_probe(self.timeline.ruler.clone())).children(marks))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, window, cx| {
                cx.stop_propagation();
                window.focus(&this.focus);
                this.timeline_ruler_down(e.position, cx);
            }))
            .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| {
                if this.timeline_wheel(e, cx) {
                    cx.stop_propagation();
                }
            }))
            .into_any_element()
    }

    /// A track's row: its name and the control that removes it, then its
    /// curve over the cycle with its points on it.
    fn timeline_row(&self, track: Track, points: &[custom::Point], at: Option<f32>, cx: &Context<Self>) -> AnyElement {
        let selected = self.timeline.selected.filter(|(t, _)| *t == track).map(|(_, i)| i);
        let mut drawn: Vec<AnyElement> = Vec::new();
        let (scroll, zoom) = (self.timeline.scroll, self.timeline.zoom);
        if track.is_color() {
            drawn.push(blend(points.to_vec(), scroll, zoom).into_any_element());
        } else {
            // Nothing at the middle, and the curve as the engine works it out.
            drawn.push(div().absolute().left_0().right_0().top(relative(0.5)).h(px(1.)).bg(Theme::border_variant()).into_any_element());
            drawn.push(curve(points.to_vec(), scroll, zoom).into_any_element());
        }
        for (i, point) in points.iter().enumerate() {
            let on = selected == Some(i);
            // One out of view is not drawn: it would lie over the names.
            let x = self.timeline.place(point.at);
            if !(-0.001..=1.001).contains(&x) {
                continue;
            }
            let el = div()
                .id(gpui::SharedString::from(format!("timeline-point-{track:?}-{i}")))
                .debug_selector(move || format!("timeline-point-{}-{i}", track.label()))
                .absolute()
                .left(relative(x))
                .size(px(11.))
                .ml(px(-5.5))
                .mt(px(-5.5))
                .border_1()
                .border_color(if on { Theme::accent() } else { Theme::editor_bg() })
                .cursor(CursorStyle::OpenHand)
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus);
                    this.timeline_point_down(track, i, e.position, e.click_count >= 2, cx);
                }));
            drawn.push(match point.value {
                Value::Level(v) => el.top(relative((1.0 - v.clamp(-1.0, 1.0)) * 0.5)).rounded_full().bg(if on { Theme::accent() } else { Theme::text() }).into_any_element(),
                Value::Color(rgb) => el.top(relative(0.5)).rounded(px(3.)).when(on, |el| el.border_2()).bg(rgb_of(rgb)).into_any_element(),
            });
        }
        drawn.extend(playhead(at));
        let tall = if track.is_color() { COLOR_ROW } else { LEVEL_ROW };
        div()
            .h(px(tall))
            .flex_none()
            .flex()
            .border_b_1()
            .border_color(Theme::border_variant().opacity(0.5))
            .child(
                div()
                    .debug_selector(move || format!("timeline-name-{}", track.label()))
                    .w(px(NAMES))
                    .flex_none()
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .border_r_1()
                    .border_color(Theme::border_variant())
                    .text_sm()
                    .child(one_line(div().text_color(if selected.is_some() { Theme::text() } else { Theme::text_muted() })).child(track.label()))
                    .child(
                        icon_button(gpui::SharedString::from(format!("timeline-remove-{track:?}")), Icon::Close, false, cx.listener(move |this, _, _, cx| this.remove_track(track, cx)))
                            .debug_selector(move || format!("timeline-remove-{}", track.label())),
                    ),
            )
            .child(
                div()
                    .id(gpui::SharedString::from(format!("timeline-track-{track:?}")))
                    .relative()
                    .flex_1()
                    .min_w_0()
                    .overflow_hidden()
                    .cursor_crosshair()
                    .when(selected.is_some(), |el| el.bg(Theme::selected().opacity(0.35)))
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        window.focus(&this.focus);
                        this.timeline_row_down(track, e.position, cx);
                    }))
                    .on_scroll_wheel(cx.listener(|this, e: &gpui::ScrollWheelEvent, _, cx| {
                        if this.timeline_wheel(e, cx) {
                            cx.stop_propagation();
                        }
                    }))
                    .child(div().debug_selector(move || format!("timeline-row-{}", track.label())).absolute().top(px(EDGE)).bottom(px(EDGE)).left(px(EDGE)).right(px(EDGE)).child(bounds_probe(self.timeline.row(track))).children(drawn)),
            )
            .into_any_element()
    }

    /// The color picker for the selected color point, over the window: a
    /// square and a strip as the programmer's has, the hex field, and
    /// swatches. A press outside it closes it; what it set stays.
    pub(super) fn render_point_picker(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let hsv = self.picker_hsv(cx).filter(|_| self.timeline.picker && !self.timeline.folded)?;
        let preset = self.timeline_preset(cx)?;
        // Over the swatch it opened from, and inside the window.
        const TALL: f32 = 262.;
        let view = window.viewport_size();
        let (left, top) = match self.timeline.swatch.get() {
            Some(b) => (f32::from(b.origin.x), f32::from(b.origin.y) - TALL - 6.),
            None => (160., f32::from(view.height) - TALL - 200.),
        };
        let (left, top) = (left.clamp(4., (f32::from(view.width) - PICKER - 4.).max(4.)), top.max(4.));
        // The quick colors, then the others this preset has, once each.
        let mut swatches: Vec<(String, [f32; 3])> = QUICK.iter().map(|(name, rgb)| (name.to_string(), *rgb)).collect();
        for point in preset.tracks.values().flatten() {
            if let Value::Color(rgb) = point.value {
                let hex = color::to_hex(rgb);
                if swatches.len() < 16 && !swatches.iter().any(|(_, have)| color::to_hex(*have) == hex) {
                    swatches.push((hex, rgb));
                }
            }
        }
        let swatches = swatches.into_iter().enumerate().map(|(i, (name, rgb))| {
            div()
                .id(("picker-swatch", i))
                .debug_selector(move || format!("picker swatch {name}"))
                .size(px(22.))
                .rounded(px(4.))
                .border_1()
                .border_color(Theme::border())
                .bg(rgb_of(rgb))
                .cursor_pointer()
                .hover(|s| s.border_color(Theme::text()))
                .on_click(cx.listener(move |this, _, _, cx| this.pick_swatch(rgb, cx)))
        });
        let square = sat_val_square("picker-square", "picker-square", hsv, self.timeline.square.clone()).on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.pick_down(true, e.position, cx);
        }));
        let strip = hue_strip("picker-hue", "picker-hue", hsv[0], self.timeline.strip.clone()).on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.pick_down(false, e.position, cx);
        }));
        let hex = self.field_text(Field::PointColor, cx);
        let picker = div()
            .id("picker")
            .debug_selector(|| "picker".into())
            .absolute()
            .left(px(left))
            .top(px(top))
            .w(px(PICKER))
            .p(px(10.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(px(6.))
            .border_1()
            .border_color(Theme::border())
            .bg(Theme::elevated_bg())
            .shadow_lg()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                cx.stop_propagation();
                this.commit_editing(cx);
                window.focus(&this.focus);
            }))
            .child(square)
            .child(strip)
            .child(div().flex().items_center().justify_between().text_xs().child(div().text_color(Theme::text_muted()).child("Hex")).child(self.value_el(Field::PointColor, hex, Theme::text(), 72., cx)))
            .child(div().flex().flex_wrap().gap(px(4.)).children(swatches));
        Some(
            div()
                .id("picker-outside")
                .absolute()
                .inset_0()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                    cx.stop_propagation();
                    this.close_picker(cx);
                    window.focus(&this.focus);
                }))
                .child(picker)
                .into_any_element(),
        )
    }

}
