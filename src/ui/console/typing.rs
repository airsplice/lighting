//! Typed fields: what each shows, keys typed into one, and applying what was typed.

use super::*;

impl Console {
    /// The text a field holds when not being typed in.
    pub(in crate::ui) fn field_text(&self, field: Field) -> String {
        let cue = self.cue_selected.and_then(|n| self.show.cues.iter().find(|c| c.number == n));
        let fixture = |c: u32| self.show.fixture(c);
        let secs = |s: f64| {
            let t = format!("{s:.2}");
            t.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        match field {
            Field::CueNumber => cue.map(|c| c.number.to_string()).unwrap_or_default(),
            Field::CueLabel => cue.map(|c| c.label.clone()).unwrap_or_default(),
            Field::CueFade => cue.map(|c| secs(c.fade)).unwrap_or_default(),
            Field::CueFollow => cue.and_then(|c| c.follow).map(secs).unwrap_or_default(),
            Field::CueOsc => cue.map(|c| c.osc.clone()).unwrap_or_default(),
            Field::CueMsc => cue.map(|c| c.msc.clone()).unwrap_or_default(),
            Field::FixtureName(c) => fixture(c).map(|f| f.name.clone()).unwrap_or_default(),
            Field::FixtureUniverse(c) => fixture(c).map(|f| f.universe.to_string()).unwrap_or_default(),
            Field::FixtureAddress(c) => fixture(c).map(|f| f.address.to_string()).unwrap_or_default(),
            Field::AddCount => self.add.count.to_string(),
            Field::AddChannel => self.add.channel.to_string(),
            Field::AddUniverse => self.add.universe.to_string(),
            Field::AddAddress => self.add.address.to_string(),
            Field::DmxHost => self.show.output.dmx_host.clone(),
            Field::OscHost => self.show.output.osc_host.clone(),
            Field::OscPort => self.show.output.osc_port.to_string(),
            Field::MscDevice => self.show.output.msc_device.to_string(),
            Field::Param(p) => self.shown_value(p).map(|v| p.typed(v)).unwrap_or_default(),
            Field::Hex => self.shown_rgb().map(color::to_hex).unwrap_or_default(),
            Field::Hue => format!("{}", self.shown_hsv()[0].round() as u32 % 360),
            Field::Saturation => format!("{}", (self.shown_hsv()[1] * 100.0).round() as u32),
            Field::Brightness => format!("{}", (self.shown_hsv()[2] * 100.0).round() as u32),
        }
    }

    /// What a field shows: the typed text while typing in it.
    pub(in crate::ui) fn field_shown(&self, field: Field) -> (String, bool) {
        match &self.editing {
            Some(e) if e.field == field => (e.text.clone(), true),
            _ => (self.field_text(field), false),
        }
    }

    pub(in crate::ui) fn start_editing(&mut self, field: Field, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.editing = Some(Editing::new(field, self.field_text(field)));
        cx.notify();
    }

    /// Keys typed into the field being edited.
    pub(in crate::ui) fn editing_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if ks.modifiers.control || ks.modifiers.platform || ks.modifiers.alt {
            return;
        }
        let Some(editing) = self.editing.as_mut() else {
            // A number typed with channels selected is their intensity, as
            // on a desk's keypad: "5" "0" Enter sets 50%.
            let digit = ks.key_char.as_deref().filter(|c| c.len() == 1 && c.chars().all(|ch| ch.is_ascii_digit()));
            if let Some(d) = digit
                && self.view == View::Live
                && !self.settings_open
                && self.selected_params().contains(&Param::Intensity)
            {
                self.editing = Some(Editing::typed(Field::Param(Param::Intensity), d));
                cx.stop_propagation();
                cx.notify();
            }
            return;
        };
        match editing.key(&ks.key, ks.modifiers.shift, ks.key_char.as_deref()) {
            Typed::Commit => self.commit_editing(cx),
            Typed::Next { back } => {
                // Tab moves on through the programmer's values.
                let field = editing.field;
                self.commit_editing(cx);
                if let Field::Param(p) = field {
                    let fields = self.value_fields();
                    if let Some(i) = fields.iter().position(|q| *q == p) {
                        let next = if back { i.checked_sub(1) } else { Some(i + 1) };
                        if let Some(&q) = next.and_then(|n| fields.get(n)) {
                            self.start_editing(Field::Param(q), cx);
                        }
                    }
                }
            }
            Typed::Cancel => self.editing = None,
            Typed::Edited => {}
            Typed::Ignored => return,
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Apply what was typed; a value that does not fit is refused, with
    /// the reason in the status bar.
    pub(in crate::ui) fn commit_editing(&mut self, cx: &mut Context<Self>) {
        let Some(Editing { field, text, .. }) = self.editing.take() else { return };
        // Untouched: nothing to apply (and no rounding of what is there).
        if text == self.field_text(field) {
            if self.invalid == Some(field) {
                self.invalid = None;
            }
            cx.notify();
            return;
        }
        match self.apply_field(field, text.trim()) {
            Ok(()) => {
                if self.invalid == Some(field) {
                    self.invalid = None;
                }
                if field.is_programmer() {
                    self.push_frame();
                    cx.notify();
                } else {
                    self.changed(cx);
                }
            }
            Err(e) => {
                self.invalid = Some(field);
                self.set_notice(e, true);
                cx.notify();
            }
        }
    }

    pub(super) fn apply_field(&mut self, field: Field, text: &str) -> Result<(), String> {
        fn number<T: std::str::FromStr + PartialOrd + std::fmt::Display>(text: &str, what: &str, min: T, max: T) -> Result<T, String> {
            match text.parse::<T>() {
                Ok(v) if v >= min && v <= max => Ok(v),
                _ => Err(format!("{what}: {min} to {max}")),
            }
        }
        let seconds = |text: &str| -> Result<f64, String> {
            match text.trim_end_matches('s').trim().parse::<f64>() {
                Ok(v) if (0.0..=3600.0).contains(&v) => Ok(v),
                _ => Err("a time in seconds, 0 to 3600".into()),
            }
        };
        let cue_number = self.cue_selected;
        let cue = |show: &mut Show| cue_number.and_then(|n| show.cues.iter().position(|c| c.number == n));
        match field {
            Field::CueNumber => {
                let (Some(from), Some(to)) = (cue_number, CueNumber::parse(text)) else {
                    return Err(format!("not a cue number: {text}"));
                };
                self.engine.renumber(&mut self.show, from, to).map_err(|e| e.to_string())?;
                self.cue_selected = Some(to);
            }
            Field::CueLabel | Field::CueFade | Field::CueFollow | Field::CueOsc | Field::CueMsc => {
                let Some(ix) = cue(&mut self.show) else { return Ok(()) };
                match field {
                    Field::CueLabel => self.show.cues[ix].label = text.into(),
                    Field::CueFade => self.show.cues[ix].fade = seconds(text)?,
                    Field::CueFollow => self.show.cues[ix].follow = if text.is_empty() { None } else { Some(seconds(text)?) },
                    Field::CueOsc => {
                        crate::output::packets::parse_osc(text)?;
                        self.show.cues[ix].osc = text.into();
                    }
                    Field::CueMsc => {
                        if !text.is_empty() {
                            crate::output::packets::parse_msc(text, 0, 0)?;
                        }
                        self.show.cues[ix].msc = text.into();
                    }
                    _ => unreachable!(),
                }
            }
            Field::FixtureName(c) => {
                if let Some(f) = self.show.patch.iter_mut().find(|f| f.channel == c) {
                    f.name = text.into();
                }
            }
            Field::FixtureUniverse(c) | Field::FixtureAddress(c) => {
                let Some(f) = self.show.patch.iter_mut().find(|f| f.channel == c) else { return Ok(()) };
                if let Field::FixtureUniverse(_) = field {
                    f.universe = number(text, "universe", 1, 63999)?;
                } else {
                    let last = 513 - f.kind.footprint();
                    f.address = number(text, "address", 1, last)?;
                }
            }
            Field::AddCount => self.add.count = number(text, "count", 1, 512)?,
            Field::AddChannel => self.add.channel = number(text, "channel", 1, 99999)?,
            Field::AddUniverse => {
                self.add.universe = number(text, "universe", 1, 63999)?;
                self.add.address = self.show.next_address(self.add.universe, self.add.kind.footprint()).unwrap_or(1);
            }
            Field::AddAddress => self.add.address = number(text, "address", 1, 512)?,
            Field::DmxHost => {
                if !text.is_empty() {
                    crate::output::destination(self.show.output.protocol, text, 1)?;
                }
                self.show.output.dmx_host = text.into();
            }
            Field::OscHost => {
                if text.is_empty() {
                    return Err("an OSC host, such as 127.0.0.1".into());
                }
                self.show.output.osc_host = text.into();
            }
            Field::OscPort => self.show.output.osc_port = number(text, "port", 1, 65535)?,
            Field::MscDevice => {
                let d: u8 = number(text, "device ID", 0, 127)?;
                if (112..127).contains(&d) {
                    return Err("device ID: 0 to 111, or 127 for every device".into());
                }
                self.show.output.msc_device = d;
            }
            Field::Param(p) => {
                let v = p.parse_typed(text).ok_or_else(|| p.typed_range())?;
                self.program(p, v);
            }
            Field::Hex => {
                let rgb = color::parse_hex(text).ok_or("a hex color, such as #FF8000")?;
                self.program_rgb(rgb);
            }
            Field::Hue | Field::Saturation | Field::Brightness => {
                let [mut h, mut s, mut v] = self.shown_hsv();
                match field {
                    Field::Hue => h = number(text.trim_end_matches('°'), "hue", 0.0, 360.0)?,
                    Field::Saturation => s = number(text.trim_end_matches('%'), "saturation", 0.0, 100.0)? / 100.0,
                    _ => v = number(text.trim_end_matches('%'), "brightness", 0.0, 100.0)? / 100.0,
                }
                self.hue = h.rem_euclid(360.0);
                self.program_rgb(color::hsv_to_rgb(self.hue, s, v));
            }
        }
        Ok(())
    }
}
