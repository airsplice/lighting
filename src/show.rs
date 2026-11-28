//! A show: the patch (which fixture each channel is, and where it listens),
//! the cue list, and where the output goes. Saved in `.airsplice` files,
//! the YAML documents AirSplice tools share, under `lighting`; a file can
//! hold airsplice-player's playlist too. Keys this version does not know
//! are kept when the file is written back.
//!
//! Channels are the numbers the designer works with, as on Eos and grandMA:
//! channel 11 is "Wash 1" wherever it is addressed. Universes count from 1,
//! as on desks: universe 1 is Art-Net 0 and sACN 1.

use std::collections::BTreeMap;
use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde::{Deserialize, Serialize};
use serde_norway::Mapping;

/// The file extension of a saved show: the AirSplice tools' shared one.
pub const EXTENSION: &str = airsplice_file::EXTENSION;
/// The show's section in an `.airsplice` file.
pub const SECTION: &str = "lighting";
/// The newest version of the `lighting` section this reads, and the one
/// it writes. It changes only when an existing key changes meaning or
/// shape; adding an optional key does not change it.
pub const SECTION_VERSION: u64 = 1;
/// Shows saved as JSON by the first version, which can still be opened.
pub const LEGACY_EXTENSION: &str = "airlight";

/// What a fixture can do. Every value is a fraction, 0 to 1.
// Names in files are snake_case, as in the rest of an .airsplice file; the
// aliases read shows kept by the first version.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Param {
    #[serde(alias = "Intensity")]
    Intensity,
    #[serde(alias = "Red")]
    Red,
    #[serde(alias = "Green")]
    Green,
    #[serde(alias = "Blue")]
    Blue,
    #[serde(alias = "White")]
    White,
    #[serde(alias = "Pan")]
    Pan,
    #[serde(alias = "Tilt")]
    Tilt,
    /// The AirSplice Player's playlist entry (1 to 255; 0 none).
    #[serde(alias = "Clip")]
    Clip,
    /// The AirSplice Player's play mode, in ranges.
    #[serde(alias = "Control")]
    Control,
    #[serde(alias = "Volume")]
    Volume,
}

impl Param {
    pub const ALL: [Param; 10] = [
        Param::Intensity,
        Param::Red,
        Param::Green,
        Param::Blue,
        Param::White,
        Param::Pan,
        Param::Tilt,
        Param::Clip,
        Param::Control,
        Param::Volume,
    ];

    pub fn label(self) -> &'static str {
        match self {
            Param::Intensity => "Intensity",
            Param::Red => "Red",
            Param::Green => "Green",
            Param::Blue => "Blue",
            Param::White => "White",
            Param::Pan => "Pan",
            Param::Tilt => "Tilt",
            Param::Clip => "Clip",
            Param::Control => "Control",
            Param::Volume => "Volume",
        }
    }

    /// Jumps to its new value at the start of a fade instead of fading: a
    /// clip number or a mode has no in-between, so desks snap them.
    pub fn snaps(self) -> bool {
        matches!(self, Param::Clip | Param::Control)
    }

    /// Shown and set as a DMX level (0 to 255) rather than a percentage.
    pub fn is_level(self) -> bool {
        matches!(self, Param::Clip | Param::Control)
    }

    pub fn is_color(self) -> bool {
        matches!(self, Param::Red | Param::Green | Param::Blue | Param::White)
    }

    /// The value with nothing set: dark, colors at full (so raising
    /// intensity gives white), movers pointing straight, full volume.
    pub fn home(self) -> f32 {
        match self {
            Param::Intensity | Param::Clip | Param::Control => 0.0,
            Param::Pan | Param::Tilt => 0.5,
            Param::Red | Param::Green | Param::Blue | Param::White | Param::Volume => 1.0,
        }
    }

    /// The value as typed into the programmer: "75" (percent, with a
    /// decimal when it has one, as a 16-bit pan can), or a level "92".
    pub fn typed(self, value: f32) -> String {
        if self.is_level() {
            return format!("{}", (value * 255.0).round() as u8);
        }
        let pct = value * 100.0;
        if (pct - pct.round()).abs() < 0.05 { format!("{}", pct.round() as u32) } else { format!("{pct:.1}") }
    }

    /// A typed value: a level 0 to 255, or a percentage 0 to 100 ("75",
    /// "75%", "33.5", "full").
    pub fn parse_typed(self, text: &str) -> Option<f32> {
        let t = text.trim().trim_end_matches('%').trim().to_ascii_lowercase();
        if !self.is_level() && (t == "full" || t == "fl") {
            return Some(1.0);
        }
        let n: f32 = t.parse().ok().filter(|n: &f32| n.is_finite())?;
        let max = if self.is_level() { 255.0 } else { 100.0 };
        (0.0..=max).contains(&n).then(|| if self.is_level() { n.round() / 255.0 } else { n / 100.0 })
    }

    /// What `parse_typed` takes, for the status bar.
    pub fn typed_range(self) -> String {
        if self.is_level() { format!("{}: a level, 0 to 255", self.label()) } else { format!("{}: a percentage, 0 to 100", self.label()) }
    }

    /// The value as the console shows it: "75%", or a level such as "3".
    pub fn format(self, value: f32) -> String {
        if self.is_level() { format!("{}", (value * 255.0).round() as u8) } else { format!("{}%", (value * 100.0).round() as u8) }
    }
}

/// One DMX channel of a fixture: the parameter it carries, and whether it
/// is the fine (low) byte of a 16-bit one.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Slot {
    pub param: Param,
    pub fine: bool,
}

const fn coarse(param: Param) -> Slot {
    Slot { param, fine: false }
}

const fn fine(param: Param) -> Slot {
    Slot { param, fine: true }
}

/// The fixture library.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FixtureKind {
    #[serde(alias = "Dimmer")]
    Dimmer,
    #[serde(alias = "Rgb")]
    Rgb,
    #[serde(alias = "RgbDimmer")]
    RgbDimmer,
    #[serde(alias = "Rgbw")]
    Rgbw,
    #[serde(alias = "MovingHead")]
    MovingHead,
    /// airsplice-player's DMX personality, with control, intensity and
    /// volume switched on and a one-channel clip select.
    #[serde(alias = "Player")]
    Player,
}

impl FixtureKind {
    pub const ALL: [FixtureKind; 6] =
        [FixtureKind::Dimmer, FixtureKind::Rgb, FixtureKind::RgbDimmer, FixtureKind::Rgbw, FixtureKind::MovingHead, FixtureKind::Player];

    pub fn label(self) -> &'static str {
        match self {
            FixtureKind::Dimmer => "Dimmer",
            FixtureKind::Rgb => "RGB LED",
            FixtureKind::RgbDimmer => "RGB LED with dimmer",
            FixtureKind::Rgbw => "RGBW LED",
            FixtureKind::MovingHead => "Moving head",
            FixtureKind::Player => "AirSplice Player",
        }
    }

    /// The name new fixtures of this kind get, before their number.
    pub fn default_name(self) -> &'static str {
        match self {
            FixtureKind::Dimmer => "Dimmer",
            FixtureKind::Rgb | FixtureKind::RgbDimmer | FixtureKind::Rgbw => "Wash",
            FixtureKind::MovingHead => "Spot",
            FixtureKind::Player => "Player",
        }
    }

    /// Its DMX channels in order from its address.
    pub fn slots(self) -> &'static [Slot] {
        use Param::*;
        const DIMMER: &[Slot] = &[coarse(Intensity)];
        const RGB: &[Slot] = &[coarse(Red), coarse(Green), coarse(Blue)];
        const RGB_DIMMER: &[Slot] = &[coarse(Intensity), coarse(Red), coarse(Green), coarse(Blue)];
        const RGBW: &[Slot] = &[coarse(Red), coarse(Green), coarse(Blue), coarse(White)];
        const MOVING_HEAD: &[Slot] = &[coarse(Pan), fine(Pan), coarse(Tilt), fine(Tilt), coarse(Intensity), coarse(Red), coarse(Green), coarse(Blue)];
        const PLAYER: &[Slot] = &[coarse(Clip), coarse(Control), coarse(Intensity), coarse(Volume)];
        match self {
            FixtureKind::Dimmer => DIMMER,
            FixtureKind::Rgb => RGB,
            FixtureKind::RgbDimmer => RGB_DIMMER,
            FixtureKind::Rgbw => RGBW,
            FixtureKind::MovingHead => MOVING_HEAD,
            FixtureKind::Player => PLAYER,
        }
    }

    pub fn footprint(self) -> u16 {
        self.slots().len() as u16
    }

    /// Intensity without a channel of its own: an LED with no dimmer
    /// channel is dimmed by scaling its colors, so it still has a fader.
    pub fn virtual_intensity(self) -> bool {
        !self.slots().iter().any(|s| s.param == Param::Intensity)
    }

    /// The parameters it can be set to, in the order the console shows them.
    pub fn params(self) -> Vec<Param> {
        Param::ALL
            .into_iter()
            .filter(|p| (*p == Param::Intensity && self.virtual_intensity()) || self.slots().iter().any(|s| s.param == *p))
            .collect()
    }

    /// What to know before patching one, if anything.
    pub fn note(self) -> Option<&'static str> {
        match self {
            FixtureKind::Player => Some("In the player's DMX settings, switch on Control, Intensity and Volume, with a one-channel clip select."),
            _ => None,
        }
    }

    pub fn has_color(self) -> bool {
        self.slots().iter().any(|s| s.param.is_color())
    }

    /// Named ranges of a parameter, from the fixture's manual: the console
    /// shows a button for each instead of a slider. Empty when a parameter
    /// is a plain level.
    pub fn ranges(self, param: Param) -> &'static [Range] {
        // airsplice-player's control channel.
        const PLAYER_CONTROL: &[Range] = &[
            Range { label: "Playlist", low: 0, high: 9 },
            Range { label: "Once, hold", low: 10, high: 49 },
            Range { label: "Loop", low: 50, high: 89 },
            Range { label: "Once, black", low: 90, high: 129 },
            Range { label: "Pause", low: 130, high: 169 },
            Range { label: "Stop", low: 170, high: 209 },
        ];
        match (self, param) {
            (FixtureKind::Player, Param::Control) => PLAYER_CONTROL,
            _ => &[],
        }
    }

    /// The named range a value falls in, if the parameter has ranges.
    pub fn range_of(self, param: Param, value: f32) -> Option<&'static Range> {
        let level = (value.clamp(0.0, 1.0) * 255.0).round() as u8;
        self.ranges(param).iter().find(|r| (r.low..=r.high).contains(&level))
    }
}

/// A span of DMX levels that does one thing, such as "Loop" on a media
/// player's control channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Range {
    pub label: &'static str,
    pub low: u8,
    pub high: u8,
}

impl Range {
    /// The value a button for the range sets: its middle, so it lands well
    /// inside the range on any receiver.
    pub fn value(&self) -> f32 {
        ((self.low as u16 + self.high as u16) / 2) as f32 / 255.0
    }
}

/// Whether `path` is a show saved as JSON by the first version.
pub fn is_legacy_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(LEGACY_EXTENSION))
}

/// A patched fixture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub channel: u32,
    pub name: String,
    pub kind: FixtureKind,
    /// From 1.
    pub universe: u16,
    /// 1 to 512.
    pub address: u16,
    /// Keys this version does not know, kept as they were.
    #[serde(flatten)]
    pub other: Mapping,
}

impl Fixture {
    /// The last address it uses.
    pub fn last_address(&self) -> u16 {
        self.address + self.kind.footprint() - 1
    }

    fn overlaps(&self, other: &Fixture) -> bool {
        self.universe == other.universe && self.address <= other.last_address() && other.address <= self.last_address()
    }
}

/// A cue number, such as 1, 2.5 or 10.25, kept in thousandths so it sorts
/// and compares exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CueNumber(u32);

/// Written as a number (`2`, `2.5`); read from a number or text, as the
/// first version wrote it.
impl Serialize for CueNumber {
    fn serialize<S: serde::Serializer>(&self, s: S) -> std::result::Result<S::Ok, S::Error> {
        if self.0.is_multiple_of(1000) { s.serialize_u32(self.0 / 1000) } else { s.serialize_f64(self.0 as f64 / 1000.0) }
    }
}

impl<'de> Deserialize<'de> for CueNumber {
    fn deserialize<D: serde::Deserializer<'de>>(d: D) -> std::result::Result<Self, D::Error> {
        struct Visitor;
        impl serde::de::Visitor<'_> for Visitor {
            type Value = CueNumber;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("a cue number, such as 2 or 2.5")
            }
            fn visit_str<E: serde::de::Error>(self, v: &str) -> std::result::Result<CueNumber, E> {
                CueNumber::parse(v).ok_or_else(|| E::custom(format!("not a cue number: {v}")))
            }
            fn visit_u64<E: serde::de::Error>(self, v: u64) -> std::result::Result<CueNumber, E> {
                self.visit_str(&v.to_string())
            }
            fn visit_i64<E: serde::de::Error>(self, v: i64) -> std::result::Result<CueNumber, E> {
                self.visit_str(&v.to_string())
            }
            fn visit_f64<E: serde::de::Error>(self, v: f64) -> std::result::Result<CueNumber, E> {
                self.visit_str(&v.to_string())
            }
        }
        d.deserialize_any(Visitor)
    }
}

impl CueNumber {
    pub fn whole(n: u32) -> Self {
        CueNumber(n * 1000)
    }

    /// The next whole number after this one.
    pub fn next_whole(self) -> Self {
        CueNumber((self.0 / 1000 + 1) * 1000)
    }

    /// A number between two cues, as desks pick for an inserted cue: the
    /// next whole number if there is room, else halfway.
    pub fn between(after: Option<CueNumber>, before: Option<CueNumber>) -> Option<CueNumber> {
        let low = after.map_or(0, |c| c.0);
        match before {
            None => Some(after.map_or(CueNumber::whole(1), CueNumber::next_whole)),
            Some(b) if (low / 1000 + 1) * 1000 < b.0 => Some(CueNumber((low / 1000 + 1) * 1000)),
            Some(b) if b.0 - low >= 2 => Some(CueNumber(low + (b.0 - low) / 2)),
            Some(_) => None,
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        let text = text.trim();
        let (whole, fraction) = text.split_once('.').unwrap_or((text, ""));
        if whole.is_empty() && fraction.is_empty() || fraction.len() > 3 {
            return None;
        }
        if !whole.bytes().chain(fraction.bytes()).all(|b| b.is_ascii_digit()) {
            return None;
        }
        let whole: u32 = if whole.is_empty() { 0 } else { whole.parse().ok()? };
        let thousandths: u32 = format!("{fraction:0<3}").parse().ok()?;
        let n = whole.checked_mul(1000)?.checked_add(thousandths)?;
        (n > 0).then_some(CueNumber(n))
    }
}

impl std::fmt::Display for CueNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (whole, part) = (self.0 / 1000, self.0 % 1000);
        if part == 0 {
            write!(f, "{whole}")
        } else {
            let part = format!("{part:03}");
            write!(f, "{whole}.{}", part.trim_end_matches('0'))
        }
    }
}

/// Numbers as an .airsplice file writes them: whole seconds as `3`, not
/// `3.0`, and levels as typed (`0.7`, not the `0.699999988` an f32 widens
/// to).
mod numbers {
    use serde::Serializer;
    use serde::ser::SerializeMap;

    use super::Moves;

    pub fn seconds<S: Serializer>(s: &f64, ser: S) -> Result<S::Ok, S::Error> {
        if s.fract() == 0.0 && *s >= 0.0 && *s < 1e15 { ser.serialize_u64(*s as u64) } else { ser.serialize_f64(*s) }
    }

    pub fn some_seconds<S: Serializer>(s: &Option<f64>, ser: S) -> Result<S::Ok, S::Error> {
        match s {
            Some(s) => seconds(s, ser),
            None => ser.serialize_none(),
        }
    }

    /// The shortest decimal that reads back as the same f32.
    pub fn level(v: f32) -> f64 {
        format!("{v}").parse().unwrap_or(v as f64)
    }

    struct Levels<'a>(&'a std::collections::BTreeMap<super::Param, f32>);

    impl serde::Serialize for Levels<'_> {
        fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
            let mut map = ser.serialize_map(Some(self.0.len()))?;
            for (param, v) in self.0 {
                let v = level(*v);
                if v.fract() == 0.0 { map.serialize_entry(param, &(v as u64))? } else { map.serialize_entry(param, &v)? }
            }
            map.end()
        }
    }

    pub fn moves<S: Serializer>(moves: &Moves, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(Some(moves.len()))?;
        for (channel, levels) in moves {
            map.serialize_entry(channel, &Levels(levels))?;
        }
        map.end()
    }
}

/// The values a cue changes, by channel and parameter. A cue holds only
/// what it changes; everything else tracks from the cues before it.
pub type Moves = BTreeMap<u32, BTreeMap<Param, f32>>;

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Cue {
    pub number: CueNumber,
    #[serde(skip_serializing_if = "String::is_empty")]
    pub label: String,
    /// Seconds to fade into it.
    #[serde(serialize_with = "numbers::seconds")]
    pub fade: f64,
    /// Seconds after it starts that the next cue goes by itself.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "numbers::some_seconds")]
    pub follow: Option<f64>,
    #[serde(skip_serializing_if = "Moves::is_empty", serialize_with = "numbers::moves")]
    pub moves: Moves,
    /// OSC messages sent when it goes, such as `/airsplice/clip/2`;
    /// several are separated by `;`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub osc: String,
    /// A MIDI Show Control command sent when it goes, such as `GO 2`.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub msc: String,
    /// Keys this version does not know, kept as they were.
    #[serde(flatten)]
    pub other: Mapping,
}

impl Default for Cue {
    fn default() -> Self {
        Cue {
            number: CueNumber::whole(1),
            label: String::new(),
            fade: DEFAULT_FADE,
            follow: None,
            moves: Moves::new(),
            osc: String::new(),
            msc: String::new(),
            other: Mapping::new(),
        }
    }
}

/// A new cue's fade, in seconds: the usual default on desks.
pub const DEFAULT_FADE: f64 = 3.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Protocol {
    #[serde(rename = "artnet", alias = "ArtNet")]
    ArtNet,
    #[serde(rename = "sacn", alias = "Sacn")]
    Sacn,
}

impl Protocol {
    pub fn label(self) -> &'static str {
        match self {
            Protocol::ArtNet => "Art-Net",
            Protocol::Sacn => "sACN",
        }
    }
}

/// MIDI Show Control command formats the console sends in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MscFormat {
    /// 0x01.
    #[serde(alias = "Lighting")]
    Lighting,
    /// 0x30.
    #[serde(alias = "Video")]
    Video,
    /// 0x7F: every receiver answers it.
    #[serde(alias = "All")]
    All,
}

impl MscFormat {
    pub const ALL: [MscFormat; 3] = [MscFormat::All, MscFormat::Lighting, MscFormat::Video];

    pub fn byte(self) -> u8 {
        match self {
            MscFormat::Lighting => 0x01,
            MscFormat::Video => 0x30,
            MscFormat::All => 0x7f,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            MscFormat::Lighting => "Lighting",
            MscFormat::Video => "Video",
            MscFormat::All => "All types",
        }
    }
}

/// Where the output goes.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct OutputSettings {
    pub protocol: Protocol,
    /// An IP address to send DMX to; empty sends Art-Net to every device
    /// on the network (broadcast) and sACN to each universe's multicast
    /// group, which is what nodes listen to out of the box.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dmx_host: String,
    pub osc_host: String,
    pub osc_port: u16,
    /// 0 to 111, or 127 for every device (the all-call).
    pub msc_device: u8,
    pub msc_format: MscFormat,
    /// Keys this version does not know, kept as they were.
    #[serde(flatten)]
    pub other: Mapping,
}

impl Default for OutputSettings {
    fn default() -> Self {
        // Defaults that reach airsplice-player on this computer as it comes.
        OutputSettings {
            protocol: Protocol::ArtNet,
            dmx_host: String::new(),
            osc_host: "127.0.0.1".into(),
            osc_port: 8000,
            msc_device: 127,
            msc_format: MscFormat::All,
            other: Mapping::new(),
        }
    }
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Show {
    pub output: OutputSettings,
    /// By channel number.
    pub patch: Vec<Fixture>,
    /// In cue number order.
    pub cues: Vec<Cue>,
    /// Keys this version does not know, kept as they were.
    #[serde(flatten)]
    pub other: Mapping,
}

impl Show {
    pub fn fixture(&self, channel: u32) -> Option<&Fixture> {
        self.patch.iter().find(|f| f.channel == channel)
    }

    /// Every channel and parameter, with its value when nothing is set.
    pub fn home(&self) -> BTreeMap<(u32, Param), f32> {
        self.patch.iter().flat_map(|f| f.kind.params().into_iter().map(move |p| ((f.channel, p), p.home()))).collect()
    }

    /// Channels whose addresses overlap another fixture's.
    pub fn conflicts(&self) -> Vec<u32> {
        let mut out: Vec<u32> = self
            .patch
            .iter()
            .filter(|a| self.patch.iter().any(|b| b.channel != a.channel && a.overlaps(b)))
            .map(|f| f.channel)
            .collect();
        out.sort_unstable();
        out
    }

    /// The first address in `universe` with room for `footprint` channels
    /// after everything patched there.
    pub fn next_address(&self, universe: u16, footprint: u16) -> Option<u16> {
        let after = self.patch.iter().filter(|f| f.universe == universe).map(|f| f.last_address() + 1).max().unwrap_or(1);
        (after + footprint - 1 <= 512).then_some(after)
    }

    /// The first channel after every one patched.
    pub fn next_channel(&self) -> u32 {
        self.patch.iter().map(|f| f.channel + 1).max().unwrap_or(1)
    }

    /// Patch `count` fixtures of `kind` from channel `channel` and
    /// `address`, each straight after the one before.
    pub fn add_fixtures(&mut self, kind: FixtureKind, count: u32, channel: u32, universe: u16, address: u16) -> Result<()> {
        if count == 0 {
            bail!("add at least one fixture");
        }
        if channel == 0 {
            bail!("channels start at 1");
        }
        if universe == 0 {
            bail!("universes start at 1");
        }
        let last = address as u32 + count * kind.footprint() as u32 - 1;
        if address == 0 || last > 512 {
            bail!("{count} × {} from address {address} does not fit in the universe (512)", kind.label());
        }
        if let Some(taken) = (channel..channel + count).find(|c| self.fixture(*c).is_some()) {
            bail!("channel {taken} is already patched");
        }
        let numbered = self.patch.iter().filter(|f| f.kind.default_name() == kind.default_name()).count() as u32;
        for i in 0..count {
            self.patch.push(Fixture {
                channel: channel + i,
                name: format!("{} {}", kind.default_name(), numbered + i + 1),
                kind,
                universe,
                address: address + (i * kind.footprint() as u32) as u16,
                other: Mapping::new(),
            });
        }
        self.patch.sort_by_key(|f| f.channel);
        Ok(())
    }

    /// Unpatch a channel, and forget what the cues hold for it.
    pub fn remove_fixture(&mut self, channel: u32) {
        self.patch.retain(|f| f.channel != channel);
        for cue in &mut self.cues {
            cue.moves.remove(&channel);
        }
    }

    /// Read the show in an `.airsplice` file (or a first-version JSON
    /// show).
    pub fn load(path: &Path) -> Result<Show> {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let mut show: Show = if is_legacy_file(path) {
            let bytes = std::fs::read(path).with_context(|| format!("reading {name}"))?;
            serde_json::from_slice(&bytes).with_context(|| format!("reading {name}"))?
        } else {
            let doc = airsplice_file::Document::read(path).with_context(|| name.clone())?;
            let mut section = match doc.other.get(SECTION) {
                Some(serde_norway::Value::Mapping(map)) => map.clone(),
                Some(serde_norway::Value::Null) => Mapping::new(),
                Some(_) => bail!("{name}: {SECTION}: expected a mapping"),
                None => bail!("{name} has no lighting show in it"),
            };
            // The version first: a newer show is reported as newer, not as
            // whatever its new shape fails on.
            airsplice_file::take_section_version(SECTION, &mut section, SECTION_VERSION).with_context(|| name.clone())?;
            serde_norway::from_value(serde_norway::Value::Mapping(section)).with_context(|| format!("{name}: {SECTION}"))?
        };
        show.patch.sort_by_key(|f| f.channel);
        show.cues.sort_by_key(|c| c.number);
        Ok(show)
    }

    /// Write atomically: a crash mid-write never leaves a truncated file.
    /// Write the show into the `.airsplice` file at `path`, atomically.
    /// Over an existing file, every other section (such as the player's
    /// playlist) stays as it was; a file that cannot be read is left alone
    /// rather than lose what is in it.
    pub fn save(&self, path: &Path) -> Result<()> {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let mut doc = match airsplice_file::Document::read(path) {
            Ok(doc) => doc,
            Err(airsplice_file::Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => airsplice_file::Document::default(),
            Err(e) => bail!("{name} is not readable as an airsplice file ({e}), so it was left alone"),
        };
        let serde_norway::Value::Mapping(section) = serde_norway::to_value(self).with_context(|| name.clone())? else {
            bail!("{name}: the show is not a mapping");
        };
        doc.other.insert(SECTION.into(), airsplice_file::with_section_version(SECTION_VERSION, section).into());
        doc.write(path).with_context(|| name.clone())?;
        Ok(())
    }

    /// A small rig and three cues to try the console with. The rig starts
    /// at address 101, clear of airsplice-player's own default (1), and
    /// the cues send it OSC.
    pub fn demo() -> Show {
        let mut show = Show::default();
        show.add_fixtures(FixtureKind::Dimmer, 6, 1, 1, 101).expect("fits");
        for (i, name) in ["Front L", "Front C", "Front R", "Back L", "Back C", "Back R"].iter().enumerate() {
            show.patch[i].name = (*name).into();
        }
        show.add_fixtures(FixtureKind::Rgbw, 4, 11, 1, 121).expect("fits");
        show.add_fixtures(FixtureKind::MovingHead, 2, 21, 1, 141).expect("fits");
        let set = |moves: &mut Moves, channels: &[u32], values: &[(Param, f32)]| {
            for c in channels {
                moves.entry(*c).or_default().extend(values.iter().copied());
            }
        };
        let mut warm = Moves::new();
        set(&mut warm, &[1, 2, 3], &[(Param::Intensity, 0.7)]);
        set(&mut warm, &[11, 12, 13, 14], &[(Param::Intensity, 0.5), (Param::Red, 1.0), (Param::Green, 0.55), (Param::Blue, 0.1), (Param::White, 0.2)]);
        let mut night = Moves::new();
        set(&mut night, &[1, 2, 3], &[(Param::Intensity, 0.2)]);
        set(&mut night, &[4, 5, 6], &[(Param::Intensity, 0.6)]);
        set(&mut night, &[11, 12, 13, 14], &[(Param::Red, 0.15), (Param::Green, 0.25), (Param::Blue, 1.0), (Param::White, 0.0)]);
        set(&mut night, &[21, 22], &[(Param::Intensity, 0.8), (Param::Pan, 0.35), (Param::Tilt, 0.6)]);
        let mut out = Moves::new();
        set(&mut out, &[1, 2, 3, 4, 5, 6, 11, 12, 13, 14, 21, 22], &[(Param::Intensity, 0.0)]);
        show.cues = vec![
            Cue { number: CueNumber::whole(1), label: "Warm open".into(), moves: warm, osc: "/airsplice/clip/1".into(), ..Cue::default() },
            Cue { number: CueNumber::whole(2), label: "Night".into(), fade: 5.0, moves: night, osc: "/airsplice/clip/2".into(), ..Cue::default() },
            Cue { number: CueNumber::whole(3), label: "Blackout".into(), moves: out, osc: "/airsplice/stop".into(), ..Cue::default() },
        ];
        show
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn values_are_typed_as_percentages_or_levels() {
        assert_eq!(Param::Intensity.parse_typed("50"), Some(0.5));
        assert_eq!(Param::Intensity.parse_typed(" 75% "), Some(0.75));
        assert_eq!(Param::Intensity.parse_typed("Full"), Some(1.0));
        assert_eq!(Param::Pan.parse_typed("33.5"), Some(0.335));
        assert_eq!(Param::Intensity.parse_typed("101"), None);
        assert_eq!(Param::Intensity.parse_typed("-1"), None);
        assert_eq!(Param::Intensity.parse_typed("NaN"), None);
        assert_eq!(Param::Clip.parse_typed("9"), Some(9.0 / 255.0));
        assert_eq!(Param::Clip.parse_typed("256"), None);
        assert_eq!(Param::Clip.parse_typed("full"), None, "a clip number is not a level of light");
        assert_eq!(Param::Pan.typed(0.335), "33.5");
        assert_eq!(Param::Intensity.typed(0.5), "50");
        assert_eq!(Param::Control.typed(92.0 / 255.0), "92");
    }

    #[test]
    fn the_player_control_buttons_land_inside_the_players_ranges() {
        let ranges = FixtureKind::Player.ranges(Param::Control);
        // airsplice-player's control ranges, as its settings list them.
        let player = [(0, 9), (10, 49), (50, 89), (90, 129), (130, 169), (170, 209)];
        assert_eq!(ranges.iter().map(|r| (r.low, r.high)).collect::<Vec<_>>(), player);
        for r in ranges {
            let level = (r.value() * 255.0).round() as u8;
            assert!((r.low..=r.high).contains(&level), "{}: {level}", r.label);
            assert_eq!(FixtureKind::Player.range_of(Param::Control, r.value()), Some(r));
        }
        assert_eq!(FixtureKind::Player.range_of(Param::Control, 1.0), None, "reserved");
        assert!(FixtureKind::Player.ranges(Param::Clip).is_empty());
    }

    #[test]
    fn cue_numbers_read_sort_and_print_as_typed() {
        let n = |s| CueNumber::parse(s).unwrap();
        assert_eq!(n("2.5").to_string(), "2.5");
        assert_eq!(n("10.250").to_string(), "10.25");
        assert_eq!(n(".5").to_string(), "0.5");
        assert_eq!(n("3.").to_string(), "3");
        assert!(n("2.5") < n("10"));
        for bad in ["", "0", "1.2345", "a", "-1", "1.2.3", "."] {
            assert_eq!(CueNumber::parse(bad), None, "{bad:?}");
        }
        assert_eq!(CueNumber::between(Some(n("1")), Some(n("2"))), Some(n("1.5")));
        assert_eq!(CueNumber::between(Some(n("1")), Some(n("5"))), Some(n("2")));
        assert_eq!(CueNumber::between(Some(n("2.5")), None), Some(n("3")));
        assert_eq!(CueNumber::between(None, Some(n("1"))), Some(n("0.5")));
        assert_eq!(CueNumber::between(None, None), Some(n("1")));
        assert_eq!(CueNumber::between(Some(n("1.001")), Some(n("1.002"))), None, "no room");
    }

    #[test]
    fn fixtures_have_the_channels_and_parameters_of_their_kind() {
        assert_eq!(FixtureKind::MovingHead.footprint(), 8);
        assert_eq!(FixtureKind::Rgb.params(), vec![Param::Intensity, Param::Red, Param::Green, Param::Blue]);
        assert!(FixtureKind::Rgbw.virtual_intensity());
        assert!(!FixtureKind::RgbDimmer.virtual_intensity());
        assert_eq!(FixtureKind::Player.params(), vec![Param::Intensity, Param::Clip, Param::Control, Param::Volume]);
        assert_eq!(FixtureKind::Dimmer.params(), vec![Param::Intensity]);
    }

    #[test]
    fn fixtures_are_added_one_after_another_and_conflicts_found() {
        let mut show = Show::default();
        show.add_fixtures(FixtureKind::Rgbw, 3, 11, 1, 10).unwrap();
        let at: Vec<_> = show.patch.iter().map(|f| (f.channel, f.name.as_str(), f.address)).collect();
        assert_eq!(at, [(11, "Wash 1", 10), (12, "Wash 2", 14), (13, "Wash 3", 18)]);
        assert_eq!(show.next_address(1, 1), Some(22));
        assert_eq!(show.next_address(2, 1), Some(1));
        assert_eq!(show.next_channel(), 14);
        assert!(show.add_fixtures(FixtureKind::Dimmer, 2, 12, 1, 100).unwrap_err().to_string().contains("channel 12"));
        assert!(show.add_fixtures(FixtureKind::MovingHead, 2, 1, 1, 500).is_err(), "past 512");
        assert!(show.conflicts().is_empty());
        show.add_fixtures(FixtureKind::Dimmer, 1, 1, 1, 15).unwrap();
        assert_eq!(show.conflicts(), vec![1, 12]);
        show.add_fixtures(FixtureKind::Dimmer, 1, 2, 2, 15).unwrap();
        assert_eq!(show.conflicts(), vec![1, 12], "another universe");
    }

    #[test]
    fn a_show_saves_and_loads_as_it_was() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-show-{}", std::process::id()));
        let path = dir.join("demo.airsplice");
        let show = Show::demo();
        show.save(&path).unwrap();
        assert_eq!(Show::load(&path).unwrap(), show);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("version: 1\nlighting:\n  version: 1\n  output:\n"), "an .airsplice file with a versioned lighting section:\n{text}");
        assert!(text.contains("  - number: 1\n"), "cue numbers as numbers");
        assert!(text.contains("kind: moving_head") && text.contains("protocol: artnet"), "names as the rest of the file writes them");
        assert!(text.contains("    fade: 5\n") && text.contains("intensity: 0.7\n") && text.contains("red: 1\n"), "numbers as typed:\n{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_show_shares_its_file_with_the_players_playlist() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-shared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("show.airsplice");
        // The player's playlist, and keys from a later version of this one.
        std::fs::write(
            &path,
            "version: 1\nplayer:\n  playlist:\n    entries:\n    - intro.mp4\nlighting:\n  cues:\n  - number: 1.5\n    fade: 2\n    color_time: 4\n  palettes: [warm]\n",
        )
        .unwrap();
        let mut show = Show::load(&path).unwrap();
        assert_eq!((show.cues[0].number.to_string(), show.cues[0].fade), ("1.5".into(), 2.0));
        show.cues[0].label = "Open".into();
        show.save(&path).unwrap();
        let doc = airsplice_file::Document::read(&path).unwrap();
        assert_eq!(doc.player.unwrap().playlist.unwrap().entries[0].path, std::path::PathBuf::from("intro.mp4"), "the playlist stays");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("color_time: 4") && text.contains("palettes:"), "what this version does not know stays:\n{text}");
        assert_eq!(Show::load(&path).unwrap().cues[0].label, "Open");
        // Both sections carry their versions.
        assert!(text.contains("player:\n  version: 1\n") && text.contains("lighting:\n  version: 1\n"), "{text}");
        // A show from a newer version is refused, not misread.
        std::fs::write(&path, "version: 1\nlighting:\n  version: 2\n  cues: something new\n").unwrap();
        assert_eq!(
            format!("{:#}", Show::load(&path).unwrap_err()),
            "show.airsplice: lighting: written for version 2 of this section; this reads up to 1"
        );
        // A playlist alone has no show; a file that is not one is left alone.
        std::fs::write(&path, "version: 1\nplayer: {}\n").unwrap();
        assert_eq!(Show::load(&path).unwrap_err().to_string(), "show.airsplice has no lighting show in it");
        std::fs::write(&path, "not: [an, airsplice file").unwrap();
        assert!(show.save(&path).unwrap_err().to_string().contains("so it was left alone"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not: [an, airsplice file");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_readme_example_is_a_show() {
        let readme = include_str!("../README.md");
        let start = readme.find("```yaml\n").unwrap() + 8;
        let end = start + readme[start..].find("```").unwrap();
        let doc = airsplice_file::Document::from_yaml(&readme[start..end]).unwrap();
        let show: Show = serde_norway::from_value(doc.other[SECTION].clone()).unwrap();
        assert_eq!(show.patch[0].kind, FixtureKind::MovingHead);
        assert_eq!((show.cues[0].number.to_string(), show.cues[0].follow), ("2.5".into(), Some(2.0)));
        assert_eq!(show.cues[0].moves[&21][&Param::Pan], 0.35);
    }

    #[test]
    fn a_show_from_the_first_version_still_opens() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.airlight");
        std::fs::write(
            &path,
            r#"{"patch":[{"channel":1,"name":"Spot","kind":"MovingHead","universe":1,"address":1}],"cues":[{"number":"2.5","moves":{"1":{"Intensity":0.5}}}],"output":{"protocol":"Sacn","msc_format":"All"}}"#,
        )
        .unwrap();
        let show = Show::load(&path).unwrap();
        assert_eq!(show.patch[0].kind, FixtureKind::MovingHead);
        assert_eq!(show.cues[0].moves[&1][&Param::Intensity], 0.5);
        assert_eq!((show.output.protocol, show.output.msc_format), (Protocol::Sacn, MscFormat::All));
        std::fs::remove_dir_all(&dir).unwrap();
    }

}
