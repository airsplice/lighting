//! The timeline: where a custom preset is drawn. One cycle of the preset
//! lies across a ruler, with a row for each of its tracks and the track's
//! points on it, as Airsplice Graphics lays a template's animations out.
//! What a preset is, is the show's (`show::custom`); this is what the user
//! does to it: adding and removing tracks and points, dragging a point
//! along its row (its time) and up and down it (its value), and typing a
//! point's numbers.
//!
//! Every edit goes straight into the show, so a preset that is running
//! changes on stage as it is drawn. There is no undo: a drag is one change
//! to the show, made when the button comes up, and Revert puts the preset
//! back as it was when the timeline was opened on it.
//!
//! The cycle can be zoomed in (`Timeline::zoom`) and moved along
//! (`Timeline::scroll`); `Timeline::place` and `Timeline::time_at` are the
//! one mapping between moments and where they are drawn, which drawing,
//! pressing and dragging all use. A color point's color is picked in a
//! picker like the programmer's, a drag in which is one change too.
//!
//! Play runs the preset on the selected fixtures as effects by hand, the
//! same as its button in the programmer would, so the output and the
//! tiles show it; the playhead keeps step with the first fixture. A press
//! on the ruler holds the preview at that moment of the cycle (its rate
//! at nothing and its phase there), to look at a pose. Stop takes off
//! only what Play put on.

use std::cell::RefCell;
use std::collections::HashMap;

use super::*;
use crate::show::custom::{self, MAX_POINTS, Value};
use crate::show::{Curve, Custom, Track};

/// A dragged point keeps to the ruler's ticks (sixteenths of the cycle
/// with the whole cycle in view, finer as it is zoomed: `Timeline::ticks`)
/// and to twentieths of the range; with Shift, to thousandths and
/// hundredths.
pub const SNAP_VALUE: f32 = 20.0;
const FINE_AT: f32 = 1000.0;
const FINE_VALUE: f32 = 100.0;

/// How far the timeline zooms in: this many times the whole cycle's width.
pub const MAX_ZOOM: f32 = 16.0;

/// The panel's height as it comes, and as far as it can be dragged.
pub const HEIGHT: f32 = 300.0;
const HEIGHTS: (f32, f32) = (150.0, 560.0);

/// What is being dragged in the timeline.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Grab {
    /// The playhead, and whether the preview was running when it was taken.
    Playhead { was_running: bool },
    /// A point: where the pointer and the point were when it was taken,
    /// and how far its neighbours let it go.
    Point { track: Track, index: usize, from: Point<Pixels>, at: f32, value: f32, low: f32, high: f32 },
    /// The panel's top edge: where the pointer was, and the height then.
    Edge { from: f32, height: f32 },
    /// The color picker: its saturation and brightness square, or its
    /// hue strip.
    Pick { square: bool },
}

/// Where the preview is in the preset's cycle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Clock {
    Stopped,
    /// Held at a moment of the cycle, 0 to 1.
    Held(f32),
    /// Running: the time on the desk's clock its cycle began.
    Running { since: f64 },
}

/// The timeline panel's own state.
pub struct Timeline {
    /// The custom preset open in it, by id.
    pub preset: Option<u32>,
    /// The preset as it was when it was opened, for Revert.
    pub original: Option<Custom>,
    /// Folded down to its heading.
    pub folded: bool,
    pub height: f32,
    /// The point whose numbers show: its track and its place on it.
    pub selected: Option<(Track, usize)>,
    pub grab: Option<Grab>,
    /// A drag changed the preset, which is kept when the button comes up.
    pub dragged: bool,
    /// The effects Play started, to be taken off by Stop, each with when
    /// the very same effect had started before, if a cue was running it.
    pub preview: Vec<(Effect, Option<f64>)>,
    pub clock: Clock,
    /// How many times the whole cycle's width the cycle is drawn at: 1
    /// fits it in the ruler.
    pub zoom: f32,
    /// Where in the cycle the left of the ruler is, when zoomed in.
    pub scroll: f32,
    /// The color picker is open on the selected color point.
    pub picker: bool,
    /// The picker's last hue, kept for greys and black, which have none.
    pub picker_hue: f32,
    /// Where the ruler was drawn, and each track's row.
    pub ruler: BoundsCell,
    pub(super) rows: RefCell<HashMap<Track, BoundsCell>>,
    /// Where the picker's square and strip were drawn, and the swatch it
    /// opens from.
    pub square: BoundsCell,
    pub strip: BoundsCell,
    pub swatch: BoundsCell,
}

impl Default for Timeline {
    fn default() -> Self {
        Timeline { preset: None, original: None, folded: false, height: HEIGHT, selected: None, grab: None, dragged: false, preview: Vec::new(), clock: Clock::Stopped, zoom: 1.0, scroll: 0.0, picker: false, picker_hue: 0.0, ruler: BoundsCell::default(), rows: RefCell::default(), square: BoundsCell::default(), strip: BoundsCell::default(), swatch: BoundsCell::default() }
    }
}

impl Timeline {
    /// The cell a track's row records its layout in while drawing.
    pub fn row(&self, track: Track) -> BoundsCell {
        self.rows.borrow_mut().entry(track).or_default().clone()
    }

    /// How far across what is in view (0 at its left, 1 at its right) the
    /// moment `at` of the cycle is drawn. Outside that, it is out of view.
    pub fn place(&self, at: f32) -> f32 {
        (at - self.scroll) * self.zoom
    }

    /// The moment of the cycle drawn at `x`, in a ruler or a row laid out
    /// at `bounds`.
    pub fn time_at(&self, bounds: gpui::Bounds<Pixels>, x: Pixels) -> f32 {
        (self.scroll + along(bounds, x) / self.zoom).clamp(0.0, 1.0)
    }

    /// How many ticks the ruler has to the cycle, which is what a dragged
    /// point keeps to: sixteen with the whole cycle in view, and twice as
    /// many each time the zoom doubles.
    pub fn ticks(&self) -> f32 {
        16.0 * 2f32.powi(self.zoom.max(1.0).log2().floor() as i32)
    }

    /// Zoom to `zoom`, keeping the moment `about` of the cycle `across`
    /// (0 to 1) of the way along what is in view.
    pub fn zoom_to(&mut self, zoom: f32, about: f32, across: f32) {
        self.zoom = if zoom.is_finite() { zoom.clamp(1.0, MAX_ZOOM) } else { 1.0 };
        self.scroll_to(about - across / self.zoom);
    }

    /// Put the moment `left` of the cycle at the left of the ruler, as
    /// far as the cycle goes.
    pub fn scroll_to(&mut self, left: f32) {
        self.scroll = left.clamp(0.0, (1.0 - 1.0 / self.zoom).max(0.0));
    }
}

/// `v` to the nearest of `steps` to the unit. Divided last, so a value on
/// a step is the number a person would write for it (0.35, not
/// 0.35000002).
fn snap(v: f32, steps: f32) -> f32 {
    (v * steps).round() / steps
}

/// How far along `bounds` the pointer at `x` is, 0 to 1.
fn along(bounds: gpui::Bounds<Pixels>, x: Pixels) -> f32 {
    (f32::from(x - bounds.origin.x) / f32::from(bounds.size.width).max(1.0)).clamp(0.0, 1.0)
}

impl Console {
    /// The custom preset open in the timeline.
    pub(in crate::ui) fn timeline_preset<'a>(&self, cx: &'a App) -> Option<&'a Custom> {
        self.desk.read(cx).show.custom(self.timeline.preset?)
    }

    /// The selected point, if it is still there.
    pub(in crate::ui) fn timeline_point<'a>(&self, cx: &'a App) -> Option<(Track, usize, &'a custom::Point)> {
        let (track, index) = self.timeline.selected?;
        let point = self.timeline_preset(cx)?.tracks.get(&track)?.get(index)?;
        Some((track, index, point))
    }

    /// Change the preset open in the timeline, which is then checked as
    /// one from a file is. Whether there is one.
    fn edit_preset(&mut self, cx: &mut App, change: impl FnOnce(&mut Custom)) -> bool {
        let Some(id) = self.timeline.preset else { return false };
        let mut desk = self.desk.as_mut(cx);
        let Some(preset) = desk.show.custom_mut(id) else { return false };
        change(preset);
        preset.check();
        true
    }

    /// Open the timeline on the custom preset `id`.
    pub(in crate::ui) fn open_timeline(&mut self, id: u32, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.end_preview(cx);
        let original = self.desk.read(cx).show.custom(id).cloned();
        self.timeline = Timeline { preset: original.as_ref().map(|p| p.id), original, height: self.timeline.height, ..Timeline::default() };
        cx.notify();
    }

    pub(in crate::ui) fn close_timeline(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.end_preview(cx);
        self.timeline = Timeline { height: self.timeline.height, ..Timeline::default() };
        cx.notify();
    }

    /// Fold the timeline down to its heading, or open it again.
    pub(in crate::ui) fn fold_timeline(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.timeline.folded = !self.timeline.folded;
        cx.notify();
    }

    /// Make an empty custom preset, and open the timeline on it.
    pub(in crate::ui) fn new_preset(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let id = self.desk.as_mut(cx).add_preset(Custom::new(0, "Preset"));
        self.changed(cx);
        self.open_timeline(id, cx);
    }

    /// Make a custom preset that does what `effect` does, and open the
    /// timeline on it: a copy of a custom one, or a built-in one drawn as
    /// points, with the effect's rate, size and spread to start with.
    /// Flicker and Rainbow cannot be drawn, and say so.
    pub(in crate::ui) fn duplicate_preset(&mut self, effect: &Effect, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let show = &self.desk.read(cx).show;
        let name = format!("{} copy", show.preset_label(effect.preset));
        let tracks = match effect.preset {
            Preset::Custom(id, _) => show.custom(id).map(|p| p.tracks.clone()),
            built_in => Custom::from_builtin(built_in, effect.channels.len()),
        };
        let other = match effect.preset {
            Preset::Custom(id, _) => show.custom(id).map(|p| p.other.clone()).unwrap_or_default(),
            _ => Default::default(),
        };
        let Some(tracks) = tracks else {
            let why = format!("{} cannot be drawn as points, so it has no custom copy", effect.preset.label());
            self.desk.as_mut(cx).set_notice(why, true);
            return;
        };
        let id = self.desk.as_mut(cx).add_preset(Custom { rate: effect.rate, size: effect.size, spread: effect.spread, tracks, other, ..Custom::new(0, name) });
        self.changed(cx);
        self.open_timeline(id, cx);
    }

    /// Duplicate the preset open in the timeline, and open the copy.
    pub(in crate::ui) fn duplicate_open_preset(&mut self, cx: &mut Context<Self>) {
        let Some(preset) = self.timeline_preset(cx) else { return };
        // What it drives is not looked at for a copy of a custom preset.
        let effect = Effect { rate: preset.rate, size: preset.size, spread: preset.spread, ..Effect::new(Preset::Custom(preset.id, Drives::Intensity), Vec::new()) };
        self.duplicate_preset(&effect, cx);
    }

    /// Put the preset back as it was when the timeline was opened on it.
    pub(in crate::ui) fn revert_preset(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let Some(original) = self.timeline.original.clone() else { return };
        // Its name may have been given to another since.
        let name = self.desk.read(cx).show.free_preset_name(&original.name, Some(original.id));
        if self.edit_preset(cx, |preset| *preset = Custom { name, ..original }) {
            self.timeline.selected = None;
            self.refresh_preview(cx);
            self.changed(cx);
        }
    }

    /// Delete the preset open in the timeline. Cues that start it would
    /// stop doing so, so that is asked first.
    pub(in crate::ui) fn delete_preset(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let Some(preset) = self.timeline_preset(cx) else { return };
        let (id, name) = (preset.id, preset.name.clone());
        let cues = self.desk.read(cx).show.cues_starting(id);
        if cues.is_empty() {
            self.remove_preset(id, cx);
            return;
        }
        let detail = match cues.as_slice() {
            [one] => format!("Cue {one} starts it, and will no longer."),
            many => format!("Cues {} start it, and will no longer.", many.iter().map(|n| n.to_string()).collect::<Vec<_>>().join(", ")),
        };
        let answer = window.prompt(PromptLevel::Warning, &format!("Delete the preset {name}?"), Some(&detail), &["Delete", "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| this.remove_preset(id, cx));
            }
        })
        .detach();
    }

    /// Take the custom preset `id` out of the show, the cues and the stage.
    fn remove_preset(&mut self, id: u32, cx: &mut Context<Self>) {
        let name = self.desk.read(cx).show.custom(id).map(|p| p.name.clone()).unwrap_or_default();
        if self.timeline.preset == Some(id) {
            self.close_timeline(cx);
        }
        self.desk.update(cx, |desk, _| {
            desk.remove_preset(id);
            desk.set_notice(format!("Deleted the preset {name}"), false);
        });
        self.changed(cx);
    }

    /// Give the preset a track for `track`, with nothing on it yet.
    pub(in crate::ui) fn add_track(&mut self, track: Track, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if self.edit_preset(cx, |preset| {
            preset.tracks.entry(track).or_default();
        }) {
            self.refresh_preview(cx);
            self.changed(cx);
        }
    }

    /// Take `track` and its points off the preset.
    pub(in crate::ui) fn remove_track(&mut self, track: Track, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if self.edit_preset(cx, |preset| {
            preset.tracks.remove(&track);
        }) {
            if self.timeline.selected.is_some_and(|(t, _)| t == track) {
                self.timeline.selected = None;
            }
            self.refresh_preview(cx);
            self.changed(cx);
        }
    }

    /// A press on a track's row where there is no point: one is added
    /// there, at the value the curve has there, and follows the pointer
    /// until the button comes up.
    pub(in crate::ui) fn timeline_row_down(&mut self, track: Track, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let (Some(preset), Some(bounds)) = (self.timeline_preset(cx), self.timeline.row(track).get()) else { return };
        let Some(points) = preset.tracks.get(&track) else { return };
        if points.len() >= MAX_POINTS {
            self.desk.as_mut(cx).set_notice(format!("A track holds {MAX_POINTS} points at most"), true);
            return;
        }
        let at = snap(self.timeline.time_at(bounds, position.x), self.timeline.ticks());
        let value = match (custom::sample(points, at), track.is_color()) {
            (Some(rgb), true) => Value::Color(rgb),
            (None, true) => Value::Color([1.0; 3]),
            (v, false) => Value::Level(v.map_or(0.0, |v| v[0])),
        };
        // After any point at the same moment, so it is the later of the two.
        let index = points.iter().filter(|p| p.at <= at).count();
        self.edit_preset(cx, |preset| {
            if let Some(points) = preset.tracks.get_mut(&track) {
                points.insert(index, custom::Point::new(at, value, Curve::default()));
            }
        });
        self.timeline.dragged = true;
        self.grab_point(track, index, position, cx);
    }

    /// A press on a point: it is selected, and follows the pointer.
    /// Pressed `twice`, a color point opens the color picker.
    pub(in crate::ui) fn timeline_point_down(&mut self, track: Track, index: usize, position: Point<Pixels>, twice: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.grab_point(track, index, position, cx);
        if twice && track.is_color() {
            self.toggle_picker(cx);
        }
    }

    fn grab_point(&mut self, track: Track, index: usize, from: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(points) = self.timeline_preset(cx).and_then(|p| p.tracks.get(&track)) else { return };
        let Some(point) = points.get(index) else { return };
        // A point cannot pass its neighbours.
        let low = index.checked_sub(1).and_then(|i| points.get(i)).map_or(0.0, |p| p.at);
        let high = points.get(index + 1).map_or(1.0, |p| p.at);
        self.timeline.selected = Some((track, index));
        self.timeline.picker = false;
        self.timeline.grab = Some(Grab::Point { track, index, from, at: point.at, value: point.value.level(), low, high });
        self.desk.as_mut(cx).push_frame();
        cx.notify();
    }

    /// A press on the ruler: the playhead goes there and the preview is
    /// held at that moment, following the pointer until it is let go.
    pub(in crate::ui) fn timeline_ruler_down(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.timeline.grab = Some(Grab::Playhead { was_running: self.preview_running(cx) });
        self.scrub(position, cx);
    }

    /// A press on the panel's top edge, to drag it taller or shorter;
    /// twice, for the height it comes at.
    pub(in crate::ui) fn timeline_edge_down(&mut self, y: f32, twice: bool, cx: &mut Context<Self>) {
        if twice {
            self.timeline.height = HEIGHT;
        } else {
            self.timeline.grab = Some(Grab::Edge { from: y, height: self.timeline.height });
        }
        cx.notify();
    }

    fn scrub(&mut self, position: Point<Pixels>, cx: &mut Context<Self>) {
        let Some(bounds) = self.timeline.ruler.get() else { return };
        self.start_preview(self.timeline.time_at(bounds, position.x), true, cx);
        cx.notify();
    }

    /// The pointer has moved with the button down: what was taken hold of
    /// goes with it. `fine` (Shift) is for smaller steps.
    pub(in crate::ui) fn timeline_move(&mut self, position: Point<Pixels>, fine: bool, cx: &mut Context<Self>) {
        match self.timeline.grab {
            None => {}
            Some(Grab::Playhead { .. }) => self.scrub(position, cx),
            Some(Grab::Pick { square }) => self.pick(square, position, cx),
            Some(Grab::Edge { from, height }) => {
                self.timeline.height = (height - (f32::from(position.y) - from)).clamp(HEIGHTS.0, HEIGHTS.1);
                cx.notify();
            }
            Some(Grab::Point { track, index, from, at, value, low, high }) => {
                let Some(bounds) = self.timeline.row(track).get() else { return };
                let (steps_at, steps_value) = if fine { (FINE_AT, FINE_VALUE) } else { (self.timeline.ticks(), SNAP_VALUE) };
                // Zoomed in, the row's width is less of the cycle.
                let dx = f32::from(position.x - from.x) / f32::from(bounds.size.width).max(1.0) / self.timeline.zoom;
                // The row is the whole range, -1 at the bottom to 1 at the top.
                let dy = f32::from(from.y - position.y) / f32::from(bounds.size.height).max(1.0) * 2.0;
                // The pointer has to leave where it pressed before anything moves.
                if dx == 0.0 && dy == 0.0 {
                    return;
                }
                let to_at = snap(at + dx, steps_at).clamp(low, high);
                let to_value = snap(value + dy, steps_value).clamp(-1.0, 1.0);
                self.edit_preset(cx, |preset| {
                    if let Some(point) = preset.tracks.get_mut(&track).and_then(|points| points.get_mut(index)) {
                        point.at = to_at;
                        if let Value::Level(v) = &mut point.value {
                            *v = to_value;
                        }
                    }
                });
                self.timeline.dragged = true;
                self.desk.as_mut(cx).push_frame();
                cx.notify();
            }
        }
    }

    /// The button is up: a dragged point's place is kept, as one change
    /// to the show, and a playhead let go runs on if it was running.
    pub(in crate::ui) fn timeline_up(&mut self, cx: &mut Context<Self>) {
        let Some(grab) = self.timeline.grab.take() else { return };
        match grab {
            Grab::Point { .. } | Grab::Pick { .. } => {
                if std::mem::take(&mut self.timeline.dragged) {
                    self.changed(cx);
                }
            }
            Grab::Playhead { was_running } => {
                if let (true, Clock::Held(x)) = (was_running, self.timeline.clock) {
                    self.start_preview(x, false, cx);
                }
            }
            Grab::Edge { .. } => {}
        }
        cx.notify();
    }

    /// How the selected point gets to the next.
    pub(in crate::ui) fn set_curve(&mut self, curve: Curve, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let Some((track, index)) = self.timeline.selected else { return };
        if self.edit_preset(cx, |preset| {
            if let Some(point) = preset.tracks.get_mut(&track).and_then(|points| points.get_mut(index)) {
                point.curve = curve;
            }
        }) {
            self.changed(cx);
        }
    }

    /// Zoom the timeline by `factor` about the middle of what is in view.
    pub(in crate::ui) fn zoom_timeline(&mut self, factor: f32, cx: &mut Context<Self>) {
        let t = &mut self.timeline;
        t.zoom_to(t.zoom * factor, t.scroll + 0.5 / t.zoom, 0.5);
        cx.notify();
    }

    /// The whole cycle in view again.
    pub(in crate::ui) fn fit_timeline(&mut self, cx: &mut Context<Self>) {
        self.timeline.zoom_to(1.0, 0.0, 0.0);
        cx.notify();
    }

    /// The wheel over the ruler or a row. With Control or the platform's
    /// key it zooms about the moment under the pointer; sideways, or with
    /// Shift, it moves along the cycle when zoomed in. Whether it did
    /// either: a plain wheel is left to scroll the rows up and down.
    pub(in crate::ui) fn timeline_wheel(&mut self, e: &gpui::ScrollWheelEvent, cx: &mut Context<Self>) -> bool {
        let Some(bounds) = self.timeline.ruler.get() else { return false };
        let delta = e.delta.pixel_delta(gpui::px(20.));
        let (dx, dy) = (f32::from(delta.x), f32::from(delta.y));
        let t = &mut self.timeline;
        if e.modifiers.control || e.modifiers.platform {
            let across = along(bounds, e.position.x);
            // A notch of a wheel is about a quarter more or less.
            t.zoom_to(t.zoom * (dy / 80.0).exp(), t.scroll + across / t.zoom, across);
        } else {
            let by = if e.modifiers.shift && dx == 0.0 { dy } else { dx };
            if by == 0.0 || t.zoom <= 1.0 {
                return false;
            }
            t.scroll_to(t.scroll - by / (f32::from(bounds.size.width).max(1.0) * t.zoom));
        }
        cx.notify();
        true
    }

    /// The selected color point's color as hue, saturation and
    /// brightness, for the picker. Greys and black keep its last hue.
    pub(in crate::ui) fn picker_hsv(&self, cx: &App) -> Option<[f32; 3]> {
        let (_, _, point) = self.timeline_point(cx)?;
        let Value::Color(rgb) = point.value else { return None };
        let [h, s, v] = color::rgb_to_hsv(rgb);
        Some([if s <= 0.001 || v <= 0.001 { self.timeline.picker_hue } else { h }, s, v])
    }

    /// Open the color picker on the selected color point, or close it.
    pub(in crate::ui) fn toggle_picker(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.timeline.picker = !self.timeline.picker && self.picker_hsv(cx).is_some();
        if let Some([h, _, _]) = self.picker_hsv(cx).filter(|[_, s, v]| *s > 0.001 && *v > 0.001) {
            self.timeline.picker_hue = h;
        }
        cx.notify();
    }

    /// Close the color picker; what it set stays. Whether it was open.
    pub(in crate::ui) fn close_picker(&mut self, cx: &mut Context<Self>) -> bool {
        self.commit_editing(cx);
        cx.notify();
        std::mem::take(&mut self.timeline.picker)
    }

    /// A press in the picker's square or on its hue strip: the color goes
    /// there, and follows the pointer until the button comes up.
    pub(in crate::ui) fn pick_down(&mut self, square: bool, position: Point<Pixels>, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.timeline.grab = Some(Grab::Pick { square });
        self.pick(square, position, cx);
    }

    fn pick(&mut self, square: bool, position: Point<Pixels>, cx: &mut Context<Self>) {
        let cell = if square { &self.timeline.square } else { &self.timeline.strip };
        let (Some(bounds), Some([h, s, v])) = (cell.get(), self.picker_hsv(cx)) else { return };
        let (x, y) = pointer::pad_values(bounds, position);
        let hsv = if square {
            [h, x, y]
        } else if s < 0.05 || v < 0.05 {
            // A grey or black has no hue to change: show it at full.
            [x * 360.0, 1.0, 1.0]
        } else {
            [x * 360.0, s, v]
        };
        self.timeline.picker_hue = hsv[0].rem_euclid(360.0);
        self.set_point_color(color::hsv_to_rgb(self.timeline.picker_hue, hsv[1], hsv[2]), cx);
        self.timeline.dragged = true;
        self.desk.as_mut(cx).push_frame();
        cx.notify();
    }

    /// One of the picker's swatches: the selected point is that color.
    pub(in crate::ui) fn pick_swatch(&mut self, rgb: [f32; 3], cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let [h, s, v] = color::rgb_to_hsv(rgb);
        if s > 0.001 && v > 0.001 {
            self.timeline.picker_hue = h;
        }
        self.set_point_color(rgb, cx);
        self.changed(cx);
    }

    fn set_point_color(&mut self, rgb: [f32; 3], cx: &mut App) {
        let Some((track, index)) = self.timeline.selected else { return };
        self.edit_preset(cx, |preset| {
            if let Some(point) = preset.tracks.get_mut(&track).and_then(|points| points.get_mut(index)).filter(|p| matches!(p.value, Value::Color(_))) {
                point.value = Value::Color(rgb);
            }
        });
    }

    /// Take the selected point off its track. Whether there was one.
    pub(in crate::ui) fn delete_point(&mut self, cx: &mut Context<Self>) -> bool {
        let Some((track, index, _)) = self.timeline_point(cx) else { return false };
        self.edit_preset(cx, |preset| {
            if let Some(points) = preset.tracks.get_mut(&track) {
                points.remove(index);
            }
        });
        self.timeline.selected = None;
        self.changed(cx);
        true
    }

    /// What a field of the timeline shows.
    pub(super) fn timeline_text(&self, field: Field, cx: &App) -> String {
        // To three decimals, without the zeros at the end.
        let number = |v: f32| {
            let t = format!("{v:.3}");
            if t.contains('.') { t.trim_end_matches('0').trim_end_matches('.').to_string() } else { t }
        };
        let Some(preset) = self.timeline_preset(cx) else { return String::new() };
        let point = self.timeline_point(cx).map(|(_, _, p)| p);
        match field {
            Field::PresetName => preset.name.clone(),
            Field::PresetRate => number(preset.rate),
            Field::PresetSize => number(preset.size * 100.0),
            Field::PresetSpread => number(preset.spread),
            Field::PointAt => point.map(|p| number(p.at)).unwrap_or_default(),
            Field::PointValue => point.map(|p| number(p.value.level())).unwrap_or_default(),
            Field::PointColor => point.map(|p| color::to_hex(p.value.parts())).unwrap_or_default(),
            _ => String::new(),
        }
    }

    /// Apply what was typed into a field of the timeline.
    pub(super) fn apply_timeline_field(&mut self, field: Field, text: &str, cx: &mut App) -> Result<(), String> {
        let typed = |what: &str, min: f32, max: f32| match text.trim_end_matches('%').trim().parse::<f32>() {
            Ok(v) if v >= min && v <= max => Ok(v),
            _ => Err(format!("{what}: {min} to {max}")),
        };
        let Some(id) = self.timeline.preset else { return Ok(()) };
        match field {
            Field::PresetName => {
                if text.is_empty() {
                    return Err("A preset has a name".into());
                }
                if self.desk.read(cx).show.free_preset_name(text, Some(id)) != text {
                    return Err(format!("Another preset is called {text}"));
                }
                let name = text.to_string();
                self.edit_preset(cx, |preset| preset.name = name);
            }
            Field::PresetRate => {
                // Cycles a second, or with an `s` the seconds one cycle takes.
                let max = crate::show::effect::MAX_RATE;
                let t = text.to_ascii_lowercase();
                let rate = match t.strip_suffix('s').filter(|s| !s.ends_with('/')) {
                    Some(seconds) => seconds.trim().parse::<f32>().ok().filter(|s| *s > 0.0).map(|s| 1.0 / s),
                    None => t.trim_end_matches("/s").trim().parse::<f32>().ok(),
                };
                let rate = rate.filter(|r| (0.0..=max).contains(r)).ok_or_else(|| format!("Rate: cycles a second, 0 to {max}, or the seconds a cycle takes, as 4s"))?;
                self.edit_preset(cx, |preset| preset.rate = rate);
            }
            Field::PresetSize => {
                let size = typed("Size: a percentage", 0.0, 100.0)? / 100.0;
                self.edit_preset(cx, |preset| preset.size = size);
            }
            Field::PresetSpread => {
                let max = crate::show::effect::MAX_SPREAD;
                let spread = typed("Spread: waves across the fixtures", -max, max)?;
                self.edit_preset(cx, |preset| preset.spread = spread);
            }
            Field::PointAt | Field::PointValue | Field::PointColor => {
                let Some((track, index, _)) = self.timeline_point(cx) else { return Ok(()) };
                let points = &self.timeline_preset(cx).ok_or("No preset")?.tracks[&track];
                let low = index.checked_sub(1).and_then(|i| points.get(i)).map_or(0.0, |p| p.at);
                let high = points.get(index + 1).map_or(1.0, |p| p.at);
                let (at, value) = match field {
                    Field::PointAt => (Some(typed("At: where in the cycle, between the points either side", low, high)?), None),
                    Field::PointValue => (None, Some(Value::Level(typed("Value", -1.0, 1.0)?))),
                    _ => (None, Some(Value::Color(color::parse_hex(text).ok_or("a hex color, such as #FF8000")?))),
                };
                // The picker is where the typed color is.
                if let Some(Value::Color(rgb)) = value {
                    let [h, s, v] = color::rgb_to_hsv(rgb);
                    if s > 0.001 && v > 0.001 {
                        self.timeline.picker_hue = h;
                    }
                }
                self.edit_preset(cx, |preset| {
                    if let Some(point) = preset.tracks.get_mut(&track).and_then(|points| points.get_mut(index)) {
                        point.at = at.unwrap_or(point.at);
                        point.value = value.unwrap_or(point.value);
                    }
                });
            }
            _ => {}
        }
        self.refresh_preview(cx);
        Ok(())
    }

    /// Whether what Play started is still on stage and running.
    pub(in crate::ui) fn preview_running(&self, cx: &App) -> bool {
        matches!(self.timeline.clock, Clock::Running { .. }) && self.timeline.preview.iter().any(|(e, _)| self.desk.read(cx).engine.runs_by_hand(e))
    }

    /// Where in the cycle the first fixture of the preview is, 0 to 1:
    /// where the playhead is drawn. None when nothing is shown.
    pub(in crate::ui) fn playhead(&self, cx: &App) -> Option<f32> {
        match self.timeline.clock {
            Clock::Stopped => None,
            Clock::Held(x) => Some(x),
            Clock::Running { since } => {
                let rate = self.timeline.preview.first().map_or(0.0, |(e, _)| e.rate) as f64;
                self.preview_running(cx).then(|| (rate * (self.now(cx) - since)).rem_euclid(1.0) as f32)
            }
        }
    }

    /// Take what Play started off the stage, and nothing else.
    pub(super) fn end_preview(&mut self, cx: &mut App) {
        let preview = std::mem::take(&mut self.timeline.preview);
        self.timeline.clock = Clock::Stopped;
        if preview.is_empty() {
            return;
        }
        self.desk.update(cx, |desk, _| {
            for (effect, was) in &preview {
                desk.engine.end_effect(effect, *was);
            }
            desk.push_frame();
        });
    }

    /// Run the preset on the selected fixtures from `x` through its cycle,
    /// or hold it there. Whether any selected fixture can run it; with
    /// none, a held playhead is still shown where it was put.
    fn start_preview(&mut self, x: f32, held: bool, cx: &mut App) -> bool {
        self.end_preview(cx);
        let Some(id) = self.timeline.preset else { return false };
        let mut effects = self.desk.read(cx).custom_effects(id);
        let now = self.now(cx);
        let rate = effects.first().map_or(0.0, |e| e.rate) as f64;
        let since = if held || rate <= 0.0 { now } else { now - x as f64 / rate };
        if held {
            // No rate and a phase: every fixture stays where the spread
            // puts it at that moment.
            effects.iter_mut().for_each(|e| (e.rate, e.phase) = (0.0, x));
        }
        self.timeline.clock = if held { Clock::Held(x) } else { Clock::Running { since } };
        self.timeline.preview = self.desk.update(cx, |desk, _| {
            let started = effects.into_iter().map(|effect| {
                let was = desk.engine.start_of(&effect);
                desk.engine.start_effect(effect.clone(), since);
                (effect, was)
            });
            let started = started.collect();
            desk.push_frame();
            started
        });
        !self.timeline.preview.is_empty()
    }

    /// After the preset changed: the preview has its tracks and its rate,
    /// size and spread as they are now, from where it was in its cycle.
    fn refresh_preview(&mut self, cx: &mut App) {
        match self.timeline.clock {
            Clock::Running { .. } => match self.playhead(cx) {
                Some(x) => drop(self.start_preview(x, false, cx)),
                None => self.end_preview(cx),
            },
            Clock::Held(x) if !self.timeline.preview.is_empty() => drop(self.start_preview(x, true, cx)),
            _ => {}
        }
    }

    /// Play: run the preset on the selected fixtures, from where the
    /// playhead was put or the start of the cycle. While it runs, Stop:
    /// what Play started comes off, and what cues run is left alone.
    pub(in crate::ui) fn play_timeline(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if self.preview_running(cx) {
            self.end_preview(cx);
        } else {
            let from = match self.timeline.clock {
                Clock::Held(x) => x,
                _ => 0.0,
            };
            if !self.start_preview(from, false, cx) {
                self.timeline.clock = Clock::Stopped;
                self.desk.as_mut(cx).set_notice("Select fixtures that have what this preset drives to see it play", false);
            }
        }
        cx.notify();
    }

    /// Start the custom preset `id` on the selected channels, or stop it
    /// there if it is running: its button in the programmer.
    pub(in crate::ui) fn toggle_custom(&mut self, id: u32, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let stored = if self.desk.read(cx).custom_running(id) {
            self.desk.as_mut(cx).stop_custom(id)
        } else {
            let started = self.desk.as_mut(cx).start_custom(id);
            match started {
                Some(stored) => stored,
                None => {
                    self.desk.as_mut(cx).set_notice("None of the selected fixtures has what this preset drives", false);
                    false
                }
            }
        };
        self.effects_set(stored, cx);
    }
}
