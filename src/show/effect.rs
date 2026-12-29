//! Effects: a waveform run on a parameter of some fixtures, so a look moves
//! by itself. An effect is plain data (a preset, a rate, a size, a spread
//! across its fixtures, a phase and the fixtures in order), and what it does
//! at any moment is a pure function of that data, a fixture's place in the
//! list and the time since it started (`Effect::at`). Nothing is kept from
//! one moment to the next, so playback can be asked about any time, and a
//! timeline could be laid over the same data later.
//!
//! An effect swings around a fixture's own value: intensity at 50% with a
//! sine of size 20% goes from 30% to 70%. A cue holds the effects it starts
//! and the ones it stops (`Cue::effects`, `Cue::release`), and they track
//! through later cues as values do, a slot at a time: a fixture runs at
//! most one effect on its intensity, one on its color and one on its
//! position (`Drives`).
//!
//! Beside the built-in presets a show has the ones drawn in it
//! (`custom`): an effect runs one by its id, on one of the things it has a
//! track for.

use std::collections::BTreeSet;

use airsplice_fixture::Attribute;
use serde::{Deserialize, Serialize};
use serde_norway::Mapping;

use super::custom::{self, Custom, Track};
use super::{Cue, Show, file};

/// The fastest an effect runs, in cycles a second: the output is sent 40
/// times a second, and faster than this is a strobe, which fixtures have
/// channels of their own for.
pub const MAX_RATE: f32 = 10.0;
/// The most waves an effect is spread into across its fixtures, either way.
pub const MAX_SPREAD: f32 = 16.0;

/// What an effect moves on a fixture. A fixture runs one effect on each.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Drives {
    Intensity,
    Color,
    /// Pan and tilt.
    Position,
}

impl Drives {
    pub const ALL: [Drives; 3] = [Drives::Intensity, Drives::Color, Drives::Position];
}

/// A fixture's effect on one thing: its channel and what is driven.
pub type Slot = (u32, Drives);

/// The effects there are to choose from: each a waveform and what it drives.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Preset {
    /// A sine on intensity, every fixture together.
    Pulse,
    /// A sine on intensity, one wave across the fixtures.
    Wave,
    /// Intensity up on one fixture at a time, down on the rest.
    Chase,
    /// Intensity wandering at random, smoothly, each fixture its own way.
    Flicker,
    /// The hue going round the color wheel, one rainbow across the fixtures.
    Rainbow,
    /// Pan and tilt a quarter of a cycle apart.
    Circle,
    /// A sine on pan.
    PanSweep,
    /// A sine on tilt.
    TiltSweep,
    /// One of the show's custom presets, by its id, and which of the
    /// things it has tracks for this effect drives: an effect is on one
    /// slot, so a preset with tracks for several runs as one effect on
    /// each, started together.
    #[serde(skip)]
    Custom(u32, Drives),
}

impl Preset {
    /// The built-in ones.
    pub const ALL: [Preset; 8] = [Preset::Pulse, Preset::Wave, Preset::Chase, Preset::Flicker, Preset::Rainbow, Preset::Circle, Preset::PanSweep, Preset::TiltSweep];

    pub fn label(self) -> &'static str {
        match self {
            Preset::Pulse => "Pulse",
            Preset::Wave => "Wave",
            Preset::Chase => "Chase",
            Preset::Flicker => "Flicker",
            Preset::Rainbow => "Rainbow",
            Preset::Circle => "Circle",
            Preset::PanSweep => "Pan sweep",
            Preset::TiltSweep => "Tilt sweep",
            // Its name is the show's to say (`Show::preset_label`).
            Preset::Custom(..) => "Custom",
        }
    }

    pub fn drives(self) -> Drives {
        match self {
            Preset::Pulse | Preset::Wave | Preset::Chase | Preset::Flicker => Drives::Intensity,
            Preset::Rainbow => Drives::Color,
            Preset::Circle | Preset::PanSweep | Preset::TiltSweep => Drives::Position,
            Preset::Custom(_, drives) => drives,
        }
    }

    /// The rate, size and spread one starts with, to be adjusted from.
    fn knobs(self) -> (f32, f32, f32) {
        match self {
            Preset::Pulse => (0.5, 0.5, 0.0),
            Preset::Wave => (0.5, 0.5, 1.0),
            Preset::Chase => (1.0, 1.0, 1.0),
            Preset::Flicker => (4.0, 0.15, 0.0),
            Preset::Rainbow => (0.1, 1.0, 1.0),
            Preset::Circle => (0.25, 0.1, 0.0),
            Preset::PanSweep => (0.25, 0.15, 0.0),
            Preset::TiltSweep => (0.25, 0.1, 0.0),
            // A custom preset has its own (`Custom::rate` and the rest).
            Preset::Custom(..) => (0.5, 1.0, 0.0),
        }
    }
}

/// An effect. Two with the same data are the same effect: a cue that starts
/// what is already running leaves it running, in step.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "Written", into = "Written")]
pub struct Effect {
    pub preset: Preset,
    /// Cycles a second.
    pub rate: f32,
    /// How far it swings from the fixture's own value, as a fraction of the
    /// parameter's range (for Rainbow, how much of the color is the
    /// rainbow's).
    pub size: f32,
    /// How much of a cycle the fixtures are apart, from the first to the
    /// end of the list: 0 is all together, 1 one whole wave across them,
    /// more is more waves, and negative runs the other way.
    pub spread: f32,
    /// Where in its cycle it starts, in cycles.
    pub phase: f32,
    /// The fixtures it runs across, in order: a fixture's place in the list
    /// is its place in the spread.
    pub channels: Vec<u32>,
    /// Keys this version does not know, kept as they were.
    pub other: Mapping,
}

/// An effect as a file has it. A built-in preset is written by its name;
/// a custom one by its id, a number, which no name can be taken for, with
/// what it drives beside it.
#[derive(Serialize, Deserialize)]
struct Written {
    preset: Named,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    drives: Option<Drives>,
    #[serde(default = "one", skip_serializing_if = "is_one", serialize_with = "file::numbers::number")]
    rate: f32,
    #[serde(default = "one", skip_serializing_if = "is_one", serialize_with = "file::numbers::number")]
    size: f32,
    #[serde(default, skip_serializing_if = "is_zero", serialize_with = "file::numbers::number")]
    spread: f32,
    #[serde(default, skip_serializing_if = "is_zero", serialize_with = "file::numbers::number")]
    phase: f32,
    channels: Vec<u32>,
    #[serde(flatten)]
    other: Mapping,
}

/// A preset as `preset:` names it: a built-in one's name, or a custom
/// one's id.
enum Named {
    BuiltIn(Preset),
    Custom(u32),
}

impl Serialize for Named {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        match self {
            Named::BuiltIn(preset) => preset.serialize(ser),
            Named::Custom(id) => ser.serialize_u32(*id),
        }
    }
}

impl<'de> Deserialize<'de> for Named {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Named, D::Error> {
        struct Either;
        impl serde::de::Visitor<'_> for Either {
            type Value = Named;

            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a built-in preset's name or a custom preset's id")
            }

            fn visit_u64<E: serde::de::Error>(self, id: u64) -> Result<Named, E> {
                u32::try_from(id).map(Named::Custom).map_err(|_| E::custom(format!("{id} is not a custom preset's id")))
            }

            fn visit_i64<E: serde::de::Error>(self, id: i64) -> Result<Named, E> {
                u32::try_from(id).map(Named::Custom).map_err(|_| E::custom(format!("{id} is not a custom preset's id")))
            }

            fn visit_str<E: serde::de::Error>(self, name: &str) -> Result<Named, E> {
                Preset::deserialize(serde::de::value::StrDeserializer::new(name)).map(Named::BuiltIn)
            }
        }
        de.deserialize_any(Either)
    }
}

impl TryFrom<Written> for Effect {
    type Error = String;

    fn try_from(w: Written) -> Result<Effect, String> {
        let preset = match (w.preset, w.drives) {
            (Named::BuiltIn(preset), _) => preset,
            (Named::Custom(id), Some(drives)) => Preset::Custom(id, drives),
            (Named::Custom(id), None) => return Err(format!("an effect running custom preset {id} must say what it drives: intensity, color or position")),
        };
        Ok(Effect { preset, rate: w.rate, size: w.size, spread: w.spread, phase: w.phase, channels: w.channels, other: w.other })
    }
}

impl From<Effect> for Written {
    fn from(e: Effect) -> Written {
        let (preset, drives) = match e.preset {
            Preset::Custom(id, drives) => (Named::Custom(id), Some(drives)),
            built_in => (Named::BuiltIn(built_in), None),
        };
        Written { preset, drives, rate: e.rate, size: e.size, spread: e.spread, phase: e.phase, channels: e.channels, other: e.other }
    }
}

pub(super) fn one() -> f32 {
    1.0
}

pub(super) fn is_one(v: &f32) -> bool {
    *v == 1.0
}

pub(super) fn is_zero(v: &f32) -> bool {
    *v == 0.0
}

/// What an effect does to a fixture at one moment, before the fade that
/// brings it in or out scales it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Motion {
    /// Added to intensity.
    Level(f32),
    /// Added to pan and to tilt.
    Position { pan: f32, tilt: f32 },
    /// The color to mix in, and how much of the result it is.
    Color { rgb: [f32; 3], mix: f32 },
}

impl Effect {
    /// `preset` across `channels`, with the knobs it starts with.
    pub fn new(preset: Preset, channels: Vec<u32>) -> Effect {
        let (rate, size, spread) = preset.knobs();
        Effect { preset, rate, size, spread, phase: 0.0, channels, other: Mapping::new() }
    }

    pub fn drives(&self) -> Drives {
        self.preset.drives()
    }

    /// `channel`'s place in the list.
    pub fn place(&self, channel: u32) -> Option<usize> {
        self.channels.iter().position(|c| *c == channel)
    }

    /// How many cycles the fixture at `place` is into, `t` seconds after
    /// the effect started. Each fixture is behind the one before it, so the
    /// wave runs from the first to the last.
    fn turns(&self, place: usize, t: f64) -> f64 {
        self.rate as f64 * t + self.phase as f64 - self.spread as f64 * place as f64 / self.channels.len().max(1) as f64
    }

    /// What it does to the fixture at `place` in its list, `t` seconds
    /// after it started, when it runs a built-in preset: a custom one
    /// needs the show's presets (`at_with`), and does nothing here.
    pub fn at(&self, place: usize, t: f64) -> Motion {
        self.at_with(place, t, &[])
    }

    /// What it does to the fixture at `place` in its list, `t` seconds
    /// after it started, with the show's custom `presets` as they are now.
    /// One running a preset that is not among them does nothing.
    pub fn at_with(&self, place: usize, t: f64, presets: &[Custom]) -> Motion {
        let x = self.turns(place, t);
        let angle = x.rem_euclid(1.0) * std::f64::consts::TAU;
        let (sine, cosine) = (angle.sin() as f32, angle.cos() as f32);
        let size = self.size;
        match self.preset {
            Preset::Pulse | Preset::Wave => Motion::Level(size * sine),
            Preset::Chase => {
                // Up for one fixture's share of the cycle: with a spread of
                // 1, one at a time. Two at least, or one fixture alone
                // would stay up.
                let share = 1.0 / self.channels.len().max(2) as f64;
                Motion::Level(if x.rem_euclid(1.0) < share { size } else { -size })
            }
            Preset::Flicker => Motion::Level(size * noise(x, place as u64)),
            Preset::Rainbow => Motion::Color { rgb: hue(x.rem_euclid(1.0) as f32), mix: size.clamp(0.0, 1.0) },
            Preset::Circle => Motion::Position { pan: size * sine, tilt: size * cosine },
            Preset::PanSweep => Motion::Position { pan: size * sine, tilt: 0.0 },
            Preset::TiltSweep => Motion::Position { pan: 0.0, tilt: size * sine },
            Preset::Custom(id, drives) => match presets.iter().find(|p| p.id == id) {
                Some(preset) => preset.motion(drives, x.rem_euclid(1.0) as f32, size),
                None => custom::nothing(drives),
            },
        }
    }

    /// Its numbers as a show may hold them: a file can say anything, and
    /// these reach arithmetic on the DMX thread. Whether any was put right.
    pub fn check(&mut self) -> bool {
        let before = (self.rate, self.size, self.spread, self.phase, self.channels.len());
        let finite = |v: f32, or: f32| if v.is_finite() { v } else { or };
        self.rate = finite(self.rate, 1.0).clamp(0.0, MAX_RATE);
        self.size = finite(self.size, 1.0).clamp(0.0, 1.0);
        self.spread = finite(self.spread, 0.0).clamp(-MAX_SPREAD, MAX_SPREAD);
        self.phase = finite(self.phase, 0.0).rem_euclid(1.0);
        // A fixture has one place in the list: its first.
        let mut seen = BTreeSet::new();
        self.channels.retain(|c| seen.insert(*c));
        // NaN is not equal to itself, so one that was put right shows here.
        before != (self.rate, self.size, self.spread, self.phase, self.channels.len())
    }
}

/// A value an effect has moved, held to the parameter's range.
pub fn swing(base: f32, by: f32) -> f32 {
    (base + by).clamp(0.0, 1.0)
}

/// The fully saturated color a `turn` (0 to 1) round the color wheel from
/// red.
fn hue(turn: f32) -> [f32; 3] {
    let h = turn.rem_euclid(1.0) * 6.0;
    let rise = h.fract();
    match h as u32 {
        0 => [1.0, rise, 0.0],
        1 => [1.0 - rise, 1.0, 0.0],
        2 => [0.0, 1.0, rise],
        3 => [0.0, 1.0 - rise, 1.0],
        4 => [rise, 0.0, 1.0],
        _ => [1.0, 0.0, 1.0 - rise],
    }
}

/// A number from -1 to 1 that is always the same for the same `i` and
/// `seed`, and looks unrelated to its neighbours'.
fn chance(i: i64, seed: u64) -> f32 {
    let mut h = (i as u64).wrapping_mul(0x9e37_79b9_7f4a_7c15) ^ seed.wrapping_add(1).wrapping_mul(0xc2b2_ae3d_27d4_eb4f);
    h ^= h >> 33;
    h = h.wrapping_mul(0xff51_afd7_ed55_8ccd);
    h ^= h >> 33;
    (h >> 40) as f32 / (1u64 << 23) as f32 - 1.0
}

/// Smooth random movement from -1 to 1: a new value to head for every
/// cycle, eased between. It comes from `x` and `seed` alone, so it is the
/// same whenever it is asked for, as every other waveform is.
fn noise(x: f64, seed: u64) -> f32 {
    let i = x.floor();
    let f = (x - i) as f32;
    let ease = f * f * (3.0 - 2.0 * f);
    let (a, b) = (chance(i as i64, seed), chance(i as i64 + 1, seed));
    a + (b - a) * ease
}

/// An effect a cue starts.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Started {
    #[serde(flatten)]
    pub effect: Effect,
    /// The fixtures of the effect's list it starts on here, when not all
    /// of them: the rest keep whatever they were doing, and these keep
    /// their places in the whole list. Written when a cue has to put back
    /// part of an effect that an edit to the cue before it would otherwise
    /// have changed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<u32>,
}

impl Started {
    /// The channels it starts on, in the effect's order.
    pub fn on(&self) -> impl Iterator<Item = u32> + '_ {
        self.effect.channels.iter().copied().filter(|c| self.only.is_empty() || self.only.contains(c))
    }

    fn starts(&self, (channel, drives): Slot) -> bool {
        self.effect.drives() == drives && (self.only.is_empty() || self.only.contains(&channel)) && self.effect.channels.contains(&channel)
    }

    /// Stop starting it on `channel`. Whether it still starts on any.
    fn without(&mut self, channel: u32) -> bool {
        // No list is every fixture, so the list is written out first.
        if self.only.is_empty() {
            self.only = self.effect.channels.clone();
        }
        self.only.retain(|c| *c != channel);
        !self.only.is_empty()
    }

    /// Its numbers and lists as a show may hold them (`Effect::check`),
    /// with the fixtures it starts on each one of the effect's, once: the
    /// rest of the code counts on that. Whether anything was put right;
    /// none when its list names no fixture of the effect's, so it starts
    /// nothing and is to be dropped.
    pub fn check(&mut self) -> Option<bool> {
        let put_right = self.effect.check();
        let before = self.only.len();
        let mut seen = BTreeSet::new();
        self.only.retain(|c| self.effect.channels.contains(c) && seen.insert(*c));
        if before > 0 && self.only.is_empty() {
            return None;
        }
        // Every one of them is no list.
        if self.only.len() == self.effect.channels.len() {
            self.only.clear();
        }
        Some(put_right || self.only.len() != before)
    }
}

impl Cue {
    /// Whether the cue itself says what `slot` does: starts an effect
    /// there, or stops one.
    pub fn sets_effect(&self, slot: Slot) -> bool {
        self.release.get(&slot.1).is_some_and(|channels| channels.contains(&slot.0)) || self.effects.iter().any(|s| s.starts(slot))
    }

    /// Have the cue say nothing about `slot`, which then tracks.
    pub fn clear_effect(&mut self, slot: Slot) {
        if let Some(channels) = self.release.get_mut(&slot.1) {
            channels.remove(&slot.0);
        }
        self.release.retain(|_, channels| !channels.is_empty());
        self.effects.retain_mut(|s| !s.starts(slot) || s.without(slot.0));
    }

    /// Have the cue start `effect` on `slot`'s fixture (one of the
    /// effect's), or with none stop whatever runs there.
    pub fn set_effect(&mut self, slot: Slot, effect: Option<&Effect>) {
        self.clear_effect(slot);
        let Some(effect) = effect.filter(|e| e.drives() == slot.1 && e.place(slot.0).is_some()) else {
            self.release.entry(slot.1).or_default().insert(slot.0);
            return;
        };
        // Beside the rest of the same effect the cue starts, if it does.
        match self.effects.iter_mut().find(|s| s.effect == *effect) {
            Some(s) => {
                s.only.push(slot.0);
                // All of them: no list. (The list holds each fixture once,
                // so as many as the effect has is all of them.)
                if s.only.len() == s.effect.channels.len() {
                    s.only.clear();
                }
            }
            None => {
                let only = if effect.channels.len() == 1 { Vec::new() } else { vec![slot.0] };
                self.effects.push(Started { effect: effect.clone(), only });
            }
        }
    }

    /// What the cue does to effects, a slot at a time, in the order it is
    /// played: what it stops, then what it starts.
    pub fn effect_changes(&self) -> Vec<(Slot, Option<&Effect>)> {
        let stops = self.release.iter().flat_map(|(drives, channels)| channels.iter().map(move |c| ((*c, *drives), None)));
        let starts = self.effects.iter().flat_map(|s| s.on().map(move |c| ((c, s.effect.drives()), Some(&s.effect))));
        stops.chain(starts).collect()
    }

    /// Forget `channel`: a fixture taken out of the patch.
    pub(super) fn forget_effects(&mut self, channel: u32) {
        for drives in Drives::ALL {
            if let Some(channels) = self.release.get_mut(&drives) {
                channels.remove(&channel);
            }
        }
        self.release.retain(|_, channels| !channels.is_empty());
        self.effects.retain_mut(|s| {
            // Started on that fixture alone: nothing is left to start.
            if !s.only.is_empty() && s.only.iter().all(|c| *c == channel) {
                return false;
            }
            s.only.retain(|c| *c != channel);
            s.effect.channels.retain(|c| *c != channel);
            !s.effect.channels.is_empty()
        });
    }
}

impl Show {
    /// Whether `channel`'s fixture has what `preset` drives: a dimmer (or
    /// colors to dim), color mixing, or pan and tilt. Wheels and macros
    /// have no in-between values to run a waveform over, so no preset
    /// drives them.
    pub fn can_run(&self, channel: u32, preset: Preset) -> bool {
        let has = |a: Attribute| !self.with_attribute(channel, a).is_empty();
        match preset {
            Preset::Pulse | Preset::Wave | Preset::Chase | Preset::Flicker => has(Attribute::Intensity),
            Preset::Rainbow => [Attribute::Red, Attribute::Green, Attribute::Blue, Attribute::Cyan, Attribute::Magenta, Attribute::Yellow].into_iter().any(has),
            Preset::Circle => has(Attribute::Pan) && has(Attribute::Tilt),
            Preset::PanSweep => has(Attribute::Pan),
            Preset::TiltSweep => has(Attribute::Tilt),
            Preset::Custom(id, drives) => self.custom(id).is_some_and(|p| {
                let track = |t: Track| p.tracks.contains_key(&t);
                match drives {
                    Drives::Intensity => track(Track::Intensity) && has(Attribute::Intensity),
                    Drives::Color => track(Track::Color) && [Attribute::Red, Attribute::Green, Attribute::Blue, Attribute::Cyan, Attribute::Magenta, Attribute::Yellow].into_iter().any(has),
                    Drives::Position => (track(Track::Pan) && has(Attribute::Pan)) || (track(Track::Tilt) && has(Attribute::Tilt)),
                }
            }),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::tests::add;
    use crate::show::CueNumber;

    fn level(e: &Effect, place: usize, t: f64) -> f32 {
        match e.at(place, t) {
            Motion::Level(v) => (v * 1000.0).round() / 1000.0,
            other => panic!("{other:?} is not a level"),
        }
    }

    fn effect(preset: Preset, rate: f32, size: f32, spread: f32, channels: &[u32]) -> Effect {
        Effect { rate, size, spread, ..Effect::new(preset, channels.to_vec()) }
    }

    #[test]
    fn a_sine_swings_by_its_size_once_a_cycle() {
        // Two seconds a cycle, 20% either way.
        let e = effect(Preset::Pulse, 0.5, 0.2, 0.0, &[1, 2]);
        let over: Vec<f32> = [0.0, 0.5, 1.0, 1.5, 2.0].map(|t| level(&e, 0, t)).to_vec();
        assert_eq!(over, [0.0, 0.2, 0.0, -0.2, 0.0]);
        assert_eq!(level(&e, 1, 0.5), 0.2, "with no spread the fixtures move together");
        // Around 50% that is 30% to 70%; around what is near an end, held to the range.
        assert_eq!((swing(0.5, 0.2), swing(0.5, -0.2)), (0.7, 0.3));
        assert_eq!((swing(0.9, 0.2), swing(0.1, -0.2)), (1.0, 0.0));
    }

    #[test]
    fn a_spread_puts_each_fixture_behind_the_one_before() {
        let e = effect(Preset::Wave, 1.0, 1.0, 1.0, &[1, 2, 3, 4]);
        // One wave across four: a quarter of a cycle apart.
        assert_eq!([0, 1, 2, 3].map(|place| level(&e, place, 0.25)), [1.0, 0.0, -1.0, 0.0]);
        // Each does what the one before did a quarter of a second earlier.
        assert_eq!(level(&e, 1, 0.6), level(&e, 0, 0.35));
        // Negative runs the other way, and 2 is two waves across them.
        let back = Effect { spread: -1.0, ..e.clone() };
                assert_eq!(level(&back, 1, 0.0), 1.0, "the second fixture is ahead, not behind");
        let twice = Effect { spread: 2.0, ..e.clone() };
        assert_eq!(level(&twice, 2, 0.25), level(&twice, 0, 0.25));
        // The phase moves the whole effect along its cycle.
        let later = Effect { phase: 0.25, ..e };
        assert_eq!(level(&later, 0, 0.0), 1.0);
    }

    #[test]
    fn a_chase_is_up_on_one_fixture_at_a_time() {
        let e = Effect::new(Preset::Chase, vec![5, 6, 7]);
        assert_eq!((e.rate, e.size, e.spread), (1.0, 1.0, 1.0));
        for (t, up) in [(0.1, 0), (0.4, 1), (0.7, 2), (1.1, 0)] {
            assert_eq!([0, 1, 2].map(|place| level(&e, place, t)), [0, 1, 2].map(|place| if place == up { 1.0 } else { -1.0 }), "at {t}");
        }
        // One fixture alone still goes down for half its cycle.
        let alone = Effect::new(Preset::Chase, vec![5]);
        assert_eq!((level(&alone, 0, 0.25), level(&alone, 0, 0.75)), (1.0, -1.0));
    }

    #[test]
    fn a_flicker_is_the_same_whenever_it_is_asked_for() {
        let e = Effect::new(Preset::Flicker, vec![1, 2, 3]);
        let over = |place: usize| (0..200).map(|i| level(&e, place, i as f64 * 0.025)).collect::<Vec<f32>>();
        assert_eq!(over(0), over(0), "from the time and the fixture alone");
        assert_ne!(over(0), over(1), "each fixture its own way");
        assert!(over(0).iter().all(|v| v.abs() <= e.size + 0.001), "within its size");
        // Smooth: a 40th of a second moves it a little, never a jump.
        assert!(over(2).windows(2).all(|w| (w[1] - w[0]).abs() < e.size * 0.5), "{:?}", over(2));
        assert!(over(2).windows(2).any(|w| w[0] != w[1]), "it moves");
    }

    #[test]
    fn a_rainbow_goes_round_the_color_wheel_and_a_circle_round_its_centre() {
        let e = effect(Preset::Rainbow, 1.0, 1.0, 1.0, &[1, 2, 3]);
        let color = |place: usize, t: f64| match e.at(place, t) {
            Motion::Color { rgb, mix } => (rgb.map(|v| (v * 100.0).round() / 100.0), mix),
            other => panic!("{other:?} is not a color"),
        };
        assert_eq!(color(0, 0.0), ([1.0, 0.0, 0.0], 1.0), "red first");
        assert_eq!(color(0, 1.0 / 3.0).0, [0.0, 1.0, 0.0]);
        assert_eq!(color(0, 2.0 / 3.0).0, [0.0, 0.0, 1.0]);
        assert_eq!(color(1, 1.0 / 3.0).0, [1.0, 0.0, 0.0], "the second is a third of the wheel behind");
        let c = effect(Preset::Circle, 1.0, 0.1, 0.0, &[1]);
        let round = |t: f64| match c.at(0, t) {
            Motion::Position { pan, tilt } => ((pan * 1000.0).round() / 1000.0, (tilt * 1000.0).round() / 1000.0),
            other => panic!("{other:?} is not a position"),
        };
        assert_eq!([0.0, 0.25, 0.5, 0.75].map(round), [(0.0, 0.1), (0.1, 0.0), (0.0, -0.1), (-0.1, 0.0)]);
        assert_eq!(effect(Preset::PanSweep, 1.0, 0.2, 0.0, &[1]).at(0, 0.25), Motion::Position { pan: 0.2, tilt: 0.0 });
        assert_eq!(effect(Preset::TiltSweep, 1.0, 0.2, 0.0, &[1]).at(0, 0.25), Motion::Position { pan: 0.0, tilt: 0.2 });
    }

    #[test]
    fn numbers_from_a_file_are_put_in_range() {
        let mut e = Effect { rate: f32::NAN, size: 7.0, spread: f32::INFINITY, phase: -0.25, channels: vec![1, 2, 1], ..Effect::new(Preset::Wave, vec![]) };
        assert!(e.check());
        assert_eq!((e.rate, e.size, e.spread, e.phase, e.channels.clone()), (1.0, 1.0, 0.0, 0.75, vec![1, 2]));
        assert!(!e.check(), "nothing more to put right");
        // What a cue starts it on: each of the effect's fixtures once.
        let mut started = Started { effect: e.clone(), only: vec![2, 9, 2] };
        assert_eq!((started.check(), started.only.clone()), (Some(true), vec![2]));
        let mut all = Started { effect: e.clone(), only: vec![2, 1] };
        assert_eq!((all.check(), all.only.clone()), (Some(true), vec![]), "all of them is no list");
        assert_eq!(Started { effect: e.clone(), only: vec![9] }.check(), None, "on none of its fixtures: nothing to start");
        // No fixtures, and a rate of nothing: neither divides by zero.
        let empty = Effect { rate: 0.0, ..Effect::new(Preset::Chase, vec![]) };
        assert_eq!(empty.at(0, 5.0), Motion::Level(1.0));
    }

    #[test]
    fn a_cue_starts_an_effect_on_all_or_some_of_its_fixtures() {
        let wave = Effect::new(Preset::Wave, vec![1, 2, 3]);
        let mut cue = Cue::default();
        for c in [1, 2] {
            cue.set_effect((c, Drives::Intensity), Some(&wave));
        }
        assert_eq!(cue.effects, [Started { effect: wave.clone(), only: vec![1, 2] }]);
        assert!(cue.sets_effect((2, Drives::Intensity)) && !cue.sets_effect((3, Drives::Intensity)) && !cue.sets_effect((2, Drives::Color)));
        cue.set_effect((3, Drives::Intensity), Some(&wave));
        assert_eq!(cue.effects, [Started { effect: wave.clone(), only: vec![] }], "all of them: no list");
        // Stopping one takes it out of what starts, and says so.
        cue.set_effect((2, Drives::Intensity), None);
        assert_eq!((cue.effects[0].only.clone(), cue.release[&Drives::Intensity].iter().copied().collect::<Vec<_>>()), (vec![1, 3], vec![2]));
        assert_eq!(cue.effect_changes(), [((2, Drives::Intensity), None), ((1, Drives::Intensity), Some(&wave)), ((3, Drives::Intensity), Some(&wave))]);
        // Another effect on the same slot takes its place.
        let pulse = Effect::new(Preset::Pulse, vec![1]);
        cue.set_effect((1, Drives::Intensity), Some(&pulse));
        assert_eq!(cue.effects.iter().map(|s| (s.effect.preset, s.on().collect::<Vec<_>>())).collect::<Vec<_>>(), [(Preset::Wave, vec![3]), (Preset::Pulse, vec![1])]);
        cue.clear_effect((2, Drives::Intensity));
        cue.clear_effect((3, Drives::Intensity));
        cue.clear_effect((1, Drives::Intensity));
        assert!(cue.effects.is_empty() && cue.release.is_empty());
    }

    #[test]
    fn presets_are_for_fixtures_that_have_what_they_drive() {
        let mut show = Show::default();
        add(&mut show, "airsplice/dimmer", 1, 1, 1, 1);
        add(&mut show, "airsplice/rgb", 1, 2, 1, 10);
        add(&mut show, "airsplice/moving-head", 1, 3, 1, 20);
        add(&mut show, crate::show::library::PLAYER, 1, 4, 1, 40);
        let can = |channel: u32| Preset::ALL.into_iter().filter(|p| show.can_run(channel, *p)).collect::<Vec<_>>();
        assert_eq!(can(1), [Preset::Pulse, Preset::Wave, Preset::Chase, Preset::Flicker]);
        assert_eq!(can(2), [Preset::Pulse, Preset::Wave, Preset::Chase, Preset::Flicker, Preset::Rainbow], "dimmed by its colors");
        assert_eq!(can(3), Preset::ALL);
        assert_eq!(can(4), [Preset::Pulse, Preset::Wave, Preset::Chase, Preset::Flicker], "its clip and control snap: nothing runs on them");
        assert!(can(9).is_empty(), "no such channel");
    }

    #[test]
    fn a_fixture_taken_out_of_the_patch_leaves_the_effects_it_was_in() {
        let mut show = Show::default();
        add(&mut show, "airsplice/dimmer", 3, 1, 1, 1);
        let wave = Effect::new(Preset::Wave, vec![1, 2, 3]);
        let mut cue = Cue { number: CueNumber::whole(1), ..Cue::default() };
        cue.effects = vec![Started { effect: wave.clone(), only: vec![] }, Started { effect: Effect::new(Preset::Pulse, vec![2, 3]), only: vec![2] }];
        cue.release.entry(Drives::Color).or_default().insert(2);
        show.cues.push(cue);
        show.remove_fixture(2);
        assert_eq!(show.cues[0].effects, [Started { effect: Effect { channels: vec![1, 3], ..wave }, only: vec![] }]);
        assert!(show.cues[0].release.is_empty());
    }
}
