//! The fixture type editor's model: the type being made or changed and
//! every edit made to it, with no window. The console opens and closes it,
//! saves it through the desk (`Desk::retype`) and the library, and turns
//! clicks and typing into the calls here.

use airsplice_fixture::{Address, Attribute, Control, FixtureType, Midi, Mode, Protocol as Speaks, Range};

use super::EditorField;

/// A fixture type being made or changed.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeEditor {
    pub t: FixtureType,
    /// As it was, to carry cue values over when controls are renamed.
    pub original: Option<FixtureType>,
    /// The type it is a copy of, when made from a patched fixture: saving
    /// moves that type's fixtures onto it.
    pub replaces: Option<String>,
    /// The mode shown.
    pub mode: usize,
    /// The control whose ranges are open.
    pub open: Option<usize>,
}

/// A new control for `protocol`, after `controls`.
pub fn new_control(protocol: Speaks, controls: &[Control]) -> Control {
    let n = controls.len() + 1;
    let address = match protocol {
        Speaks::Dmx => {
            let next = controls.iter().filter_map(|c| match &c.address {
                Address::Dmx(ch) => ch.iter().max().copied(),
                _ => None,
            });
            Address::Dmx(vec![next.max().unwrap_or(0) + 1])
        }
        Speaks::Osc => Address::Osc { path: format!("/control/{n}"), min: 0.0, max: 1.0 },
        Speaks::Midi => Address::Midi(Midi::Cc((n as u8).min(127))),
        // Not made by hand (`Speaks::EDITABLE`).
        Speaks::Hue => Address::Hue(airsplice_fixture::hue::Hue::Brightness),
    };
    Control { name: format!("Control {n}"), attribute: Attribute::Other, address, default: 0, ranges: Vec::new(), other: Default::default() }
}

/// A mode's controls moved to `protocol`, each with an address in it,
/// keeping their names and what they do.
fn to_protocol(mode: &mut Mode, protocol: Speaks) {
    if mode.protocol == protocol {
        return;
    }
    mode.protocol = protocol;
    let mut done: Vec<Control> = Vec::new();
    for c in std::mem::take(&mut mode.controls) {
        let fresh = new_control(protocol, &done);
        done.push(Control { address: fresh.address, default: 0, ranges: Vec::new(), ..c });
    }
    mode.controls = done;
}

impl TypeEditor {
    /// Keep the mode shown one the type has.
    pub fn keep_mode_in_range(&mut self) {
        self.mode = self.mode.min(self.t.modes.len().saturating_sub(1));
    }

    pub fn add_mode(&mut self) {
        let protocol = self.t.modes.get(self.mode).map_or(Speaks::Dmx, |m| m.protocol);
        let n = self.t.modes.len() + 1;
        self.t.modes.push(Mode { name: format!("Mode {n}"), protocol, controls: vec![new_control(protocol, &[])], other: Default::default() });
        self.mode = self.t.modes.len() - 1;
        self.open = None;
    }

    pub fn remove_mode(&mut self) {
        if self.t.modes.len() > 1 {
            self.t.modes.remove(self.mode);
            self.open = None;
        }
    }

    pub fn set_protocol(&mut self, protocol: Speaks) {
        if let Some(m) = self.t.modes.get_mut(self.mode) {
            to_protocol(m, protocol);
        }
    }

    pub fn add_control(&mut self) {
        if let Some(m) = self.t.modes.get_mut(self.mode) {
            let c = new_control(m.protocol, &m.controls);
            m.controls.push(c);
        }
    }

    pub fn remove_control(&mut self, c: usize) {
        if let Some(m) = self.t.modes.get_mut(self.mode)
            && c < m.controls.len()
        {
            m.controls.remove(c);
            self.open = None;
        }
    }

    /// A DMX control on one, two or three channels from its first.
    pub fn set_bits(&mut self, c: usize, channels: usize) {
        let Some(control) = self.t.modes.get_mut(self.mode).and_then(|m| m.controls.get_mut(c)) else { return };
        let Address::Dmx(ch) = &control.address else { return };
        let first = ch.first().copied().unwrap_or(1);
        let old = control.steps();
        control.address = Address::Dmx((first..first + channels as u16).collect());
        // Defaults and ranges keep their place in the travel.
        let new = control.steps();
        let scale = |v: u32| ((v as f64 / old as f64) * new as f64).round() as u32;
        control.default = scale(control.default);
        for r in &mut control.ranges {
            r.from = scale(r.from);
            r.to = if r.to == old { new } else { scale(r.to + 1).saturating_sub(1).max(r.from) };
        }
    }

    pub fn set_midi_kind(&mut self, c: usize, kind: usize) {
        let Some(control) = self.t.modes.get_mut(self.mode).and_then(|m| m.controls.get_mut(c)) else { return };
        let n = match control.address {
            Address::Midi(Midi::Cc(n) | Midi::Note(n)) => n,
            _ => 0,
        };
        control.address = Address::Midi(match kind {
            0 => Midi::Cc(n),
            1 => Midi::Note(n),
            2 => Midi::Program,
            _ => Midi::Pitch,
        });
        control.default = control.default.min(control.steps());
        control.ranges.clear();
    }

    pub fn add_range(&mut self, c: usize) {
        if let Some(control) = self.t.modes.get_mut(self.mode).and_then(|m| m.controls.get_mut(c)) {
            let from = control.ranges.last().map_or(0, |r| (r.to + 1).min(control.steps()));
            control.ranges.push(Range { from, to: control.steps(), label: String::new(), other: Default::default() });
            self.open = Some(c);
        }
    }

    pub fn remove_range(&mut self, c: usize, r: usize) {
        if let Some(control) = self.t.modes.get_mut(self.mode).and_then(|m| m.controls.get_mut(c))
            && r < control.ranges.len()
        {
            control.ranges.remove(r);
        }
    }

    pub fn set_attribute(&mut self, c: usize, a: Attribute) {
        if let Some(control) = self.t.modes.get_mut(self.mode).and_then(|m| m.controls.get_mut(c)) {
            control.attribute = a;
        }
    }

    /// What an editor field holds.
    pub fn text(&self, field: EditorField) -> String {
        let mode = self.t.modes.get(self.mode);
        let control = |c: usize| mode.and_then(|m| m.controls.get(c));
        match field {
            EditorField::Manufacturer => self.t.manufacturer.clone(),
            EditorField::Model => self.t.model.clone(),
            EditorField::ModeName => mode.map(|m| m.name.clone()).unwrap_or_default(),
            EditorField::ControlName(c) => control(c).map(|c| c.name.clone()).unwrap_or_default(),
            EditorField::ControlChannel(c) => control(c)
                .and_then(|c| match &c.address {
                    Address::Dmx(ch) => ch.first().map(u16::to_string),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::ControlDefault(c) => control(c)
                .map(|c| match c.address {
                    // An OSC default is in its own units.
                    Address::Osc { min, max, .. } => format!("{}", ((min + (max - min) * c.default_level() as f32) * 1000.0).round() / 1000.0),
                    _ => c.default.to_string(),
                })
                .unwrap_or_default(),
            EditorField::OscPath(c) => control(c)
                .and_then(|c| match &c.address {
                    Address::Osc { path, .. } => Some(path.clone()),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::OscMin(c) | EditorField::OscMax(c) => control(c)
                .and_then(|c| match c.address {
                    Address::Osc { min, max, .. } => Some(if matches!(field, EditorField::OscMin(_)) { min } else { max }.to_string()),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::MidiNumber(c) => control(c)
                .and_then(|c| match c.address {
                    Address::Midi(Midi::Cc(n) | Midi::Note(n)) => Some(n.to_string()),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::RangeFrom(c, r) => control(c).and_then(|c| c.ranges.get(r)).map(|r| r.from.to_string()).unwrap_or_default(),
            EditorField::RangeTo(c, r) => control(c).and_then(|c| c.ranges.get(r)).map(|r| r.to.to_string()).unwrap_or_default(),
            EditorField::RangeLabel(c, r) => control(c).and_then(|c| c.ranges.get(r)).map(|r| r.label.clone()).unwrap_or_default(),
        }
    }

    /// Apply what was typed into an editor field.
    pub fn apply(&mut self, field: EditorField, text: &str) -> Result<(), String> {
        let whole = |what: &str, max: u32| -> Result<u32, String> { text.parse::<u32>().ok().filter(|n| *n <= max).ok_or_else(|| format!("{what}: 0 to {max}")) };
        match field {
            EditorField::Manufacturer => self.t.manufacturer = text.into(),
            EditorField::Model => {
                if text.is_empty() {
                    return Err("a model name".into());
                }
                self.t.model = text.into();
            }
            _ => {
                let Some(mode) = self.t.modes.get_mut(self.mode) else { return Ok(()) };
                if field == EditorField::ModeName {
                    if text.is_empty() {
                        return Err("a mode name".into());
                    }
                    mode.name = text.into();
                    return Ok(());
                }
                let c = match field {
                    EditorField::ControlName(c)
                    | EditorField::ControlChannel(c)
                    | EditorField::ControlDefault(c)
                    | EditorField::OscPath(c)
                    | EditorField::OscMin(c)
                    | EditorField::OscMax(c)
                    | EditorField::MidiNumber(c)
                    | EditorField::RangeFrom(c, _)
                    | EditorField::RangeTo(c, _)
                    | EditorField::RangeLabel(c, _) => c,
                    _ => return Ok(()),
                };
                let Some(control) = mode.controls.get_mut(c) else { return Ok(()) };
                let steps = control.steps();
                match field {
                    EditorField::ControlName(_) => {
                        if text.is_empty() {
                            return Err("a control name".into());
                        }
                        control.name = text.into();
                    }
                    EditorField::ControlChannel(_) => {
                        let first = text.parse::<u16>().ok().filter(|n| (1..=512).contains(n)).ok_or("channel: 1 to 512")?;
                        if let Address::Dmx(ch) = &mut control.address {
                            let n = ch.len().max(1) as u16;
                            *ch = (first..first + n).collect();
                        }
                    }
                    EditorField::ControlDefault(_) => {
                        control.default = match control.address {
                            Address::Osc { min, max, .. } => {
                                let v: f32 = text.parse().ok().filter(|v: &f32| v.is_finite()).ok_or("a number")?;
                                if max == min { 0 } else { control.step(((v - min) / (max - min)) as f64) }
                            }
                            _ => whole("default", steps)?,
                        };
                    }
                    EditorField::OscPath(_) => {
                        if let Address::Osc { path, .. } = &mut control.address {
                            *path = if text.starts_with('/') { text.into() } else { format!("/{text}") };
                        }
                    }
                    EditorField::OscMin(_) | EditorField::OscMax(_) => {
                        let v: f32 = text.parse().ok().filter(|v: &f32| v.is_finite()).ok_or("a number")?;
                        if let Address::Osc { min, max, .. } = &mut control.address {
                            if matches!(field, EditorField::OscMin(_)) { *min = v } else { *max = v }
                        }
                    }
                    EditorField::MidiNumber(_) => {
                        let n = whole("number", 127)? as u8;
                        if let Address::Midi(Midi::Cc(x) | Midi::Note(x)) = &mut control.address {
                            *x = n;
                        }
                    }
                    EditorField::RangeFrom(_, r) | EditorField::RangeTo(_, r) | EditorField::RangeLabel(_, r) => {
                        let Some(range) = control.ranges.get_mut(r) else { return Ok(()) };
                        match field {
                            EditorField::RangeFrom(..) => range.from = whole("from", steps)?,
                            EditorField::RangeTo(..) => range.to = whole("to", steps)?,
                            _ => range.label = text.into(),
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(controls: Vec<Control>) -> TypeEditor {
        let t = FixtureType { key: "own/x".into(), manufacturer: String::new(), model: "X".into(), modes: vec![Mode { name: "M".into(), protocol: Speaks::Dmx, controls, other: Default::default() }], other: Default::default() };
        TypeEditor { t, original: None, replaces: None, mode: 0, open: None }
    }

    #[test]
    fn new_controls_and_protocol_changes() {
        let a = new_control(Speaks::Dmx, &[]);
        let b = new_control(Speaks::Dmx, &[Control::dmx("A", Attribute::Pan, vec![1, 2])]);
        assert_eq!((a.address, b.address), (Address::Dmx(vec![1]), Address::Dmx(vec![3])));
        let mut e = editor(vec![Control::dmx("Dim", Attribute::Intensity, vec![1])]);
        e.set_protocol(Speaks::Midi);
        let m = &e.t.modes[0];
        assert_eq!((m.controls[0].name.as_str(), m.controls[0].attribute), ("Dim", Attribute::Intensity), "keeps its name and what it does");
        assert_eq!(m.controls[0].address, Address::Midi(Midi::Cc(1)));
        assert!(m.problem().is_none());
        assert_eq!(super::super::mode_label(m), "M (MIDI)");
    }

    #[test]
    fn a_control_made_wider_keeps_its_default_and_ranges_in_place_in_its_travel() {
        let mut e = editor(vec![Control::dmx("Gobo", Attribute::Other, vec![5])]);
        e.add_range(0);
        e.apply(EditorField::RangeTo(0, 0), "127").unwrap();
        e.add_range(0);
        assert_eq!(e.open, Some(0), "the ranges are shown");
        assert_eq!((e.t.modes[0].controls[0].ranges[1].from, e.t.modes[0].controls[0].ranges[1].to), (128, 255), "the next range takes the rest");
        e.apply(EditorField::ControlDefault(0), "128").unwrap();
        e.set_bits(0, 2);
        let c = &e.t.modes[0].controls[0];
        assert_eq!(c.address, Address::Dmx(vec![5, 6]));
        assert_eq!(c.default, 32896);
        assert_eq!(c.ranges.iter().map(|r| (r.from, r.to)).collect::<Vec<_>>(), [(0, 32895), (32896, 65535)]);
    }

    #[test]
    fn typed_fields_are_checked_and_shown_back() {
        let mut e = editor(vec![Control::dmx("Dim", Attribute::Intensity, vec![1])]);
        assert_eq!(e.apply(EditorField::Model, ""), Err("a model name".into()));
        assert_eq!(e.apply(EditorField::ControlChannel(0), "600"), Err("channel: 1 to 512".into()));
        assert_eq!(e.apply(EditorField::ControlDefault(0), "256"), Err("default: 0 to 255".into()));
        e.apply(EditorField::ControlChannel(0), "9").unwrap();
        assert_eq!(e.text(EditorField::ControlChannel(0)), "9");
        e.add_control();
        e.set_protocol(Speaks::Osc);
        e.apply(EditorField::OscPath(1), "fog").unwrap();
        e.apply(EditorField::OscMax(1), "10").unwrap();
        e.apply(EditorField::ControlDefault(1), "5").unwrap();
        assert_eq!((e.text(EditorField::OscPath(1)), e.text(EditorField::ControlDefault(1))), ("/fog".to_string(), "5".to_string()), "an OSC default is in its own units");
        e.add_mode();
        assert_eq!((e.mode, e.t.modes[1].protocol), (1, Speaks::Osc), "a new mode speaks as the one shown");
        e.remove_mode();
        e.remove_mode();
        assert_eq!(e.t.modes.len(), 1, "the last mode stays");
        e.mode = 3;
        e.keep_mode_in_range();
        assert_eq!(e.mode, 0);
    }
}
