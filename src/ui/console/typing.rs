//! Typed fields: what each shows, keys typed into one, and applying what was typed.

use super::*;

impl Console {
    /// The text a field holds when not being typed in.
    pub(in crate::ui) fn field_text(&self, field: Field, cx: &App) -> String {
        let desk = self.desk.read(cx);
        let cue = desk.cue_selected.and_then(|n| desk.show.cues.iter().find(|c| c.number == n));
        let fixture = |c: u32| desk.show.fixture(c);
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
            Field::FixtureUniverse(c) => fixture(c).and_then(|f| f.dmx()).map(|(u, _)| u.to_string()).unwrap_or_default(),
            Field::FixtureAddress(c) => fixture(c).and_then(|f| f.dmx()).map(|(_, a)| a.to_string()).unwrap_or_default(),
            Field::FixtureHost(c) => fixture(c).and_then(|f| match &f.at {
                Destination::Osc { host, .. } => Some(host.clone()),
                _ => None,
            }).unwrap_or_default(),
            Field::FixturePort(c) => fixture(c).and_then(|f| match &f.at {
                Destination::Osc { port, .. } => Some(port.to_string()),
                _ => None,
            }).unwrap_or_default(),
            Field::FixtureMidiChannel(c) => fixture(c).and_then(|f| match &f.at {
                Destination::Midi { channel, .. } => Some(channel.to_string()),
                _ => None,
            }).unwrap_or_default(),
            Field::AddSearch => self.add.query.clone(),
            Field::AddHost => self.add.host.clone(),
            Field::AddPort => self.add.port.to_string(),
            Field::AddMidiChannel => self.add.midi_channel.to_string(),
            Field::UsbUniverse => desk.show.output.usb_universe.to_string(),
            Field::Editor(e) => self.editor_text(e),
            Field::AddCount => self.add.count.to_string(),
            Field::AddChannel => self.add.channel.to_string(),
            Field::AddUniverse => self.add.universe.to_string(),
            Field::AddAddress => self.add.address.to_string(),
            Field::DmxHost => desk.show.output.dmx_host.clone(),
            Field::DmxInterface => desk.show.output.dmx_interface.clone(),
            Field::OscHost => desk.show.output.osc_host.clone(),
            Field::OscPort => desk.show.output.osc_port.to_string(),
            Field::MscDevice => desk.show.output.msc_device.to_string(),
            Field::HueHost => self.bridges.host.clone(),
            Field::RemotePort => self.remote.settings.osc_port.to_string(),
            Field::Param(p) => desk.shown_value(p).map(|v| desk.info(p).typed(v)).unwrap_or_default(),
            Field::EffectRate(d) | Field::EffectSize(d) | Field::EffectSpread(d) => {
                // To two decimals, without the zeros at the end.
                let number = |v: f32| {
                    let t = format!("{v:.2}");
                    t.trim_end_matches('0').trim_end_matches('.').to_string()
                };
                let effect = desk.selected_effects().into_iter().find(|(run, _)| run.drives() == d).map(|(run, _)| run.effect);
                effect.map(|e| match field {
                    Field::EffectRate(_) => number(e.rate),
                    Field::EffectSize(_) => number(e.size * 100.0),
                    _ => number(e.spread),
                }).unwrap_or_default()
            }
            Field::PresetName | Field::PresetRate | Field::PresetSize | Field::PresetSpread | Field::PointAt | Field::PointValue | Field::PointColor => self.timeline_text(field, cx),
            Field::Hex => desk.shown_rgb().map(color::to_hex).unwrap_or_default(),
            Field::Hue => format!("{}", self.shown_hsv(cx)[0].round() as u32 % 360),
            Field::Saturation => format!("{}", (self.shown_hsv(cx)[1] * 100.0).round() as u32),
            Field::Brightness => format!("{}", (self.shown_hsv(cx)[2] * 100.0).round() as u32),
        }
    }

    /// What a field shows: the typed text while typing in it.
    pub(in crate::ui) fn field_shown(&self, field: Field, cx: &App) -> (String, bool) {
        match &self.editing {
            Some(e) if e.field == field => (e.text.clone(), true),
            _ => (self.field_text(field, cx), false),
        }
    }

    pub(in crate::ui) fn start_editing(&mut self, field: Field, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.editing = Some(Editing::new(field, self.field_text(field, cx)));
        cx.notify();
    }

    /// Keys typed into the field being edited.
    pub(in crate::ui) fn editing_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if ks.modifiers.control || ks.modifiers.platform || ks.modifiers.alt {
            return;
        }
        let Some(editing) = self.editing.as_mut() else {
            // Delete takes the point selected in the timeline off its track.
            if matches!(ks.key.as_str(), "backspace" | "delete") && self.view == View::Live && !self.settings_open && self.delete_point(cx) {
                cx.stop_propagation();
                cx.notify();
                return;
            }
            // A number typed with channels selected is their intensity, as
            // on a desk's keypad: "5" "0" Enter sets 50%.
            let digit = ks.key_char.as_deref().filter(|c| c.len() == 1 && c.chars().all(|ch| ch.is_ascii_digit()));
            if let Some(d) = digit
                && self.view == View::Live
                && !self.settings_open
                && self.desk.read(cx).selected_params().contains(&Param::INTENSITY)
            {
                self.editing = Some(Editing::typed(Field::Param(Param::INTENSITY), d));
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
                    let fields = self.value_fields(cx);
                    if let Some(i) = fields.iter().position(|q| *q == p) {
                        let next = if back { i.checked_sub(1) } else { Some(i + 1) };
                        if let Some(&q) = next.and_then(|n| fields.get(n)) {
                            self.start_editing(Field::Param(q), cx);
                        }
                    }
                }
            }
            Typed::Cancel => self.editing = None,
            Typed::Edited => {
                // The library is searched as the name is typed.
                if editing.field == Field::AddSearch {
                    let query = editing.text.clone();
                    self.search_library(&query);
                }
            }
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
        if text == self.field_text(field, cx) {
            if self.invalid == Some(field) {
                self.invalid = None;
            }
            cx.notify();
            return;
        }
        match self.apply_field(field, text.trim(), cx) {
            Ok(()) => {
                if self.invalid == Some(field) {
                    self.invalid = None;
                }
                if field.is_programmer() {
                    self.desk.as_mut(cx).push_frame();
                } else if field.is_local() {
                    cx.notify();
                } else {
                    self.changed(cx);
                }
            }
            Err(e) => {
                self.invalid = Some(field);
                self.desk.as_mut(cx).set_notice(e, true);
            }
        }
    }

    pub(super) fn apply_field(&mut self, field: Field, text: &str, cx: &mut App) -> Result<(), String> {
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
        let cue_number = self.desk.read(cx).cue_selected;
        let cue = |show: &mut Show| cue_number.and_then(|n| show.cues.iter().position(|c| c.number == n));
        match field {
            Field::CueNumber => {
                let (Some(_), Some(to)) = (cue_number, CueNumber::parse(text)) else {
                    return Err(format!("not a cue number: {text}"));
                };
                self.desk.as_mut(cx).renumber_open_cue(to)?;
            }
            Field::CueLabel | Field::CueFade | Field::CueFollow | Field::CueOsc | Field::CueMsc => {
                let Some(ix) = cue(&mut self.desk.as_mut(cx).show) else { return Ok(()) };
                match field {
                    Field::CueLabel => self.desk.as_mut(cx).show.cues[ix].label = text.into(),
                    Field::CueFade => self.desk.as_mut(cx).show.cues[ix].fade = seconds(text)?,
                    Field::CueFollow => self.desk.as_mut(cx).show.cues[ix].follow = if text.is_empty() { None } else { Some(seconds(text)?) },
                    Field::CueOsc => {
                        airsplice_remote::osc::parse_text(text)?;
                        self.desk.as_mut(cx).show.cues[ix].osc = text.into();
                    }
                    Field::CueMsc => {
                        if !text.is_empty() {
                            airsplice_remote::msc::parse(text, 0, 0)?;
                        }
                        self.desk.as_mut(cx).show.cues[ix].msc = text.into();
                    }
                    _ => unreachable!(),
                }
            }
            Field::FixtureName(c) => {
                if let Some(f) = self.desk.as_mut(cx).show.patch.iter_mut().find(|f| f.channel == c) {
                    f.name = text.into();
                }
            }
            Field::FixtureUniverse(c) | Field::FixtureAddress(c) | Field::FixtureHost(c) | Field::FixturePort(c) | Field::FixtureMidiChannel(c) => {
                let protocol = self.desk.read(cx).show.output.protocol;
                let footprint = self.desk.read(cx).show.fixture(c).map_or(1, |f| self.desk.read(cx).show.footprint(f)).max(1);
                let mut desk = self.desk.as_mut(cx);
                let Some(f) = desk.show.patch.iter_mut().find(|f| f.channel == c) else { return Ok(()) };
                match (&mut f.at, field) {
                    (Destination::Dmx { universe, .. }, Field::FixtureUniverse(_)) => *universe = number(text, "universe", 1, protocol.max_universe())?,
                    (Destination::Dmx { address, .. }, Field::FixtureAddress(_)) => *address = number(text, "address", 1, 513u16.saturating_sub(footprint).max(1))?,
                    (Destination::Osc { host, .. }, Field::FixtureHost(_)) => {
                        if text.is_empty() {
                            return Err("an OSC host, such as 127.0.0.1".into());
                        }
                        *host = text.into();
                    }
                    (Destination::Osc { port, .. }, Field::FixturePort(_)) => *port = number(text, "port", 1, 65535)?,
                    (Destination::Midi { channel, .. }, Field::FixtureMidiChannel(_)) => *channel = number(text, "MIDI channel", 1, 16)?,
                    _ => {}
                }
            }
            Field::AddSearch => {}
            Field::AddCount => self.add.count = number(text, "count", 1, 512)?,
            Field::AddChannel => self.add.channel = number(text, "channel", 1, 99999)?,
            Field::AddUniverse => {
                let universe = number(text, "universe", 1, self.desk.read(cx).show.output.protocol.max_universe())?;
                self.add.set_universe(universe, &self.desk.read(cx).show);
            }
            Field::AddAddress => self.add.address = number(text, "address", 1, 512)?,
            Field::AddHost => {
                if text.is_empty() {
                    return Err("an OSC host, such as 127.0.0.1".into());
                }
                self.add.host = text.into();
            }
            Field::AddPort => self.add.port = number(text, "port", 1, 65535)?,
            Field::AddMidiChannel => self.add.midi_channel = number(text, "MIDI channel", 1, 16)?,
            Field::UsbUniverse => self.desk.as_mut(cx).show.output.usb_universe = number(text, "universe", 1, crate::show::MAX_UNIVERSE)?,
            Field::Editor(e) => self.apply_editor_field(e, text)?,
            Field::DmxHost => {
                if !text.is_empty() {
                    crate::output::destination(self.desk.read(cx).show.output.protocol, text, 1)?;
                }
                self.desk.as_mut(cx).show.output.dmx_host = text.into();
            }
            // Any name: an interface not plugged in now may be at the show,
            // and the status bar says when it is not there.
            Field::DmxInterface => self.desk.as_mut(cx).show.output.dmx_interface = text.into(),
            Field::OscHost => {
                if text.is_empty() {
                    return Err("an OSC host, such as 127.0.0.1".into());
                }
                self.desk.as_mut(cx).show.output.osc_host = text.into();
            }
            Field::OscPort => self.desk.as_mut(cx).show.output.osc_port = number(text, "port", 1, 65535)?,
            Field::MscDevice => {
                let d: u8 = number(text, "device ID", 0, 127)?;
                if (112..127).contains(&d) {
                    return Err("device ID: 0 to 111, or 127 for every device".into());
                }
                self.desk.as_mut(cx).show.output.msc_device = d;
            }
            Field::HueHost => self.bridges.set_host(text)?,
            Field::RemotePort => {
                let port = number(text, "port", 1, 65535)?;
                self.set_remote_port(port, cx);
            }
            Field::Param(p) => {
                let info = self.desk.read(cx).info(p);
                let v = info.parse_typed(text).ok_or_else(|| info.typed_range())?;
                self.program(p, v, cx);
            }
            Field::EffectRate(d) => {
                // Cycles a second, or with an `s` the seconds one cycle takes.
                let t = text.to_ascii_lowercase();
                let cycles = t.strip_suffix("/s").or_else(|| t.strip_suffix("hz"));
                let seconds = if cycles.is_none() { t.strip_suffix('s') } else { None };
                let typed = cycles.or(seconds).unwrap_or(&t).trim().parse::<f32>().ok().filter(|v| v.is_finite());
                let rate = match seconds {
                    Some(_) => typed.filter(|s| *s > 0.0).map(|s| 1.0 / s),
                    None => typed,
                };
                let max = crate::show::effect::MAX_RATE;
                let rate = rate.filter(|r| (0.0..=max).contains(r)).ok_or_else(|| format!("Rate: cycles a second, 0 to {max}, or the seconds a cycle takes, as 4s"))?;
                self.tune_effect(d, |e| e.rate = rate, cx);
            }
            Field::EffectSize(d) => {
                let size = if text.eq_ignore_ascii_case("full") { 1.0 } else { number(text.trim_end_matches('%').trim(), "Size: a percentage", 0.0, 100.0)? / 100.0 };
                self.tune_effect(d, |e| e.size = size, cx);
            }
            Field::EffectSpread(d) => {
                let max = crate::show::effect::MAX_SPREAD;
                let spread = number(text, "Spread: waves across the fixtures", -max, max)?;
                self.tune_effect(d, |e| e.spread = spread, cx);
            }
            Field::PresetName | Field::PresetRate | Field::PresetSize | Field::PresetSpread | Field::PointAt | Field::PointValue | Field::PointColor => self.apply_timeline_field(field, text, cx)?,
            Field::Hex => {
                let rgb = color::parse_hex(text).ok_or("a hex color, such as #FF8000")?;
                self.program_rgb(rgb, cx);
            }
            Field::Hue | Field::Saturation | Field::Brightness => {
                let [mut h, mut s, mut v] = self.shown_hsv(cx);
                match field {
                    Field::Hue => h = number(text.trim_end_matches('°'), "hue", 0.0, 360.0)?,
                    Field::Saturation => s = number(text.trim_end_matches('%'), "saturation", 0.0, 100.0)? / 100.0,
                    _ => v = number(text.trim_end_matches('%'), "brightness", 0.0, 100.0)? / 100.0,
                }
                self.hue = h.rem_euclid(360.0);
                self.program_rgb(color::hsv_to_rgb(self.hue, s, v), cx);
            }
        }
        Ok(())
    }
}
