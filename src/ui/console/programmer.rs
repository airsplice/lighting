//! The programmer: selecting channels and setting their values, by hand or into the cue edited blind.

use super::*;

impl Console {
    pub(in crate::ui) fn click_channel(&mut self, channel: u32, add: bool, cx: &mut Context<Self>) {
        selection::click(&mut self.selected, channel, add);
        cx.notify();
    }

    pub(in crate::ui) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.show.patch.iter().map(|f| f.channel).collect();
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

    /// Parameters of the selected channels, in console order.
    pub(in crate::ui) fn selected_params(&self) -> Vec<Param> {
        let mut params: Vec<Param> =
            self.selected.iter().filter_map(|c| self.show.fixture(*c)).flat_map(|f| f.kind.params()).collect::<BTreeSet<_>>().into_iter().collect();
        params.sort_by_key(|p| Param::ALL.iter().position(|q| q == p));
        params
    }

    /// Set `param` by hand on every selected channel that has it.
    pub(in crate::ui) fn set_param(&mut self, param: Param, value: f32, cx: &mut Context<Self>) {
        self.program(param, value);
        self.push_frame();
        cx.notify();
    }

    pub(super) fn program(&mut self, param: Param, value: f32) {
        let value = value.clamp(0.0, 1.0);
        let value = if param.is_level() { (value * 255.0).round() / 255.0 } else { value };
        let values: Look = self
            .selected
            .iter()
            .copied()
            .filter(|c| self.show.fixture(*c).is_some_and(|f| f.kind.params().contains(&param)))
            .map(|c| ((c, param), value))
            .collect();
        self.put(values);
    }

    /// Set values: into the cue being edited blind, or the programmer.
    pub(super) fn put(&mut self, values: Look) {
        let Some(n) = self.blind_cue() else {
            self.engine.programmer.extend(values);
            return;
        };
        let Some(at) = self.show.cues.iter().position(|c| c.number == n) else { return };
        engine::write(&mut self.show, at, &values);
        self.doc.dirty = true;
        self.doc.keep(&self.show);
    }

    /// Set the selected channels to a color given as red, green and blue.
    /// An RGBW fixture makes the part the three share with its white.
    pub(in crate::ui) fn set_rgb(&mut self, rgb: [f32; 3], cx: &mut Context<Self>) {
        self.program_rgb(rgb);
        self.push_frame();
        cx.notify();
    }

    pub(super) fn program_rgb(&mut self, rgb: [f32; 3]) {
        let fixtures: Vec<(u32, bool)> = self
            .selected
            .iter()
            .filter_map(|c| self.show.fixture(*c))
            .filter(|f| f.kind.has_color())
            .map(|f| (f.channel, f.kind.params().contains(&Param::White)))
            .collect();
        let mut look = Look::new();
        for (channel, white) in fixtures {
            let values = if white { color::rgb_to_rgbw(rgb).to_vec() } else { rgb.to_vec() };
            for (param, v) in [Param::Red, Param::Green, Param::Blue, Param::White].into_iter().zip(values) {
                look.insert((channel, param), v.clamp(0.0, 1.0));
            }
        }
        self.put(look);
    }

    /// The color the first selected color fixture makes, as red, green and
    /// blue.
    pub(in crate::ui) fn shown_rgb(&self) -> Option<[f32; 3]> {
        let look = self.look();
        let f = self.selected.iter().filter_map(|c| self.show.fixture(*c)).find(|f| f.kind.has_color())?;
        let get = |p: Param| look.get(&(f.channel, p)).copied().unwrap_or(p.home());
        let rgb = [get(Param::Red), get(Param::Green), get(Param::Blue)];
        Some(if f.kind.params().contains(&Param::White) { color::rgbw_to_rgb([rgb[0], rgb[1], rgb[2], get(Param::White)]) } else { rgb })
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
        self.selected_params().into_iter().filter(|p| !p.is_color() || self.color_mode == ColorMode::Rgb).collect()
    }

    pub(in crate::ui) fn full(&mut self, _: &Full, _: &mut Window, cx: &mut Context<Self>) {
        self.set_param(Param::Intensity, 1.0, cx);
    }

    pub(in crate::ui) fn out(&mut self, _: &Out, _: &mut Window, cx: &mut Context<Self>) {
        self.set_param(Param::Intensity, 0.0, cx);
    }

    /// Set the selected channels' color: red, green, blue and white.
    pub(in crate::ui) fn set_color(&mut self, rgbw: [f32; 4], cx: &mut Context<Self>) {
        for (param, v) in [Param::Red, Param::Green, Param::Blue, Param::White].into_iter().zip(rgbw) {
            self.set_param(param, v, cx);
        }
    }

    /// The value of `param` on the first selected channel that has it.
    pub(in crate::ui) fn shown_value(&self, param: Param) -> Option<f32> {
        let look = self.look();
        self.selected.iter().find_map(|c| look.get(&(*c, param)).copied())
    }

    pub(in crate::ui) fn set_color_mode(&mut self, mode: ColorMode, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.color_mode = mode;
        cx.notify();
    }
}
