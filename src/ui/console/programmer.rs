//! The programmer: selecting channels and setting their values, as the
//! user does it. Which controls a value reaches, and what it does to the
//! programmer or the cue edited blind, is the desk's (`desk::programmer`).

use super::*;

impl Console {
    pub(in crate::ui) fn click_channel(&mut self, channel: u32, add: bool, cx: &mut Context<Self>) {
        selection::click(&mut self.desk.as_mut(cx).selected, channel, add);
        cx.notify();
    }

    pub(in crate::ui) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).select_all();
    }

    pub(in crate::ui) fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
        } else if self.timeline.picker {
            self.timeline.picker = false;
        } else {
            self.desk.as_mut(cx).selected.clear();
        }
        cx.notify();
    }

    /// Set `param` by hand on every selected channel that has it.
    pub(in crate::ui) fn set_param(&mut self, param: Param, value: f32, cx: &mut Context<Self>) {
        self.program(param, value, cx);
        self.desk.as_mut(cx).push_frame();
    }

    /// Set the selected channels to a color given as red, green and blue.
    /// A fixture with a white emitter makes the part the three share with
    /// it; one with color filters takes cyan, magenta and yellow.
    pub(in crate::ui) fn set_rgb(&mut self, rgb: [f32; 3], cx: &mut Context<Self>) {
        self.program_rgb(rgb, cx);
        self.desk.as_mut(cx).push_frame();
    }

    /// The shown color as hue, saturation and brightness. Greys and black
    /// keep the picker's last hue.
    pub(in crate::ui) fn shown_hsv(&self, cx: &App) -> [f32; 3] {
        let [h, s, v] = color::rgb_to_hsv(self.desk.read(cx).shown_rgb().unwrap_or([1.0; 3]));
        [if s <= 0.001 || v <= 0.001 { self.hue } else { h }, s, v]
    }

    /// Set the selected channels' color from hue, saturation, brightness.
    pub(in crate::ui) fn set_hsv(&mut self, [h, s, v]: [f32; 3], cx: &mut Context<Self>) {
        self.hue = h.rem_euclid(360.0);
        self.set_rgb(color::hsv_to_rgb(self.hue, s.clamp(0.0, 1.0), v.clamp(0.0, 1.0)), cx);
    }

    /// The programmer's tab order: the values with a field showing.
    pub(in crate::ui) fn value_fields(&self, cx: &App) -> Vec<Param> {
        self.desk.read(cx).selected_params().into_iter().filter(|p| !PICKER.contains(p) || self.color_mode == ColorMode::Rgb).collect()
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

    pub(in crate::ui) fn set_color_mode(&mut self, mode: ColorMode, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.color_mode = mode;
        cx.notify();
    }


    /// Set `param` on the selected channels (`Desk::program`), keeping the
    /// show if that went into the cue edited blind.
    pub(super) fn program(&mut self, param: Param, value: f32, cx: &mut App) {
        if self.desk.as_mut(cx).program(param, value) {
            self.doc.edited();
            self.doc.keep(&self.desk.read(cx).show);
        }
    }

    /// Start `preset` on the selected channels, at once.
    pub(in crate::ui) fn start_effect(&mut self, preset: Preset, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let stored = self.desk.as_mut(cx).start_effect(preset);
        self.effects_set(stored, cx);
    }

    /// Stop the selected channels' effects: those on `drives`, or all.
    pub(in crate::ui) fn stop_effects(&mut self, drives: Option<Drives>, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let stored = self.desk.as_mut(cx).stop_effects(drives);
        self.effects_set(stored, cx);
    }

    /// Change the selected channels' effect on `drives` (`Desk::tune_effect`).
    pub(super) fn tune_effect(&mut self, drives: Drives, change: impl FnOnce(&mut Effect), cx: &mut App) {
        let stored = self.desk.as_mut(cx).tune_effect(drives, change);
        self.effects_set(stored, cx);
    }

    /// After effects were set: the show is kept if that went into the cue
    /// edited blind (`stored`), and the output has them.
    pub(super) fn effects_set(&mut self, stored: bool, cx: &mut App) {
        if stored {
            self.doc.edited();
            self.doc.keep(&self.desk.read(cx).show);
        }
        self.desk.as_mut(cx).push_frame();
    }

    /// Set the selected channels' color (`Desk::program_rgb`), keeping the
    /// show if that went into the cue edited blind.
    pub(super) fn program_rgb(&mut self, rgb: [f32; 3], cx: &mut App) {
        if self.desk.as_mut(cx).program_rgb(rgb) {
            self.doc.edited();
            self.doc.keep(&self.desk.read(cx).show);
        }
    }
}
