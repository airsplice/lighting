//! Lighting fixtures: what a kind of fixture takes (its type, with one or
//! more modes), and what its levels come to on the wire.
//!
//! A mode speaks one protocol. A DMX mode's controls are channels from the
//! fixture's start address, one to three of them (coarse first) for 8, 16
//! or 24 bit. An OSC mode's controls are addresses taking a float between
//! two values; a MIDI mode's are control changes, notes, program changes
//! or pitch bend on the fixture's channel. A Hue mode's are the parts of a
//! Philips Hue light's state ([`hue`]), sent through its bridge.
//!
//! Levels are fractions, 0 to 1, so a cue survives a control changing
//! resolution; a control turns one into its own steps (0 to 255 for an
//! 8-bit channel) when it is sent. Defaults and named ranges are in steps,
//! as a fixture's manual gives them.
//!
//! Types come from the Open Fixture Library ([`ofl`]), from GDTF files
//! ([`gdtf`]), or are made by hand. This crate has no UI and does no I/O
//! beyond reading what it is given.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

pub mod gdtf;
pub mod hue;
pub mod library;
pub mod ofl;
mod unzip;

/// A kind of fixture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FixtureType {
    /// Unique among types: `ofl/<manufacturer>/<fixture>` for the Open
    /// Fixture Library's, `gdtf/<file name>` for imported ones,
    /// `own/<n>` for those made by hand.
    pub key: String,
    pub manufacturer: String,
    pub model: String,
    pub modes: Vec<Mode>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Mode {
    pub name: String,
    pub protocol: Protocol,
    pub controls: Vec<Control>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Dmx,
    Osc,
    Midi,
    Hue,
}

impl Protocol {
    /// Those a type made by hand can speak: a Hue light's controls are
    /// always the same, so its type is the console's own.
    pub const EDITABLE: [Protocol; 3] = [Protocol::Dmx, Protocol::Osc, Protocol::Midi];

    pub fn label(self) -> &'static str {
        match self {
            Protocol::Dmx => "DMX",
            Protocol::Osc => "OSC",
            Protocol::Midi => "MIDI",
            Protocol::Hue => "Hue",
        }
    }
}

/// One thing a fixture can be told: its dimmer, its red, its pan.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Control {
    /// Unique in its mode.
    pub name: String,
    pub attribute: Attribute,
    #[serde(flatten)]
    pub address: Address,
    /// In steps.
    #[serde(default)]
    pub default: u32,
    /// What parts of its travel do, in steps ("Strobe slow to fast").
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub ranges: Vec<Range>,
}

/// Where a control is, in its mode's protocol.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Address {
    /// Channels from the start address (1 is the start address itself),
    /// coarse first: one for 8 bit, two for 16, three for 24.
    Dmx(Vec<u16>),
    /// A float argument from `min` (level 0) to `max` (level 1).
    Osc { path: String, min: f32, max: f32 },
    Midi(Midi),
    /// Part of a Philips Hue light's state.
    Hue(hue::Hue),
}

/// A MIDI message, on the fixture's channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Midi {
    /// Control change n, 0 to 127.
    Cc(u8),
    /// Note n on, at the level as its velocity (0 is note off).
    Note(u8),
    /// Program change to the level, 0 to 127.
    Program,
    /// Pitch bend, 0 to 16383.
    Pitch,
}

/// Part of a control's travel, in steps, both ends included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Range {
    pub from: u32,
    pub to: u32,
    pub label: String,
}

/// What a control does, for choosing how to show it and for finding the
/// same thing on different fixtures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
pub enum Attribute {
    Intensity,
    Red,
    Green,
    Blue,
    White,
    WarmWhite,
    Amber,
    Lime,
    Uv,
    Cyan,
    Magenta,
    Yellow,
    ColorTemperature,
    Hue,
    Saturation,
    ColorWheel,
    ColorMacro,
    Pan,
    Tilt,
    PanTiltSpeed,
    Zoom,
    Focus,
    Iris,
    Gobo,
    GoboRotation,
    Prism,
    PrismRotation,
    Frost,
    Shutter,
    Speed,
    Effect,
    EffectSpeed,
    Fog,
    Maintenance,
    /// A media server's clip (airsplice-player's playlist entry).
    Clip,
    /// A media server's play mode or transport.
    MediaControl,
    Volume,
    Other,
}

impl Attribute {
    pub const ALL: [Attribute; 38] = [
        Attribute::Intensity,
        Attribute::Red,
        Attribute::Green,
        Attribute::Blue,
        Attribute::White,
        Attribute::WarmWhite,
        Attribute::Amber,
        Attribute::Lime,
        Attribute::Uv,
        Attribute::Cyan,
        Attribute::Magenta,
        Attribute::Yellow,
        Attribute::ColorTemperature,
        Attribute::Hue,
        Attribute::Saturation,
        Attribute::ColorWheel,
        Attribute::ColorMacro,
        Attribute::Pan,
        Attribute::Tilt,
        Attribute::PanTiltSpeed,
        Attribute::Zoom,
        Attribute::Focus,
        Attribute::Iris,
        Attribute::Gobo,
        Attribute::GoboRotation,
        Attribute::Prism,
        Attribute::PrismRotation,
        Attribute::Frost,
        Attribute::Shutter,
        Attribute::Speed,
        Attribute::Effect,
        Attribute::EffectSpeed,
        Attribute::Fog,
        Attribute::Maintenance,
        Attribute::Clip,
        Attribute::MediaControl,
        Attribute::Volume,
        Attribute::Other,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Attribute::Intensity => "Intensity",
            Attribute::Red => "Red",
            Attribute::Green => "Green",
            Attribute::Blue => "Blue",
            Attribute::White => "White",
            Attribute::WarmWhite => "Warm white",
            Attribute::Amber => "Amber",
            Attribute::Lime => "Lime",
            Attribute::Uv => "UV",
            Attribute::Cyan => "Cyan",
            Attribute::Magenta => "Magenta",
            Attribute::Yellow => "Yellow",
            Attribute::ColorTemperature => "Colour temperature",
            Attribute::Hue => "Hue",
            Attribute::Saturation => "Saturation",
            Attribute::ColorWheel => "Colour wheel",
            Attribute::ColorMacro => "Colour macro",
            Attribute::Pan => "Pan",
            Attribute::Tilt => "Tilt",
            Attribute::PanTiltSpeed => "Pan/tilt speed",
            Attribute::Zoom => "Zoom",
            Attribute::Focus => "Focus",
            Attribute::Iris => "Iris",
            Attribute::Gobo => "Gobo",
            Attribute::GoboRotation => "Gobo rotation",
            Attribute::Prism => "Prism",
            Attribute::PrismRotation => "Prism rotation",
            Attribute::Frost => "Frost",
            Attribute::Shutter => "Shutter",
            Attribute::Speed => "Speed",
            Attribute::Effect => "Effect",
            Attribute::EffectSpeed => "Effect speed",
            Attribute::Fog => "Fog",
            Attribute::Maintenance => "Maintenance",
            Attribute::Clip => "Clip",
            Attribute::MediaControl => "Control",
            Attribute::Volume => "Volume",
            Attribute::Other => "Other",
        }
    }
}

impl Control {
    /// A DMX control on `channels`.
    pub fn dmx(name: &str, attribute: Attribute, channels: Vec<u16>) -> Self {
        Self { name: name.into(), attribute, address: Address::Dmx(channels), default: 0, ranges: Vec::new() }
    }

    /// Its highest step: 255 for an 8-bit channel, 65535 for 16 bit.
    pub fn steps(&self) -> u32 {
        match &self.address {
            Address::Dmx(channels) => match channels.len() {
                0 | 1 => 255,
                2 => 65_535,
                _ => 16_777_215,
            },
            Address::Osc { .. } => 65_535,
            Address::Midi(Midi::Pitch) => 16_383,
            Address::Midi(_) => 127,
            Address::Hue(hue::Hue::Temperature) => (hue::WARMEST - hue::COOLEST) as u32,
            Address::Hue(_) => 255,
        }
    }

    /// `level` (0 to 1) in its steps.
    pub fn step(&self, level: f64) -> u32 {
        (level.clamp(0.0, 1.0) * self.steps() as f64).round() as u32
    }

    /// `step` as a level, 0 to 1.
    pub fn level(&self, step: u32) -> f64 {
        step.min(self.steps()) as f64 / self.steps() as f64
    }

    pub fn default_level(&self) -> f64 {
        self.level(self.default)
    }

    /// The named range `step` is in.
    pub fn range_at(&self, step: u32) -> Option<&Range> {
        self.ranges.iter().find(|r| (r.from..=r.to).contains(&step))
    }

    /// The protocol its address is in.
    pub fn protocol(&self) -> Protocol {
        match self.address {
            Address::Dmx(_) => Protocol::Dmx,
            Address::Osc { .. } => Protocol::Osc,
            Address::Midi(_) => Protocol::Midi,
            Address::Hue(_) => Protocol::Hue,
        }
    }
}

impl Mode {
    /// How many DMX channels it takes from its start address (the highest
    /// one used); 0 off DMX.
    pub fn footprint(&self) -> u16 {
        self.controls
            .iter()
            .filter_map(|c| match &c.address {
                Address::Dmx(ch) => ch.iter().max().copied(),
                _ => None,
            })
            .max()
            .unwrap_or(0)
    }

    pub fn control(&self, name: &str) -> Option<&Control> {
        self.controls.iter().find(|c| c.name == name)
    }

    /// Why it cannot be used, if it cannot: what the editor shows.
    pub fn problem(&self) -> Option<String> {
        if self.name.trim().is_empty() {
            return Some("A mode has no name".into());
        }
        let mut names = BTreeSet::new();
        let mut channels = BTreeSet::new();
        let mut parts = BTreeSet::new();
        for c in &self.controls {
            if c.name.trim().is_empty() {
                return Some(format!("{}: a control has no name", self.name));
            }
            if !names.insert(c.name.as_str()) {
                return Some(format!("{}: two controls are called {}", self.name, c.name));
            }
            if c.protocol() != self.protocol {
                return Some(format!("{}: {} is not {}", self.name, c.name, self.protocol.label()));
            }
            match &c.address {
                Address::Dmx(ch) => {
                    if ch.is_empty() || ch.len() > 3 {
                        return Some(format!("{}: {} needs one to three channels", self.name, c.name));
                    }
                    for n in ch {
                        if !(1..=512).contains(n) {
                            return Some(format!("{}: {} uses channel {n}", self.name, c.name));
                        }
                        if !channels.insert(*n) {
                            return Some(format!("{}: channel {n} is used twice", self.name));
                        }
                    }
                }
                Address::Osc { path, min, max } => {
                    if !path.starts_with('/') {
                        return Some(format!("{}: {}'s address must start with /", self.name, c.name));
                    }
                    if !(min.is_finite() && max.is_finite()) {
                        return Some(format!("{}: {}'s range is not a number", self.name, c.name));
                    }
                }
                Address::Midi(Midi::Cc(n) | Midi::Note(n)) if *n > 127 => {
                    return Some(format!("{}: {} uses number {n}; MIDI goes to 127", self.name, c.name));
                }
                Address::Midi(_) => {}
                Address::Hue(part) => {
                    if !parts.insert(*part) {
                        return Some(format!("{}: {} sets what another control does", self.name, c.name));
                    }
                }
            }
            if c.default > c.steps() {
                return Some(format!("{}: {}'s default is past {}", self.name, c.name, c.steps()));
            }
            for r in &c.ranges {
                if r.from > r.to || r.to > c.steps() {
                    return Some(format!("{}: {}'s range {} to {} is outside 0 to {}", self.name, c.name, r.from, r.to, c.steps()));
                }
            }
        }
        None
    }
}

impl FixtureType {
    pub fn mode(&self, name: &str) -> Option<&Mode> {
        self.modes.iter().find(|m| m.name == name)
    }

    /// "Manufacturer Model".
    pub fn title(&self) -> String {
        if self.manufacturer.is_empty() { self.model.clone() } else { format!("{} {}", self.manufacturer, self.model) }
    }

    /// Why it cannot be used, if it cannot.
    pub fn problem(&self) -> Option<String> {
        if self.model.trim().is_empty() {
            return Some("No model name".into());
        }
        if self.modes.is_empty() {
            return Some("No modes".into());
        }
        let mut names = BTreeSet::new();
        for m in &self.modes {
            if !names.insert(m.name.as_str()) {
                return Some(format!("Two modes are called {}", m.name));
            }
            if let Some(p) = m.problem() {
                return Some(p);
            }
        }
        None
    }
}

/// Where a fixture is reached, when it is not on DMX: DMX fixtures are
/// patched at a universe and address by the tool using them.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Destination {
    /// Universe from 1, start address 1 to 512.
    Dmx { universe: u16, address: u16 },
    Osc { host: String, port: u16 },
    /// A MIDI output by name, channel 1 to 16.
    Midi { port: String, channel: u8 },
    /// A light by its id, on the Philips Hue bridge with this id.
    Hue { bridge: String, light: String },
}

/// What a fixture's levels come to on the wire.
#[derive(Debug, Default, PartialEq)]
pub struct Rendered {
    /// Slots set, by universe (from 1): (slot from 0, value).
    pub dmx: Vec<(u16, usize, u8)>,
    /// (host, port, address, value).
    pub osc: Vec<(String, u16, String, f32)>,
    /// (port, message bytes).
    pub midi: Vec<(String, Vec<u8>)>,
    /// (bridge, light, state).
    pub hue: Vec<(String, String, hue::State)>,
}

impl Mode {
    /// Its controls at the levels `level` gives (0 to 1), as sent to a
    /// fixture at `at`. Controls not in `at`'s protocol are left out.
    pub fn render(&self, at: &Destination, level: impl Fn(&Control) -> f64, out: &mut Rendered) {
        // A Hue light's controls make one state between them.
        let mut light = Vec::new();
        for c in &self.controls {
            let level = level(c).clamp(0.0, 1.0);
            let step = c.step(level);
            match (&c.address, at) {
                (Address::Dmx(channels), Destination::Dmx { universe, address }) => {
                    let n = channels.len();
                    for (i, ch) in channels.iter().enumerate() {
                        let slot = *address as usize + *ch as usize - 2;
                        if slot < 512 {
                            out.dmx.push((*universe, slot, (step >> (8 * (n - 1 - i))) as u8));
                        }
                    }
                }
                (Address::Osc { path, min, max }, Destination::Osc { host, port }) => {
                    // A float: the level as it is, not in steps.
                    out.osc.push((host.clone(), *port, path.clone(), *min + (*max - *min) * level as f32));
                }
                (Address::Midi(msg), Destination::Midi { port, channel }) => {
                    let ch = channel.saturating_sub(1).min(15);
                    let bytes = match msg {
                        Midi::Cc(n) => vec![0xb0 | ch, *n, step as u8],
                        Midi::Note(n) if step == 0 => vec![0x80 | ch, *n, 0],
                        Midi::Note(n) => vec![0x90 | ch, *n, step as u8],
                        Midi::Program => vec![0xc0 | ch, step as u8],
                        Midi::Pitch => vec![0xe0 | ch, (step & 0x7f) as u8, (step >> 7) as u8],
                    };
                    out.midi.push((port.clone(), bytes));
                }
                (Address::Hue(part), Destination::Hue { .. }) => light.push((*part, level)),
                _ => {}
            }
        }
        if let Destination::Hue { bridge, light: id } = at
            && !light.is_empty()
        {
            out.hue.push((bridge.clone(), id.clone(), hue::State::of(&light)));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn par() -> FixtureType {
        let mut strobe = Control::dmx("Strobe", Attribute::Shutter, vec![6]);
        strobe.ranges = vec![Range { from: 0, to: 9, label: "Open".into() }, Range { from: 10, to: 255, label: "Strobe slow to fast".into() }];
        FixtureType {
            key: "own/1".into(),
            manufacturer: "Acme".into(),
            model: "Par".into(),
            modes: vec![Mode {
                name: "6ch".into(),
                protocol: Protocol::Dmx,
                controls: vec![
                    Control::dmx("Dimmer", Attribute::Intensity, vec![1, 2]),
                    Control::dmx("Red", Attribute::Red, vec![3]),
                    Control::dmx("Green", Attribute::Green, vec![4]),
                    Control::dmx("Blue", Attribute::Blue, vec![5]),
                    strobe,
                ],
            }],
        }
    }

    #[test]
    fn levels_become_steps_coarse_first() {
        let t = par();
        let mode = &t.modes[0];
        assert_eq!(mode.footprint(), 6);
        let mut out = Rendered::default();
        let level = |c: &Control| match c.name.as_str() {
            "Dimmer" => 0.5,
            "Red" => 1.0,
            _ => 0.0,
        };
        mode.render(&Destination::Dmx { universe: 2, address: 10 }, level, &mut out);
        assert_eq!(&out.dmx[..3], &[(2, 9, 0x80), (2, 10, 0x00), (2, 11, 255)], "16-bit half is 32768, from slot 10");
        assert_eq!(mode.control("Strobe").unwrap().range_at(128).unwrap().label, "Strobe slow to fast");
        let mut off = Rendered::default();
        mode.render(&Destination::Osc { host: "h".into(), port: 1 }, level, &mut off);
        assert_eq!(off, Rendered::default(), "DMX controls are not sent over OSC");
    }

    #[test]
    fn osc_and_midi_controls() {
        let osc = Mode {
            name: "OSC".into(),
            protocol: Protocol::Osc,
            controls: vec![Control { name: "Output".into(), attribute: Attribute::Fog, address: Address::Osc { path: "/haze".into(), min: 0.0, max: 100.0 }, default: 0, ranges: vec![] }],
        };
        let midi = Mode {
            name: "MIDI".into(),
            protocol: Protocol::Midi,
            controls: vec![
                Control { name: "Fader".into(), attribute: Attribute::Intensity, address: Address::Midi(Midi::Cc(7)), default: 0, ranges: vec![] },
                Control { name: "Pad".into(), attribute: Attribute::Effect, address: Address::Midi(Midi::Note(60)), default: 0, ranges: vec![] },
            ],
        };
        assert_eq!((osc.problem(), midi.problem()), (None, None));
        let mut out = Rendered::default();
        osc.render(&Destination::Osc { host: "10.0.0.5".into(), port: 9000 }, |_| 0.25, &mut out);
        midi.render(&Destination::Midi { port: "IAC".into(), channel: 2 }, |c| if c.name == "Fader" { 1.0 } else { 0.0 }, &mut out);
        assert_eq!(out.osc, vec![("10.0.0.5".into(), 9000, "/haze".into(), 25.0)], "OSC levels are not rounded to steps");
        assert_eq!(out.midi, vec![("IAC".into(), vec![0xb1, 7, 127]), ("IAC".into(), vec![0x81, 60, 0])]);
    }

    #[test]
    fn modes_that_cannot_work_say_why() {
        let mut t = par();
        assert_eq!(t.problem(), None);
        t.modes[0].controls[1].address = Address::Dmx(vec![1]);
        assert_eq!(t.problem().as_deref(), Some("6ch: channel 1 is used twice"));
        t.modes[0].controls[1].address = Address::Dmx(vec![3]);
        t.modes[0].controls[4].ranges[1].to = 300;
        assert!(t.problem().unwrap().contains("outside 0 to 255"));
    }

    #[test]
    fn a_type_round_trips_through_json() {
        let t = par();
        let text = serde_json::to_string(&t).unwrap();
        assert!(text.contains(r#""dmx":[1,2]"#), "{text}");
        assert_eq!(serde_json::from_str::<FixtureType>(&text).unwrap(), t);
    }
}
