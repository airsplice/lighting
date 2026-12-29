//! Custom presets: effects the designer draws. One is a cycle of motion
//! kept in the show by name: a track for each thing it drives (intensity,
//! color, pan, tilt), and on each track points along the cycle, each with
//! a value and the way it gets to the next (`Curve`). The cycle loops, so
//! the last point goes on to the first.
//!
//! An effect runs one by its id (`Preset::Custom`), which stays the same
//! when the preset is renamed, with its own rate, size, spread and phase as
//! for any preset. What it does at a moment is still worked out from the
//! time alone (`Custom::motion`), from the definition as it is then: a
//! preset edited while it runs changes on stage at once.
//!
//! Intensity, pan and tilt points are offsets from the fixture's own value,
//! -1 to 1, scaled by the effect's size. A color point is a color, and the
//! size is how much of the fixture's color becomes it, as with Rainbow.

use std::collections::{BTreeMap, BTreeSet};

use serde::{Deserialize, Serialize};
use serde_norway::Mapping;

use super::effect::{Drives, MAX_RATE, MAX_SPREAD, Motion, Preset, is_one, is_zero, one};
use super::{Show, file};

/// The most points a track holds: a file can say anything, and every one
/// is looked at on the DMX thread.
pub const MAX_POINTS: usize = 256;

/// What a track of a custom preset drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Track {
    Intensity,
    Color,
    Pan,
    Tilt,
}

impl Track {
    pub const ALL: [Track; 4] = [Track::Intensity, Track::Color, Track::Pan, Track::Tilt];

    pub fn label(self) -> &'static str {
        match self {
            Track::Intensity => "Intensity",
            Track::Color => "Color",
            Track::Pan => "Pan",
            Track::Tilt => "Tilt",
        }
    }

    /// The slot it takes on a fixture: pan and tilt share position's.
    pub fn drives(self) -> Drives {
        match self {
            Track::Intensity => Drives::Intensity,
            Track::Color => Drives::Color,
            Track::Pan | Track::Tilt => Drives::Position,
        }
    }

    pub fn is_color(self) -> bool {
        self == Track::Color
    }
}

/// How a point gets to the next one.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Curve {
    /// Eased: slow away, slow to arrive, as half a sine wave is.
    #[default]
    Smooth,
    /// At an even pace.
    Linear,
    /// Held, then a jump at the next point.
    Step,
}

impl Curve {
    pub const ALL: [Curve; 3] = [Curve::Smooth, Curve::Linear, Curve::Step];

    pub fn label(self) -> &'static str {
        match self {
            Curve::Smooth => "Smooth",
            Curve::Linear => "Linear",
            Curve::Step => "Step",
        }
    }

    fn is_smooth(&self) -> bool {
        *self == Curve::Smooth
    }

    /// How far from one point to the next, `f` (0 to 1) of the way along.
    fn ease(self, f: f32) -> f32 {
        match self {
            // Half a cosine, so two smooth points are exactly a sine wave.
            Curve::Smooth => (1.0 - (f * std::f32::consts::PI).cos()) * 0.5,
            Curve::Linear => f,
            Curve::Step => 0.0,
        }
    }
}

/// A point's value: an offset on an intensity, pan or tilt track, a color
/// on a color track.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Value {
    /// -1 to 1.
    Level(f32),
    /// Red, green and blue, each 0 to 1.
    Color([f32; 3]),
}

impl Value {
    /// As three numbers, so both kinds are worked out the same way: a
    /// level is the first.
    pub fn parts(self) -> [f32; 3] {
        match self {
            Value::Level(v) => [v, 0.0, 0.0],
            Value::Color(rgb) => rgb,
        }
    }

    pub fn level(self) -> f32 {
        self.parts()[0]
    }
}

/// A point on a track.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "WrittenPoint", into = "WrittenPoint")]
pub struct Point {
    /// Where in the cycle, 0 to 1.
    pub at: f32,
    pub value: Value,
    /// How it gets to the next point.
    pub curve: Curve,
    /// Keys this version does not know, kept as they were.
    pub other: Mapping,
}

impl Point {
    pub fn new(at: f32, value: Value, curve: Curve) -> Point {
        Point { at, value, curve, other: Mapping::new() }
    }

    pub fn level(at: f32, value: f32, curve: Curve) -> Point {
        Point::new(at, Value::Level(value), curve)
    }
}

/// A point as a file has it: `value` for a level, `color` for a color.
#[derive(Serialize, Deserialize)]
struct WrittenPoint {
    #[serde(default, serialize_with = "file::numbers::number")]
    at: f32,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "file::numbers::some_number")]
    value: Option<f32>,
    #[serde(default, skip_serializing_if = "Option::is_none", serialize_with = "file::numbers::some_numbers")]
    color: Option<[f32; 3]>,
    #[serde(default, skip_serializing_if = "Curve::is_smooth")]
    curve: Curve,
    #[serde(flatten)]
    other: Mapping,
}

impl From<WrittenPoint> for Point {
    fn from(w: WrittenPoint) -> Point {
        let value = w.color.map(Value::Color).or(w.value.map(Value::Level)).unwrap_or(Value::Level(0.0));
        Point { at: w.at, value, curve: w.curve, other: w.other }
    }
}

impl From<Point> for WrittenPoint {
    fn from(p: Point) -> WrittenPoint {
        let (value, color) = match p.value {
            Value::Level(v) => (Some(v), None),
            Value::Color(rgb) => (None, Some(rgb)),
        };
        WrittenPoint { at: p.at, value, color, curve: p.curve, other: p.other }
    }
}

/// A custom preset.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(from = "WrittenCustom", into = "WrittenCustom")]
pub struct Custom {
    /// What effects refer to it by: it stays when the name changes.
    pub id: u32,
    pub name: String,
    /// The rate, size and spread an effect running it starts with, to be
    /// adjusted from, as each built-in preset has its own.
    pub rate: f32,
    pub size: f32,
    pub spread: f32,
    /// Its tracks, each with its points in the order they come in the
    /// cycle. A track with no points does nothing.
    pub tracks: BTreeMap<Track, Vec<Point>>,
    /// Keys this version does not know, kept as they were.
    pub other: Mapping,
}

/// A custom preset as a file has it: a key for each track it has.
#[derive(Serialize, Deserialize)]
struct WrittenCustom {
    #[serde(default)]
    id: u32,
    #[serde(default)]
    name: String,
    #[serde(default = "one", skip_serializing_if = "is_one", serialize_with = "file::numbers::number")]
    rate: f32,
    #[serde(default = "one", skip_serializing_if = "is_one", serialize_with = "file::numbers::number")]
    size: f32,
    #[serde(default, skip_serializing_if = "is_zero", serialize_with = "file::numbers::number")]
    spread: f32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    intensity: Option<Vec<Point>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<Vec<Point>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pan: Option<Vec<Point>>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tilt: Option<Vec<Point>>,
    #[serde(flatten)]
    other: Mapping,
}

impl From<WrittenCustom> for Custom {
    fn from(w: WrittenCustom) -> Custom {
        let tracks = [(Track::Intensity, w.intensity), (Track::Color, w.color), (Track::Pan, w.pan), (Track::Tilt, w.tilt)];
        let tracks = tracks.into_iter().filter_map(|(track, points)| Some((track, points?))).collect();
        Custom { id: w.id, name: w.name, rate: w.rate, size: w.size, spread: w.spread, tracks, other: w.other }
    }
}

impl From<Custom> for WrittenCustom {
    fn from(mut p: Custom) -> WrittenCustom {
        let mut take = |track: Track| p.tracks.remove(&track);
        let (intensity, color, pan, tilt) = (take(Track::Intensity), take(Track::Color), take(Track::Pan), take(Track::Tilt));
        WrittenCustom { id: p.id, name: p.name, rate: p.rate, size: p.size, spread: p.spread, intensity, color, pan, tilt, other: p.other }
    }
}

/// What a track with these `points` is at `x` (0 to 1) through the cycle:
/// none with no points, the one point's value with one, and between two
/// the first's on its way to the second's by the first's curve. After the
/// last point it is on its way round to the first.
pub fn sample(points: &[Point], x: f32) -> Option<[f32; 3]> {
    let (first, last) = (points.first()?, points.last()?);
    if points.len() == 1 {
        return Some(first.value.parts());
    }
    // The last point at or before `x`; before the first, the last one of
    // the cycle before.
    let (from, to, span, into) = match points.iter().rposition(|p| p.at <= x) {
        Some(i) if i + 1 < points.len() => (&points[i], &points[i + 1], points[i + 1].at - points[i].at, x - points[i].at),
        Some(_) => (last, first, 1.0 - last.at + first.at, x - last.at),
        None => (last, first, 1.0 - last.at + first.at, x + 1.0 - last.at),
    };
    let f = if span > 0.0 { (into / span).clamp(0.0, 1.0) } else { 1.0 };
    let f = from.curve.ease(f);
    let (a, b) = (from.value.parts(), to.value.parts());
    Some([0, 1, 2].map(|i| a[i] + (b[i] - a[i]) * f))
}

/// An effect that does nothing to what it drives: a preset that is not in
/// the show, or a track with no points.
pub fn nothing(drives: Drives) -> Motion {
    match drives {
        Drives::Intensity => Motion::Level(0.0),
        Drives::Color => Motion::Color { rgb: [0.0; 3], mix: 0.0 },
        Drives::Position => Motion::Position { pan: 0.0, tilt: 0.0 },
    }
}

impl Custom {
    /// An empty preset, at two seconds a cycle.
    pub fn new(id: u32, name: impl Into<String>) -> Custom {
        Custom { id, name: name.into(), rate: 0.5, size: 1.0, spread: 0.0, tracks: BTreeMap::new(), other: Mapping::new() }
    }

    /// The slots it takes on a fixture: one for each thing it has a track
    /// for, pan and tilt together.
    pub fn drives(&self) -> Vec<Drives> {
        Drives::ALL.into_iter().filter(|d| self.tracks.keys().any(|t| t.drives() == *d)).collect()
    }

    /// What `track` is at `x` through the cycle (`sample`).
    pub fn value(&self, track: Track, x: f32) -> Option<[f32; 3]> {
        sample(self.tracks.get(&track)?, x)
    }

    /// What it does to what `drives` says of a fixture, `x` (0 to 1)
    /// through its cycle, at `size`.
    pub fn motion(&self, drives: Drives, x: f32, size: f32) -> Motion {
        let level = |track: Track| self.value(track, x).map_or(0.0, |v| v[0] * size);
        match drives {
            Drives::Intensity => Motion::Level(level(Track::Intensity)),
            Drives::Position => Motion::Position { pan: level(Track::Pan), tilt: level(Track::Tilt) },
            Drives::Color => match self.value(Track::Color, x) {
                Some(rgb) => Motion::Color { rgb, mix: size.clamp(0.0, 1.0) },
                None => nothing(drives),
            },
        }
    }

    /// Its numbers as a show may hold them: a file can say anything, and
    /// these reach arithmetic on the DMX thread. Points that are not
    /// numbers, or are the wrong kind for their track, are dropped; the
    /// rest are held to their ranges and put in order. Whether anything
    /// was put right.
    pub fn check(&mut self) -> bool {
        let before = self.clone();
        let finite = |v: f32, or: f32| if v.is_finite() { v } else { or };
        self.rate = finite(self.rate, 1.0).clamp(0.0, MAX_RATE);
        self.size = finite(self.size, 1.0).clamp(0.0, 1.0);
        self.spread = finite(self.spread, 0.0).clamp(-MAX_SPREAD, MAX_SPREAD);
        for (track, points) in &mut self.tracks {
            points.retain(|p| p.at.is_finite() && p.value.parts().iter().all(|v| v.is_finite()) && matches!(p.value, Value::Color(_)) == track.is_color());
            points.truncate(MAX_POINTS);
            for p in points.iter_mut() {
                p.at = p.at.clamp(0.0, 1.0);
                p.value = match p.value {
                    Value::Level(v) => Value::Level(v.clamp(-1.0, 1.0)),
                    Value::Color(rgb) => Value::Color(rgb.map(|v| v.clamp(0.0, 1.0))),
                };
            }
            // Points at the same moment stay in the order they were in.
            points.sort_by(|a, b| a.at.total_cmp(&b.at));
        }
        // NaN is not equal to itself, so one that was put right shows here.
        *self != before
    }

    /// The built-in `preset` as a custom one would draw it, when it can be
    /// drawn: the sines as two smooth points, and Chase as a step up for
    /// one fixture's share of the cycle among `fixtures`. Flicker is
    /// random and Rainbow goes round the hues, which points between
    /// colors do not, so neither can be.
    pub fn from_builtin(preset: Preset, fixtures: usize) -> Option<BTreeMap<Track, Vec<Point>>> {
        let sine = || vec![Point::level(0.25, 1.0, Curve::Smooth), Point::level(0.75, -1.0, Curve::Smooth)];
        let cosine = || vec![Point::level(0.0, 1.0, Curve::Smooth), Point::level(0.5, -1.0, Curve::Smooth)];
        let tracks = match preset {
            Preset::Pulse | Preset::Wave => vec![(Track::Intensity, sine())],
            Preset::Chase => {
                let share = 1.0 / fixtures.max(2) as f32;
                vec![(Track::Intensity, vec![Point::level(0.0, 1.0, Curve::Step), Point::level(share, -1.0, Curve::Step)])]
            }
            Preset::Circle => vec![(Track::Pan, sine()), (Track::Tilt, cosine())],
            Preset::PanSweep => vec![(Track::Pan, sine())],
            Preset::TiltSweep => vec![(Track::Tilt, sine())],
            Preset::Flicker | Preset::Rainbow | Preset::Custom(..) => return None,
        };
        Some(tracks.into_iter().collect())
    }
}

impl Show {
    /// The custom preset with `id`.
    pub fn custom(&self, id: u32) -> Option<&Custom> {
        self.presets.iter().find(|p| p.id == id)
    }

    pub fn custom_mut(&mut self, id: u32) -> Option<&mut Custom> {
        self.stamp();
        self.presets.iter_mut().find(|p| p.id == id)
    }

    /// What `preset` is called: a custom one by its name in this show.
    pub fn preset_label(&self, preset: Preset) -> String {
        match preset {
            Preset::Custom(id, _) => self.custom(id).map_or_else(|| "A preset no longer in the show".to_string(), |p| p.name.clone()),
            built_in => built_in.label().to_string(),
        }
    }

    /// `name`, or `name` with the first number after it that makes it no
    /// other preset's (but `except`'s own) name: built-in or custom.
    pub fn free_preset_name(&self, name: &str, except: Option<u32>) -> String {
        let name = if name.trim().is_empty() { "Preset" } else { name.trim() };
        let taken = |n: &str| Preset::ALL.iter().any(|p| p.label().eq_ignore_ascii_case(n)) || self.presets.iter().any(|p| Some(p.id) != except && p.name.eq_ignore_ascii_case(n));
        if !taken(name) {
            return name.to_string();
        }
        (2..).map(|i| format!("{name} {i}")).find(|n| !taken(n)).unwrap_or_default()
    }

    /// Add `preset` under an id and a name no other has. Its id.
    pub fn add_preset(&mut self, mut preset: Custom) -> u32 {
        self.stamp();
        preset.id = self.presets.iter().map(|p| p.id).max().unwrap_or(0) + 1;
        preset.name = self.free_preset_name(&preset.name, None);
        preset.check();
        let id = preset.id;
        self.presets.push(preset);
        id
    }

    /// The cues that start the custom preset `id`.
    pub fn cues_starting(&self, id: u32) -> Vec<super::CueNumber> {
        let starts = |cue: &&super::Cue| cue.effects.iter().any(|s| matches!(s.effect.preset, Preset::Custom(i, _) if i == id));
        self.cues.iter().filter(starts).map(|c| c.number).collect()
    }

    /// Take the custom preset `id` out of the show, and out of the cues
    /// that start it, as a fixture taken out of the patch is forgotten.
    pub fn remove_preset(&mut self, id: u32) {
        self.stamp();
        self.presets.retain(|p| p.id != id);
        for cue in &mut self.cues {
            cue.effects.retain(|s| !matches!(s.effect.preset, Preset::Custom(i, _) if i == id));
        }
    }

    /// Make the custom presets safe to use and to refer to (`Custom::check`,
    /// and each with an id and a name of its own), and say what was put
    /// right and which cues start a preset the show does not have.
    pub(super) fn check_presets(&mut self, fixed: &mut Vec<String>) {
        let mut ids = BTreeSet::new();
        let mut next = self.presets.iter().map(|p| p.id).max().unwrap_or(0);
        for i in 0..self.presets.len() {
            let mut preset = std::mem::replace(&mut self.presets[i], Custom::new(0, ""));
            if preset.id == 0 || !ids.insert(preset.id) {
                next += 1;
                fixed.push(format!("custom preset {}: its id {} is not one of its own: now {next}", preset.name, preset.id));
                preset.id = next;
                ids.insert(next);
            }
            // Against the ones before it, so the first of a name keeps it.
            let base = if preset.name.trim().is_empty() { "Preset" } else { preset.name.trim() };
            let taken = |n: &str| Preset::ALL.iter().any(|p| p.label().eq_ignore_ascii_case(n)) || self.presets[..i].iter().any(|p| p.name.eq_ignore_ascii_case(n));
            let name = std::iter::once(base.to_string()).chain((2..).map(|n| format!("{base} {n}"))).find(|n| !taken(n)).unwrap_or_default();
            if name != preset.name {
                fixed.push(format!("custom preset {}: its name \"{}\" was another's or none: now {name}", preset.id, preset.name));
                preset.name = name;
            }
            if preset.check() {
                fixed.push(format!("custom preset {}: it had numbers or points no preset can have: put right", preset.name));
            }
            self.presets[i] = preset;
        }
        fixed.extend(self.missing_presets());
    }

    /// The cues that start a custom preset the show does not have, each in
    /// a sentence: such an effect does nothing.
    pub fn missing_presets(&self) -> Vec<String> {
        let mut said = Vec::new();
        for cue in &self.cues {
            let missing: BTreeSet<u32> = cue.effects.iter().filter_map(|s| match s.effect.preset {
                Preset::Custom(id, _) if self.custom(id).is_none() => Some(id),
                _ => None,
            }).collect();
            for id in missing {
                said.push(format!("cue {}: it starts custom preset {id}, which is not in the show: that effect does nothing", cue.number));
            }
        }
        said
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::effect::{Effect, swing};
    use crate::show::tests::add;
    use crate::show::{Cue, CueNumber, Started};

    fn preset(tracks: Vec<(Track, Vec<Point>)>) -> Custom {
        Custom { tracks: tracks.into_iter().collect(), ..Custom::new(1, "Sway") }
    }

    fn round(v: f32) -> f32 {
        (v * 1000.0).round() / 1000.0
    }

    /// The level a track of `points` is at, at each of `xs`.
    fn levels<const N: usize>(points: &[Point], xs: [f32; N]) -> [f32; N] {
        xs.map(|x| round(sample(points, x).unwrap()[0]))
    }

    /// A sine, as two smooth points.
    fn sine() -> Vec<Point> {
        vec![Point::level(0.25, 1.0, Curve::Smooth), Point::level(0.75, -1.0, Curve::Smooth)]
    }

    #[test]
    fn a_track_goes_from_point_to_point_by_each_points_curve() {
        let points = [Point::level(0.0, 0.0, Curve::Linear), Point::level(0.25, 1.0, Curve::Step), Point::level(0.5, -1.0, Curve::Smooth)];
        // At the points, their values.
        assert_eq!(levels(&points, [0.0, 0.25, 0.5]), [0.0, 1.0, -1.0]);
        // Linear: at an even pace. Step: held, then the jump.
        assert_eq!(levels(&points, [0.0625, 0.125, 0.1875]), [0.25, 0.5, 0.75]);
        assert_eq!(levels(&points, [0.3, 0.4, 0.499]), [1.0, 1.0, 1.0]);
        // Smooth: slow away and slow to arrive, on its way round to the first.
        assert_eq!(levels(&points, [0.625, 0.75, 0.875]), [-0.854, -0.5, -0.146]);
        assert!(levels(&points, [0.999])[0].abs() < 0.001, "no jump where the cycle starts over");
    }

    #[test]
    fn the_last_point_goes_on_round_to_the_first() {
        let points = [Point::level(0.25, 1.0, Curve::Linear), Point::level(0.75, -1.0, Curve::Linear)];
        assert_eq!(levels(&points, [0.0, 0.125, 0.25, 0.5, 0.75, 0.875]), [0.0, 0.5, 1.0, 0.0, -1.0, -0.5]);
        // A step at the end holds until the cycle's first point.
        let held = [Point::level(0.25, 1.0, Curve::Linear), Point::level(0.75, -1.0, Curve::Step)];
        assert_eq!(levels(&held, [0.9, 0.0, 0.2, 0.25]), [-1.0, -1.0, -1.0, 1.0]);
        // Two points at the same moment are a jump, with no division by nothing.
        let jump = [Point::level(0.5, 1.0, Curve::Linear), Point::level(0.5, -1.0, Curve::Linear)];
        assert_eq!(levels(&jump, [0.49, 0.5, 0.75, 0.0]), [0.98, -1.0, -0.5, 0.0]);
    }

    #[test]
    fn one_point_is_a_constant_and_no_points_do_nothing() {
        let one = preset(vec![(Track::Intensity, vec![Point::level(0.4, 0.3, Curve::Smooth)]), (Track::Pan, Vec::new())]);
        assert_eq!([0.0, 0.4, 0.9].map(|x| one.value(Track::Intensity, x).map(|v| v[0])), [Some(0.3); 3]);
        assert_eq!(one.motion(Drives::Intensity, 0.7, 0.5), Motion::Level(0.15));
        assert_eq!((one.value(Track::Pan, 0.5), one.value(Track::Tilt, 0.5)), (None, None));
        assert_eq!(one.motion(Drives::Position, 0.5, 1.0), Motion::Position { pan: 0.0, tilt: 0.0 });
        assert_eq!(one.motion(Drives::Color, 0.5, 1.0), Motion::Color { rgb: [0.0; 3], mix: 0.0 }, "no color track: none of the fixture's color is changed");
        assert_eq!(one.drives(), [Drives::Intensity, Drives::Position], "a track takes its slot even while it is empty");
    }

    #[test]
    fn rate_size_spread_and_phase_apply_as_to_any_preset() {
        let presets = [preset(vec![(Track::Intensity, sine())])];
        let effect = Effect { rate: 0.5, size: 0.2, spread: 1.0, ..Effect::new(Preset::Custom(1, Drives::Intensity), vec![1, 2]) };
        let level = |e: &Effect, place: usize, t: f64| match e.at_with(place, t, &presets) {
            Motion::Level(v) => round(v),
            other => panic!("{other:?} is not a level"),
        };
        // Two seconds a cycle, 20% either way.
        assert_eq!([0.0, 0.5, 1.0, 1.5, 2.0].map(|t| level(&effect, 0, t)), [0.0, 0.2, 0.0, -0.2, 0.0]);
        // One wave across two: the second half a cycle behind.
        assert_eq!((level(&effect, 1, 0.5), level(&effect, 1, 1.5)), (-0.2, 0.2));
        assert_eq!(level(&Effect { phase: 0.25, ..effect.clone() }, 0, 0.0), 0.2);
        // Around a value near an end it is held to the range.
        assert_eq!((swing(0.9, 0.2), swing(0.1, -0.2)), (1.0, 0.0));
        // A preset that is not there does nothing, whatever it drove.
        assert_eq!(effect.at(0, 0.5), Motion::Level(0.0));
        assert_eq!(Effect::new(Preset::Custom(9, Drives::Position), vec![1]).at_with(0, 0.5, &presets), Motion::Position { pan: 0.0, tilt: 0.0 });
    }

    #[test]
    fn a_preset_with_tracks_for_several_things_drives_each() {
        let red_to_blue = vec![Point::new(0.0, Value::Color([1.0, 0.0, 0.0]), Curve::Linear), Point::new(0.5, Value::Color([0.0, 0.0, 1.0]), Curve::Linear)];
        let p = preset(vec![(Track::Intensity, sine()), (Track::Color, red_to_blue), (Track::Pan, sine()), (Track::Tilt, vec![Point::level(0.0, 0.5, Curve::Smooth)])]);
        assert_eq!(p.drives(), Drives::ALL);
        assert_eq!(p.motion(Drives::Intensity, 0.25, 0.5), Motion::Level(0.5));
        assert_eq!(p.motion(Drives::Position, 0.25, 0.1), Motion::Position { pan: 0.1, tilt: 0.05 });
        // Colors blend in red, green and blue, and the size is how much of
        // the fixture's color they take, as with Rainbow.
        assert_eq!(p.motion(Drives::Color, 0.25, 0.6), Motion::Color { rgb: [0.5, 0.0, 0.5], mix: 0.6 });
        assert_eq!(p.motion(Drives::Color, 0.75, 2.0), Motion::Color { rgb: [0.5, 0.0, 0.5], mix: 1.0 });
        // Which fixtures can run it on what: those with what a track drives.
        let mut show = Show::default();
        add(&mut show, "airsplice/dimmer", 1, 1, 1, 1);
        add(&mut show, "airsplice/rgb", 1, 2, 1, 10);
        add(&mut show, "airsplice/moving-head", 1, 3, 1, 20);
        let id = show.add_preset(p);
        let can = |channel: u32| Drives::ALL.into_iter().filter(|d| show.can_run(channel, Preset::Custom(id, *d))).collect::<Vec<_>>();
        assert_eq!((can(1), can(2), can(3)), (vec![Drives::Intensity], vec![Drives::Intensity, Drives::Color], Drives::ALL.to_vec()));
        assert!(!show.can_run(3, Preset::Custom(id + 1, Drives::Intensity)), "no such preset");
    }

    #[test]
    fn a_built_in_preset_drawn_as_a_custom_one_does_the_same() {
        for built_in in [Preset::Pulse, Preset::Wave, Preset::Chase, Preset::Circle, Preset::PanSweep, Preset::TiltSweep] {
            let channels = vec![1, 2, 3];
            let was = Effect::new(built_in, channels.clone());
            let presets = [Custom { tracks: Custom::from_builtin(built_in, channels.len()).unwrap(), ..Custom::new(1, "Copy") }];
            let drawn = Effect { preset: Preset::Custom(1, built_in.drives()), ..was.clone() };
            for place in 0..3 {
                for i in 0..400 {
                    let t = i as f64 * 0.0137;
                    let near = |a: f32, b: f32| (a - b).abs() < 0.0005;
                    let same = match (was.at(place, t), drawn.at_with(place, t, &presets)) {
                        (Motion::Level(a), Motion::Level(b)) => near(a, b),
                        (Motion::Position { pan, tilt }, Motion::Position { pan: p, tilt: q }) => near(pan, p) && near(tilt, q),
                        _ => false,
                    };
                    assert!(same, "{built_in:?} on fixture {place} at {t}: {:?} and {:?}", was.at(place, t), drawn.at_with(place, t, &presets));
                }
            }
        }
        assert!(Custom::from_builtin(Preset::Flicker, 3).is_none() && Custom::from_builtin(Preset::Rainbow, 3).is_none());
    }

    #[test]
    fn numbers_and_points_from_a_file_are_put_right() {
        let mut p = preset(vec![
            (Track::Pan, vec![Point::level(0.75, 5.0, Curve::Linear), Point::level(f32::NAN, 0.0, Curve::Linear), Point::level(-1.0, -7.0, Curve::Step), Point::level(0.5, f32::INFINITY, Curve::Step), Point::new(0.1, Value::Color([1.0; 3]), Curve::Smooth)]),
            (Track::Color, vec![Point::new(2.0, Value::Color([4.0, -1.0, 0.5]), Curve::Smooth), Point::level(0.5, 0.5, Curve::Smooth)]),
        ]);
        (p.rate, p.size, p.spread) = (f32::NAN, 9.0, -99.0);
        assert!(p.check());
        assert_eq!((p.rate, p.size, p.spread), (1.0, 1.0, -MAX_SPREAD));
        assert_eq!(p.tracks[&Track::Pan], [Point::level(0.0, -1.0, Curve::Step), Point::level(0.75, 1.0, Curve::Linear)], "in order, in range, and what is not a number or a level dropped");
        assert_eq!(p.tracks[&Track::Color], [Point::new(1.0, Value::Color([1.0, 0.0, 0.5]), Curve::Smooth)]);
        assert!(!p.check(), "nothing more to put right");
        let mut long = preset(vec![(Track::Tilt, (0..1000).map(|i| Point::level(i as f32 / 1000.0, 0.0, Curve::Linear)).collect())]);
        assert!(long.check());
        assert_eq!(long.tracks[&Track::Tilt].len(), MAX_POINTS);
    }

    #[test]
    fn presets_have_ids_and_names_of_their_own_and_missing_ones_are_said() {
        let mut show = Show::default();
        add(&mut show, "airsplice/dimmer", 2, 1, 1, 1);
        assert_eq!((show.add_preset(Custom::new(0, "Sway")), show.add_preset(Custom::new(0, "sway")), show.add_preset(Custom::new(0, "Pulse")), show.add_preset(Custom::new(0, " "))), (1, 2, 3, 4));
        assert_eq!(show.presets.iter().map(|p| p.name.as_str()).collect::<Vec<_>>(), ["Sway", "sway 2", "Pulse 2", "Preset"], "no two alike, and none a built-in one's");
        assert_eq!(show.preset_label(Preset::Custom(2, Drives::Position)), "sway 2");
        // As a file might have them: an id twice, none, a name twice.
        show.presets[1].id = 1;
        show.presets[2].id = 0;
        show.presets[3].name = "Sway".into();
        let cue = |n: u32, id: u32| Cue { number: CueNumber::whole(n), effects: vec![Started { effect: Effect::new(Preset::Custom(id, Drives::Intensity), vec![1, 2]), only: vec![] }], ..Cue::default() };
        show.cues = vec![cue(1, 1), cue(2, 77)];
        let (show, fixed) = show.checked().unwrap();
        assert_eq!(show.presets.iter().map(|p| (p.id, p.name.as_str())).collect::<Vec<_>>(), [(1, "Sway"), (5, "sway 2"), (6, "Pulse 2"), (4, "Sway 3")]);
        assert_eq!(fixed.len(), 4, "{fixed:?}");
        assert_eq!(fixed[3], "cue 2: it starts custom preset 77, which is not in the show: that effect does nothing");
        assert_eq!(show.cues_starting(1), [CueNumber::whole(1)]);
        // Taken out of the show, it is taken out of the cues that start it.
        let mut show = show;
        show.remove_preset(1);
        assert!(show.cues[0].effects.is_empty() && show.custom(1).is_none() && show.cues_starting(1).is_empty());
        assert_eq!(show.missing_presets().len(), 1, "the one that was never there is still said");
    }
}
