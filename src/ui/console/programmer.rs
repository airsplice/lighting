//! The programmer: selecting channels and setting their values, by hand or into the cue edited blind.
//!
//! Intensity, the colors, pan and tilt, and the player's clip, control and
//! volume stand for every control doing that on each fixture, whatever
//! its type calls it: one Intensity fader dims a dimmer's "Dimmer" and an
//! LED's "Intensity" together. Other controls are set by name, on the
//! selected fixtures that have them.

use airsplice_fixture::Attribute;

use super::*;
use crate::show::Info;

/// Parameters that stand for every control doing an attribute, in the
/// programmer's order.
pub const SHARED: [(Param, Attribute); 10] = [
    (Param::INTENSITY, Attribute::Intensity),
    (Param::RED, Attribute::Red),
    (Param::GREEN, Attribute::Green),
    (Param::BLUE, Attribute::Blue),
    (Param::WHITE, Attribute::White),
    (Param::PAN, Attribute::Pan),
    (Param::TILT, Attribute::Tilt),
    (Param::CLIP, Attribute::Clip),
    (Param::CONTROL, Attribute::MediaControl),
    (Param::VOLUME, Attribute::Volume),
];

/// The colors the color picker sets.
pub const PICKER: [Param; 4] = [Param::RED, Param::GREEN, Param::BLUE, Param::WHITE];

fn shared_attribute(p: Param) -> Option<Attribute> {
    SHARED.iter().find(|(q, _)| *q == p).map(|(_, a)| *a)
}

/// The parameter a fixture's control is set through: a shared one, or
/// itself.
fn shown_as(i: &Info) -> Param {
    SHARED.iter().find(|(_, a)| *a == i.attribute).map_or(i.param, |(p, _)| *p)
}

impl Console {
    pub(in crate::ui) fn click_channel(&mut self, channel: u32, add: bool, cx: &mut Context<Self>) {
        selection::click(&mut self.selected, channel, add);
        cx.notify();
    }

    pub(in crate::ui) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.desk.show.patch.iter().map(|f| f.channel).collect();
        cx.notify();
    }

    pub(in crate::ui) fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
        } else {
            self.selected.clear();
        }
        cx.notify();
    }

    /// The controls `p` sets on `channel`: those doing its attribute (for
    /// a shared parameter) and any of that name.
    pub(in crate::ui) fn targets(&self, channel: u32, p: Param) -> Vec<Param> {
        let mut out = shared_attribute(p).map(|a| self.desk.show.with_attribute(channel, a)).unwrap_or_default();
        if self.desk.show.has(channel, p) && !out.contains(&p) {
            out.push(p);
        }
        out
    }

    /// Parameters of the selected channels, in console order: the shared
    /// ones, then the rest as their types list them.
    pub(in crate::ui) fn selected_params(&self) -> Vec<Param> {
        let mut shared: BTreeSet<Param> = BTreeSet::new();
        let mut rest: Vec<Param> = Vec::new();
        for f in self.selected.iter().filter_map(|c| self.desk.show.fixture(*c)) {
            for i in self.desk.show.params(f) {
                let p = shown_as(&i);
                if shared_attribute(p).is_some() {
                    shared.insert(p);
                } else if !rest.contains(&p) {
                    rest.push(p);
                }
            }
        }
        SHARED.iter().map(|(p, _)| *p).filter(|p| shared.contains(p)).chain(rest).collect()
    }

    /// How `p` behaves on the first selected channel that has it.
    pub(in crate::ui) fn info(&self, p: Param) -> Info {
        self.selected
            .iter()
            .find_map(|c| self.targets(*c, p).first().and_then(|t| self.desk.show.info(*c, *t)))
            .map(|i| Info { param: p, ..i })
            .unwrap_or_else(|| Info { param: p, ..Info::virtual_intensity() })
    }

    /// Set `param` by hand on every selected channel that has it.
    pub(in crate::ui) fn set_param(&mut self, param: Param, value: f32, cx: &mut Context<Self>) {
        self.program(param, value);
        self.desk.push_frame();
        cx.notify();
    }

    pub(super) fn program(&mut self, param: Param, value: f32) {
        let value = value.clamp(0.0, 1.0);
        let mut values = Look::new();
        for &c in &self.selected {
            for t in self.targets(c, param) {
                // Levels land on a whole step.
                let v = match self.desk.show.info(c, t) {
                    Some(i) if i.is_level() => (value * i.steps as f32).round() / i.steps as f32,
                    _ => value,
                };
                values.insert((c, t), v);
            }
        }
        self.put(values);
    }

    /// Set values: into the cue being edited blind, or the programmer.
    pub(super) fn put(&mut self, values: Look) {
        let Some(n) = self.blind_cue() else {
            self.desk.engine.programmer.extend(values);
            return;
        };
        let Some(at) = self.desk.show.cues.iter().position(|c| c.number == n) else { return };
        engine::write(&mut self.desk.show, at, &values);
        self.doc.edited();
        self.doc.keep(&self.desk.show);
    }

    /// Whether a channel makes color the picker can set: red, green and
    /// blue emitters, or cyan, magenta and yellow filters.
    pub(in crate::ui) fn has_color(&self, channel: u32) -> bool {
        [Attribute::Red, Attribute::Green, Attribute::Blue, Attribute::Cyan, Attribute::Magenta, Attribute::Yellow]
            .into_iter()
            .any(|a| !self.desk.show.with_attribute(channel, a).is_empty())
    }

    /// Set the selected channels to a color given as red, green and blue.
    /// A fixture with a white emitter makes the part the three share with
    /// it; one with color filters takes cyan, magenta and yellow.
    pub(in crate::ui) fn set_rgb(&mut self, rgb: [f32; 3], cx: &mut Context<Self>) {
        self.program_rgb(rgb);
        self.desk.push_frame();
        cx.notify();
    }

    pub(super) fn program_rgb(&mut self, rgb: [f32; 3]) {
        let mut look = Look::new();
        for &c in &self.selected {
            let with = |a: Attribute| self.desk.show.with_attribute(c, a);
            let emitters = [with(Attribute::Red), with(Attribute::Green), with(Attribute::Blue), with(Attribute::White)];
            let values: Vec<f32> = if emitters[3].is_empty() { rgb.to_vec() } else { color::rgb_to_rgbw(rgb).to_vec() };
            let mut set = |params: &[Param], v: f32| {
                for p in params {
                    look.insert((c, *p), v.clamp(0.0, 1.0));
                }
            };
            for (params, v) in emitters.iter().zip(values) {
                set(params, v);
            }
            if emitters[..3].iter().all(Vec::is_empty) {
                for (a, v) in [Attribute::Cyan, Attribute::Magenta, Attribute::Yellow].into_iter().zip(rgb) {
                    set(&with(a), 1.0 - v);
                }
            }
        }
        self.put(look);
    }

    /// The color the first selected color fixture makes, as red, green and
    /// blue.
    pub(in crate::ui) fn shown_rgb(&self) -> Option<[f32; 3]> {
        let c = self.selected.iter().copied().find(|c| self.has_color(*c))?;
        self.shown_rgb_of(c)
    }

    /// The color channel `c` makes, as red, green and blue.
    pub(in crate::ui) fn shown_rgb_of(&self, c: u32) -> Option<[f32; 3]> {
        self.shown_rgb_in(c, &self.look())
    }

    /// The color channel `c` makes in `look`, as red, green and blue.
    pub(in crate::ui) fn shown_rgb_in(&self, c: u32, look: &Look) -> Option<[f32; 3]> {
        if !self.has_color(c) {
            return None;
        }
        let get = |a: Attribute, home: f32| self.desk.show.with_attribute(c, a).first().map_or(home, |p| look.get(&(c, *p)).copied().unwrap_or(home));
        if self.desk.show.with_attribute(c, Attribute::Red).is_empty() && self.desk.show.with_attribute(c, Attribute::Blue).is_empty() {
            return Some([1.0 - get(Attribute::Cyan, 0.0), 1.0 - get(Attribute::Magenta, 0.0), 1.0 - get(Attribute::Yellow, 0.0)]);
        }
        let rgb = [get(Attribute::Red, 1.0), get(Attribute::Green, 1.0), get(Attribute::Blue, 1.0)];
        Some(if self.desk.show.with_attribute(c, Attribute::White).is_empty() { rgb } else { color::rgbw_to_rgb([rgb[0], rgb[1], rgb[2], get(Attribute::White, 1.0)]) })
    }

    /// The shown color as hue, saturation and brightness. Greys and black
    /// keep the picker's last hue.
    pub(in crate::ui) fn shown_hsv(&self) -> [f32; 3] {
        let [h, s, v] = color::rgb_to_hsv(self.shown_rgb().unwrap_or([1.0; 3]));
        [if s <= 0.001 || v <= 0.001 { self.hue } else { h }, s, v]
    }

    /// Set the selected channels' color from hue, saturation, brightness.
    pub(in crate::ui) fn set_hsv(&mut self, [h, s, v]: [f32; 3], cx: &mut Context<Self>) {
        self.hue = h.rem_euclid(360.0);
        self.set_rgb(color::hsv_to_rgb(self.hue, s.clamp(0.0, 1.0), v.clamp(0.0, 1.0)), cx);
    }

    /// The programmer's tab order: the values with a field showing.
    pub(in crate::ui) fn value_fields(&self) -> Vec<Param> {
        self.selected_params().into_iter().filter(|p| !PICKER.contains(p) || self.color_mode == ColorMode::Rgb).collect()
    }

    pub(in crate::ui) fn full(&mut self, _: &Full, _: &mut Window, cx: &mut Context<Self>) {
        self.set_param(Param::INTENSITY, 1.0, cx);
    }

    pub(in crate::ui) fn out(&mut self, _: &Out, _: &mut Window, cx: &mut Context<Self>) {
        self.set_param(Param::INTENSITY, 0.0, cx);
    }

    /// Set the selected channels' color: red, green, blue and white.
    pub(in crate::ui) fn set_color(&mut self, rgbw: [f32; 4], cx: &mut Context<Self>) {
        for (param, v) in PICKER.into_iter().zip(rgbw) {
            self.set_param(param, v, cx);
        }
    }

    /// The value of `param` on the first selected channel that has it.
    pub(in crate::ui) fn shown_value(&self, param: Param) -> Option<f32> {
        let look = self.look();
        self.selected.iter().find_map(|c| self.targets(*c, param).first().and_then(|t| look.get(&(*c, *t)).copied()))
    }

    /// Whether `param` is set by hand on a selected channel.
    pub(in crate::ui) fn is_manual(&self, param: Param) -> bool {
        self.selected.iter().any(|c| self.targets(*c, param).iter().any(|t| self.desk.engine.programmer.contains_key(&(*c, *t))))
    }

    pub(in crate::ui) fn set_color_mode(&mut self, mode: ColorMode, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.color_mode = mode;
        cx.notify();
    }
}
