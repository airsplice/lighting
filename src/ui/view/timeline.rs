//! The timeline across the window, over playback: the custom preset open in it, one
//! cycle across a ruler, with a row for each track and the track's points
//! on it. Laid out as Airsplice Graphics lays out its own: a heading that
//! is all that shows when it is folded, a ruler with ticks and the
//! seconds, the tracks' names down the left, and a playhead. See
//! `console::timeline` for what pressing and dragging do.

use gpui::CursorStyle;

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
/// How many pieces a curve is drawn in.
const PIECES: usize = 96;

/// A number of seconds, as short as it can be written.
fn seconds(t: f64) -> String {
    let r = (t * 100.0).round() / 100.0;
    if r.fract() == 0.0 { format!("{}", r as i64) } else { format!("{r}") }
}

fn rgb_of([r, g, b]: [f32; 3]) -> Hsla {
    Rgba { r, g, b, a: 1.0 }.into()
}

/// The playhead's line, `x` of the way along.
fn playhead(at: Option<f32>) -> Option<AnyElement> {
    at.map(|x| div().absolute().top_0().bottom_0().left(relative(x)).w(px(1.)).bg(Theme::error()).into_any_element())
}

impl Console {
    /// The timeline, when a custom preset is open in it.
    pub(super) fn render_timeline(&self, cx: &Context<Self>) -> Option<AnyElement> {
        let preset = self.timeline_preset(cx)?;
        let folded = self.timeline.folded;
        let playing = self.preview_running(cx);
        let at = self.playhead(cx);
        let cycle = (preset.rate > 0.0).then(|| 1.0 / preset.rate as f64);
        let says = match (cycle, at) {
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
            return row.child(one_line(div().text_color(Theme::text_placeholder())).child("Click a track to add a point. Drag a point sideways for its time and up or down for its value; hold Shift for small steps."));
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
                Value::Color(rgb) => el.child(div().size(px(14.)).flex_none().rounded(px(3.)).border_1().border_color(Theme::border()).bg(rgb_of(rgb))).child(labeled("Hex", Field::PointColor, 72.)),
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
        for i in 0..=16 {
            let x = i as f32 / 16.0;
            let quarter = i % 4 == 0;
            marks.push(div().absolute().bottom_0().left(relative(x)).w(px(1.)).h(px(if quarter { 9. } else { 4. })).bg(Theme::border()).into_any_element());
            // Not at the end, where it would run off the ruler.
            if quarter && i < 16 {
                let label = match cycle {
                    Some(c) => format!("{} s", seconds(c * x as f64)),
                    None => format!("{x}"),
                };
                marks.push(div().absolute().bottom(px(1.)).left(relative(x)).pl(px(3.)).text_size(px(10.)).text_color(Theme::text_placeholder()).child(label).into_any_element());
            }
        }
        marks.push(div().absolute().top(px(1.)).left_0().pl(px(3.)).text_xs().text_color(Theme::text_muted()).child("One cycle").into_any_element());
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
            .into_any_element()
    }

    /// A track's row: its name and the control that removes it, then its
    /// curve over the cycle with its points on it.
    fn timeline_row(&self, track: Track, points: &[custom::Point], at: Option<f32>, cx: &Context<Self>) -> AnyElement {
        let selected = self.timeline.selected.filter(|(t, _)| *t == track).map(|(_, i)| i);
        let mut drawn: Vec<AnyElement> = Vec::new();
        let piece = 1.0 / PIECES as f32;
        if track.is_color() {
            // The blend between the points, in blocks.
            for i in 0..PIECES {
                let x = i as f32 * piece;
                if let Some(rgb) = custom::sample(points, x + piece * 0.5) {
                    drawn.push(div().absolute().top(px(6.)).bottom(px(6.)).left(relative(x)).w(relative(piece * 1.2)).bg(rgb_of(rgb)).into_any_element());
                }
            }
        } else {
            // Nothing at the middle, and the curve as the engine works it
            // out, each piece from its value at one side to the other's.
            drawn.push(div().absolute().left_0().right_0().top(relative(0.5)).h(px(1.)).bg(Theme::border_variant()).into_any_element());
            let height = |x: f32| custom::sample(points, x).map(|v| (1.0 - v[0].clamp(-1.0, 1.0)) * 0.5);
            for i in 0..PIECES {
                let x = i as f32 * piece;
                let (Some(a), Some(b)) = (height(x), height((x + piece).min(0.9999))) else { continue };
                drawn.push(div().absolute().left(relative(x)).w(relative(piece)).top(relative(a.min(b))).h(relative((a - b).abs())).min_h(px(2.)).mt(px(-1.)).bg(Theme::accent().opacity(0.8)).into_any_element());
            }
        }
        for (i, point) in points.iter().enumerate() {
            let on = selected == Some(i);
            let el = div()
                .id(gpui::SharedString::from(format!("timeline-point-{track:?}-{i}")))
                .debug_selector(move || format!("timeline-point-{}-{i}", track.label()))
                .absolute()
                .left(relative(point.at))
                .size(px(11.))
                .ml(px(-5.5))
                .mt(px(-5.5))
                .border_1()
                .border_color(if on { Theme::accent() } else { Theme::editor_bg() })
                .cursor(CursorStyle::OpenHand)
                .on_mouse_down(MouseButton::Left, cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    cx.stop_propagation();
                    window.focus(&this.focus);
                    this.timeline_point_down(track, i, e.position, cx);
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
                    .child(div().debug_selector(move || format!("timeline-row-{}", track.label())).absolute().top(px(EDGE)).bottom(px(EDGE)).left(px(EDGE)).right(px(EDGE)).child(bounds_probe(self.timeline.row(track))).children(drawn)),
            )
            .into_any_element()
    }
}
