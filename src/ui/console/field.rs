//! Typed fields: which ones there are, and the text of the one being typed
//! in.

use crate::show::{Drives, Param};

/// The fixture editor's fields: the type's, the mode's, a control's (by
/// its place in the mode) and a range's (control, range).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum EditorField {
    Manufacturer,
    Model,
    ModeName,
    ControlName(usize),
    /// A DMX control's first channel.
    ControlChannel(usize),
    ControlDefault(usize),
    OscPath(usize),
    OscMin(usize),
    OscMax(usize),
    MidiNumber(usize),
    RangeFrom(usize, usize),
    RangeTo(usize, usize),
    RangeLabel(usize, usize),
}

/// Something that can be typed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    CueNumber,
    CueLabel,
    CueFade,
    CueFollow,
    CueOsc,
    CueMsc,
    FixtureName(u32),
    FixtureUniverse(u32),
    FixtureAddress(u32),
    FixtureHost(u32),
    FixturePort(u32),
    FixtureMidiChannel(u32),
    /// The library search in the patch.
    AddSearch,
    AddCount,
    AddChannel,
    AddUniverse,
    AddAddress,
    AddHost,
    AddPort,
    AddMidiChannel,
    DmxHost,
    /// The network interface broadcast and multicast go out of.
    DmxInterface,
    UsbUniverse,
    /// A field of the fixture type being edited.
    Editor(EditorField),
    OscHost,
    OscPort,
    MscDevice,
    /// The address of a Philips Hue bridge to pair.
    HueHost,
    /// The port OSC remote control is heard on.
    RemotePort,
    /// A value in the programmer, for the selected channels.
    Param(Param),
    /// The rate, size and spread of the selected channels' effect on
    /// their intensity, color or position.
    EffectRate(Drives),
    EffectSize(Drives),
    EffectSpread(Drives),
    /// The custom preset open in the timeline: its name, and the rate,
    /// size and spread it starts with.
    PresetName,
    PresetRate,
    PresetSize,
    PresetSpread,
    /// The point selected in the timeline: where in the cycle it is, and
    /// its value or its color.
    PointAt,
    PointValue,
    PointColor,
    /// The selected channels' color as hex, hue, saturation, brightness.
    Hex,
    Hue,
    Saturation,
    Brightness,
}

impl Field {
    pub fn id(self) -> gpui::SharedString {
        format!("field-{self:?}").into()
    }

    /// Says where something is on this computer's network, not in the show.
    pub fn is_local(self) -> bool {
        matches!(self, Field::HueHost | Field::RemotePort)
    }

    /// A number of the preset or the point in the timeline.
    pub fn is_timeline_number(self) -> bool {
        matches!(self, Field::PresetRate | Field::PresetSize | Field::PresetSpread | Field::PointAt | Field::PointValue | Field::PointColor)
    }

    /// Sets the programmer, not the show.
    pub fn is_programmer(self) -> bool {
        matches!(self, Field::Param(_) | Field::Hex | Field::Hue | Field::Saturation | Field::Brightness | Field::EffectRate(_) | Field::EffectSize(_) | Field::EffectSpread(_))
    }
}

/// A field being typed in: its text, edited at the end.
pub struct Editing {
    pub field: Field,
    pub text: String,
    /// The text is selected: the first key typed replaces it, as in any
    /// number box.
    pub fresh: bool,
}

/// What a key did to a field being typed in.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Typed {
    /// Enter: apply what was typed.
    Commit,
    /// Tab (Shift-Tab back): apply it, and move to the next field.
    Next { back: bool },
    /// Escape: leave the field as it was.
    Cancel,
    /// The text changed.
    Edited,
    /// Not a key for typing (an arrow, a function key): left to others.
    Ignored,
}

impl Editing {
    /// Start typing in `field`, which holds `text`. A programmer value
    /// starts selected, so typing replaces it, and so does a number in
    /// the timeline.
    pub fn new(field: Field, text: String) -> Self {
        Editing { field, text, fresh: field.is_programmer() || field.is_timeline_number() }
    }

    /// Start typing with `text` already typed, not selected.
    pub fn typed(field: Field, text: &str) -> Self {
        Editing { field, text: text.into(), fresh: false }
    }

    /// Apply a key: its name (`enter`, `backspace`, `a`) and the text it
    /// types, if any.
    pub fn key(&mut self, key: &str, shift: bool, typed: Option<&str>) -> Typed {
        match key {
            "enter" => Typed::Commit,
            "tab" => Typed::Next { back: shift },
            "escape" => Typed::Cancel,
            "backspace" => {
                if self.fresh {
                    self.text.clear();
                } else {
                    self.text.pop();
                }
                self.fresh = false;
                Typed::Edited
            }
            _ => match typed.filter(|c| !c.chars().any(char::is_control)) {
                Some(ch) => {
                    if self.fresh {
                        self.text.clear();
                    }
                    self.fresh = false;
                    self.text.push_str(ch);
                    Typed::Edited
                }
                None => Typed::Ignored,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn typing(e: &mut Editing, keys: &str) {
        for k in keys.chars() {
            e.key(&k.to_string(), false, Some(&k.to_string()));
        }
    }

    #[test]
    fn a_programmer_value_is_replaced_by_what_is_typed() {
        let mut e = Editing::new(Field::Param(Param::INTENSITY), "75".into());
        assert!(e.fresh);
        typing(&mut e, "40");
        assert_eq!(e.text, "40");
        // Backspace on a selected value clears it.
        let mut e = Editing::new(Field::Param(Param::PAN), "50".into());
        assert_eq!(e.key("backspace", false, None), Typed::Edited);
        assert_eq!(e.text, "");
    }

    #[test]
    fn other_fields_are_added_to_at_the_end() {
        let mut e = Editing::new(Field::CueLabel, "Night".into());
        assert!(!e.fresh);
        assert_eq!(e.key("space", false, Some(" ")), Typed::Edited);
        typing(&mut e, "2");
        assert_eq!(e.text, "Night 2");
        e.key("backspace", false, None);
        assert_eq!(e.text, "Night ");
    }

    #[test]
    fn enter_tab_and_escape_end_typing() {
        let mut e = Editing::typed(Field::Param(Param::INTENSITY), "5");
        assert_eq!(e.key("enter", false, None), Typed::Commit);
        assert_eq!(e.key("tab", true, None), Typed::Next { back: true });
        assert_eq!(e.key("escape", false, None), Typed::Cancel);
        assert_eq!(e.key("up", false, None), Typed::Ignored);
        assert_eq!(e.key("x", false, Some("\u{7f}")), Typed::Ignored, "control characters are not typed");
        assert_eq!(e.text, "5");
    }
}
