//! A show: the patch (which fixture each channel is, and where it listens),
//! the fixture types it uses, the cue list, and where the output goes.
//!
//! Channels are the numbers the designer works with, as on theatre consoles:
//! channel 11 is "Wash 1" wherever it is addressed. Universes count from 1,
//! as on desks: universe 1 is Art-Net 0 and sACN 1.
//!
//! | Module | Holds |
//! |---|---|
//! | `param` | a fixture's parameters (its type's controls), and how values are typed and shown |
//! | `library` | the fixture library: the console's own types, the Open Fixture Library, and types made or imported here |
//! | `effect` | effects: a waveform run on some fixtures' intensity, color or position, and how cues start and stop them |
//! | `custom` | custom presets: effects drawn as points on tracks, kept in the show by name |
//! | `cue_number` | cue numbers (1, 2.5) and how they sort and print |
//! | `file` | reading and writing shows in `.airsplice` files |
//! | `demo` | the demo show |

mod check;
mod cue_number;
pub mod custom;
mod demo;
pub mod effect;
mod file;
pub mod library;
pub mod param;
#[cfg(test)]
pub(crate) use tests::add;

use std::collections::{BTreeMap, BTreeSet};

use airsplice_fixture::{Attribute, Destination, FixtureType, Mode, Protocol as Speaks};
use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_norway::Mapping;

pub use cue_number::CueNumber;
pub use custom::{Curve, Custom, Point, Track};
pub use effect::{Drives, Effect, Preset, Slot, Started};
pub use file::{EXTENSION, LOCK_TIMEOUT, SECTION, SECTION_VERSION};
pub use param::{Info, Param, Range, is_emitter};

/// The highest universe a show can address: sACN's limit, which is the
/// highest of the protocols (Art-Net's is `Protocol::max_universe`).
pub const MAX_UNIVERSE: u16 = 63999;

/// A patched fixture.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Fixture {
    pub channel: u32,
    pub name: String,
    /// Its type's key, among the show's types.
    #[serde(rename = "type")]
    pub type_key: String,
    pub mode: String,
    /// Where it listens: a DMX universe (from 1) and address (1 to 512),
    /// an OSC host and port, a MIDI output and channel, or a light on a
    /// Philips Hue bridge.
    pub at: Destination,
    /// Keys this version does not know, kept as they were.
    #[serde(flatten)]
    pub other: Mapping,
}

impl Fixture {
    /// Its DMX universe and address, if it is on DMX.
    pub fn dmx(&self) -> Option<(u16, u16)> {
        match self.at {
            Destination::Dmx { universe, address } => Some((universe, address)),
            _ => None,
        }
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
    #[serde(serialize_with = "file::numbers::seconds")]
    pub fade: f64,
    /// Seconds after it starts that the next cue goes by itself.
    #[serde(skip_serializing_if = "Option::is_none", serialize_with = "file::numbers::some_seconds")]
    pub follow: Option<f64>,
    #[serde(skip_serializing_if = "Moves::is_empty", serialize_with = "file::numbers::moves")]
    pub moves: Moves,
    /// The effects it starts. Like values, they run on through later cues
    /// until one starts another on the same fixtures or stops them.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub effects: Vec<Started>,
    /// The effects from earlier cues it stops: the channels, by what the
    /// effect drives.
    #[serde(skip_serializing_if = "BTreeMap::is_empty")]
    pub release: BTreeMap<Drives, BTreeSet<u32>>,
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
            effects: Vec::new(),
            release: BTreeMap::new(),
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
    /// A USB interface speaking the Enttec DMX USB Pro protocol: one
    /// universe.
    #[serde(rename = "usb_pro")]
    UsbPro,
    /// An FTDI Open DMX cable, the computer timing the signal: one universe.
    #[serde(rename = "open_dmx")]
    OpenDmx,
}

impl Protocol {
    pub const ALL: [Protocol; 4] = [Protocol::ArtNet, Protocol::Sacn, Protocol::UsbPro, Protocol::OpenDmx];

    pub fn label(self) -> &'static str {
        match self {
            Protocol::ArtNet => "Art-Net",
            Protocol::Sacn => "sACN",
            Protocol::UsbPro => "USB Pro",
            Protocol::OpenDmx => "Open DMX",
        }
    }

    /// The highest universe (counting from 1) this protocol can carry:
    /// Art-Net's port-address is 15 bits, so 0 to 32767, which is 1 to 32768
    /// here; sACN's go to 63999.
    pub fn max_universe(self) -> u16 {
        match self {
            Protocol::ArtNet => 32768,
            _ => MAX_UNIVERSE,
        }
    }

    /// Goes out of a USB interface rather than the network.
    pub fn is_usb(self) -> bool {
        matches!(self, Protocol::UsbPro | Protocol::OpenDmx)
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
    /// The network interface Art-Net broadcast and sACN multicast go out
    /// of, by its name (`en0`, `eth0`) or its IPv4 address. Empty: Art-Net
    /// to every network, and sACN where the system routes multicast.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub dmx_interface: String,
    /// The USB interface's serial port, for USB Pro and Open DMX.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub usb_port: String,
    /// The universe a USB interface sends (from 1).
    #[serde(skip_serializing_if = "is_one")]
    pub usb_universe: u16,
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
            dmx_interface: String::new(),
            usb_port: String::new(),
            usb_universe: 1,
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
    /// The types the patch uses, so a show opens without the library it
    /// was made with.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub types: Vec<FixtureType>,
    /// The custom presets: effects drawn in this show, which its effects
    /// run by id.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub presets: Vec<Custom>,
    /// Keys this version does not know, kept as they were.
    #[serde(flatten)]
    pub other: Mapping,
    /// Which state of the show this is, for whatever is worked out from it
    /// (see `Show::stamp`).
    #[serde(skip)]
    revision: Revision,
}

/// A number no other state of any show has, made again whenever the show is
/// edited, so that what was worked out from it can tell it has gone stale.
/// A new or loaded show gets one of its own; a clone keeps its original's
/// until it is edited. Shows are equal whatever their revisions.
#[derive(Clone, Copy, Debug)]
struct Revision(u64);

static REVISIONS: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);

impl Revision {
    fn fresh() -> Self {
        Revision(REVISIONS.fetch_add(1, std::sync::atomic::Ordering::Relaxed))
    }
}

impl Default for Revision {
    fn default() -> Self {
        Revision::fresh()
    }
}

impl PartialEq for Revision {
    fn eq(&self, _: &Revision) -> bool {
        true
    }
}

/// A show kept by the console: every way to change it (a `&mut` to it)
/// stamps it, so nothing worked out from it can be taken for current after
/// an edit, whichever part of the console made it.
#[derive(Debug, Default)]
pub struct Watched(Show);

impl From<Show> for Watched {
    fn from(mut show: Show) -> Self {
        show.stamp();
        Watched(show)
    }
}

impl std::ops::Deref for Watched {
    type Target = Show;

    fn deref(&self) -> &Show {
        &self.0
    }
}

impl std::ops::DerefMut for Watched {
    fn deref_mut(&mut self) -> &mut Show {
        self.0.stamp();
        &mut self.0
    }
}

impl Show {
    /// Mark the show as changed, to whatever was worked out from it before.
    /// Everything here and in the engine that edits a show does this; code
    /// that changes the public fields of a plain `Show` itself must too (a
    /// show held in `Watched` is stamped by being borrowed to change).
    pub fn stamp(&mut self) {
        self.revision = Revision::fresh();
    }

    /// Which state of the show this is: the same only while it is unchanged.
    pub fn revision(&self) -> u64 {
        self.revision.0
    }

    pub fn fixture(&self, channel: u32) -> Option<&Fixture> {
        self.patch.iter().find(|f| f.channel == channel)
    }

    pub fn type_of(&self, f: &Fixture) -> Option<&FixtureType> {
        self.types.iter().find(|t| t.key == f.type_key)
    }

    pub fn mode_of(&self, f: &Fixture) -> Option<&Mode> {
        self.type_of(f).and_then(|t| t.mode(&f.mode))
    }

    /// How many DMX channels it takes from its address (0 off DMX).
    pub fn footprint(&self, f: &Fixture) -> u16 {
        match f.at {
            Destination::Dmx { .. } => self.mode_of(f).map_or(1, Mode::footprint).max(1),
            _ => 0,
        }
    }

    /// The last address it uses.
    pub fn last_address(&self, f: &Fixture) -> Option<u16> {
        f.dmx().map(|(_, a)| a.saturating_add(self.footprint(f).saturating_sub(1)))
    }

    /// What a fixture can be set to, in its type's order: its controls,
    /// after an intensity of its own when it has a color but no dimmer
    /// (scaling its colors, so it still has a fader).
    pub fn params(&self, f: &Fixture) -> Vec<Info> {
        let Some(mode) = self.mode_of(f) else { return Vec::new() };
        let mut out: Vec<Info> = mode.controls.iter().map(Info::of).collect();
        if virtual_intensity(mode) {
            out.insert(0, Info::virtual_intensity());
        }
        out
    }

    /// How `param` behaves on `channel`.
    pub fn info(&self, channel: u32, param: Param) -> Option<Info> {
        let f = self.fixture(channel)?;
        let mode = self.mode_of(f)?;
        match mode.control(param.name()) {
            Some(c) => Some(Info::of(c)),
            None if param == Param::INTENSITY && virtual_intensity(mode) => Some(Info::virtual_intensity()),
            None => None,
        }
    }

    pub fn has(&self, channel: u32, param: Param) -> bool {
        self.info(channel, param).is_some()
    }

    /// Whether `param` on `channel` jumps rather than fades (see
    /// `Info::snaps`), without building its `Info`.
    pub fn snaps(&self, channel: u32, param: Param) -> bool {
        let control = self.fixture(channel).and_then(|f| self.mode_of(f)).and_then(|m| m.control(param.name()));
        control.is_some_and(|c| param::snaps(c.attribute))
    }

    /// `channel`'s parameters that do `attribute`.
    pub fn with_attribute(&self, channel: u32, attribute: Attribute) -> Vec<Param> {
        let Some(mode) = self.fixture(channel).and_then(|f| self.mode_of(f)) else { return Vec::new() };
        // As `params` lists them (a fixture dimmed by its colors has its own
        // intensity first), without building each one's `Info`.
        let own = (attribute == Attribute::Intensity && virtual_intensity(mode)).then_some(Param::INTENSITY);
        own.into_iter().chain(mode.controls.iter().filter(|c| c.attribute == attribute).map(|c| Param::named(&c.name))).collect()
    }

    /// Every channel and parameter, with its value when nothing is set.
    pub fn home(&self) -> BTreeMap<(u32, Param), f32> {
        self.patch.iter().flat_map(|f| self.params(f).into_iter().map(move |i| ((f.channel, i.param), i.home))).collect()
    }

    /// Channels whose DMX addresses overlap another fixture's.
    pub fn conflicts(&self) -> Vec<u32> {
        let spans: Vec<(u32, u16, u16, u16)> = self
            .patch
            .iter()
            .filter_map(|f| {
                let (u, a) = f.dmx()?;
                Some((f.channel, u, a, a.saturating_add(self.footprint(f).saturating_sub(1))))
            })
            .collect();
        let mut out: Vec<u32> = spans.iter().filter(|a| spans.iter().any(|b| b.0 != a.0 && a.1 == b.1 && a.2 <= b.3 && b.2 <= a.3)).map(|a| a.0).collect();
        out.sort_unstable();
        out
    }

    /// The first address in `universe` with room for `footprint` channels
    /// after everything patched there.
    pub fn next_address(&self, universe: u16, footprint: u16) -> Option<u16> {
        let after = self.patch.iter().filter(|f| f.dmx().is_some_and(|(u, _)| u == universe)).filter_map(|f| self.last_address(f)).map(|a| a.saturating_add(1)).max().unwrap_or(1);
        (after as u32 + footprint.max(1) as u32 - 1 <= 512).then_some(after)
    }

    /// The first channel after every one patched.
    pub fn next_channel(&self) -> u32 {
        self.patch.iter().map(|f| f.channel + 1).max().unwrap_or(1)
    }

    /// Add or replace a type, by key.
    pub fn put_type(&mut self, t: FixtureType) {
        self.stamp();
        match self.types.iter_mut().find(|o| o.key == t.key) {
            Some(o) => *o = t,
            None => self.types.push(t),
        }
    }

    /// Patch `count` fixtures of `t`'s `mode` from channel `channel` and
    /// `at`, each straight after the one before (on DMX; OSC and MIDI
    /// fixtures all go to `at`).
    pub fn add_fixtures(&mut self, t: &FixtureType, mode: &str, count: u32, channel: u32, at: Destination) -> Result<()> {
        if count == 0 {
            bail!("add at least one fixture");
        }
        if channel == 0 {
            bail!("channels start at 1");
        }
        let Some(m) = t.mode(mode) else { bail!("{} has no mode {mode}", t.title()) };
        let fits = matches!((m.protocol, &at), (Speaks::Dmx, Destination::Dmx { .. }) | (Speaks::Osc, Destination::Osc { .. }) | (Speaks::Midi, Destination::Midi { .. }) | (Speaks::Hue, Destination::Hue { .. }));
        if !fits {
            bail!("{mode} is {}", m.protocol.label());
        }
        // Two fixtures on one light would fight over it.
        if let Destination::Hue { .. } = at {
            if count > 1 {
                bail!("each Hue light is patched on its own");
            }
            if let Some(f) = self.patch.iter().find(|f| f.at == at) {
                bail!("channel {} is that light already", f.channel);
            }
        }
        let footprint = m.footprint().max(1);
        if let Destination::Dmx { universe, address } = at {
            if universe == 0 {
                bail!("universes start at 1");
            }
            let last = address as u32 + count * footprint as u32 - 1;
            if address == 0 || last > 512 {
                bail!("{count} × {} from address {address} does not fit in the universe (512)", t.title());
            }
        }
        if let Some(taken) = (channel..channel + count).find(|c| self.fixture(*c).is_some()) {
            bail!("channel {taken} is already patched");
        }
        if self.types.iter().any(|o| o.key == t.key && o != t) && self.patch.iter().any(|f| f.type_key == t.key) {
            bail!("the patch has a different {} already", t.title());
        }
        self.stamp();
        self.put_type(t.clone());
        let base = library::default_name(t);
        let numbered = self.patch.iter().filter(|f| self.type_of(f).map(library::default_name).as_deref() == Some(base.as_str())).count() as u32;
        for i in 0..count {
            let at = match &at {
                Destination::Dmx { universe, address } => Destination::Dmx { universe: *universe, address: address + (i * footprint as u32) as u16 },
                other => other.clone(),
            };
            self.patch.push(Fixture { channel: channel + i, name: format!("{base} {}", numbered + i + 1), type_key: t.key.clone(), mode: mode.into(), at, other: Mapping::new() });
        }
        self.patch.sort_by_key(|f| f.channel);
        Ok(())
    }

    /// Unpatch a channel, and forget what the cues hold for it. A type no
    /// fixture uses any more goes too.
    pub fn remove_fixture(&mut self, channel: u32) {
        self.stamp();
        self.patch.retain(|f| f.channel != channel);
        for cue in &mut self.cues {
            cue.moves.remove(&channel);
            cue.forget_effects(channel);
        }
        self.drop_unused_types();
    }

    pub fn drop_unused_types(&mut self) {
        self.stamp();
        let used: Vec<String> = self.patch.iter().map(|f| f.type_key.clone()).collect();
        self.types.retain(|t| used.contains(&t.key));
    }
}

fn is_one(n: &u16) -> bool {
    *n == 1
}

/// Has a color but no dimmer: dimmed by scaling its colors.
pub fn virtual_intensity(mode: &Mode) -> bool {
    !mode.controls.iter().any(|c| c.attribute == Attribute::Intensity) && mode.controls.iter().any(|c| is_emitter(c.attribute))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    pub(crate) fn kind(key: &str) -> FixtureType {
        library::builtin().into_iter().find(|t| t.key == key).unwrap()
    }

    pub(crate) fn add(show: &mut Show, key: &str, count: u32, channel: u32, universe: u16, address: u16) {
        let t = kind(key);
        let mode = t.modes[0].name.clone();
        show.add_fixtures(&t, &mode, count, channel, Destination::Dmx { universe, address }).unwrap();
    }

    #[test]
    fn fixtures_are_added_one_after_another_and_conflicts_found() {
        let mut show = Show::default();
        add(&mut show, "airsplice/rgbw", 3, 11, 1, 10);
        let at: Vec<_> = show.patch.iter().map(|f| (f.channel, f.name.as_str(), f.dmx().unwrap().1)).collect();
        assert_eq!(at, [(11, "Wash 1", 10), (12, "Wash 2", 14), (13, "Wash 3", 18)]);
        assert_eq!(show.types.len(), 1, "the type is kept with the show");
        assert_eq!(show.next_address(1, 1), Some(22));
        assert_eq!(show.next_address(2, 1), Some(1));
        assert_eq!(show.next_channel(), 14);
        let dimmer = kind("airsplice/dimmer");
        let one = Destination::Dmx { universe: 1, address: 100 };
        assert!(show.add_fixtures(&dimmer, "1 channel", 2, 12, one.clone()).unwrap_err().to_string().contains("channel 12"));
        assert!(show.add_fixtures(&kind("airsplice/moving-head"), "8 channels", 2, 1, Destination::Dmx { universe: 1, address: 500 }).is_err(), "past 512");
        assert!(show.add_fixtures(&dimmer, "1 channel", 1, 1, Destination::Osc { host: "h".into(), port: 1 }).is_err(), "a DMX mode on OSC");
        assert!(show.conflicts().is_empty());
        add(&mut show, "airsplice/dimmer", 1, 1, 1, 15);
        assert_eq!(show.conflicts(), vec![1, 12]);
        add(&mut show, "airsplice/dimmer", 1, 2, 2, 15);
        assert_eq!(show.conflicts(), vec![1, 12], "another universe");
        show.remove_fixture(11);
        show.remove_fixture(12);
        show.remove_fixture(13);
        assert_eq!(show.types.len(), 1, "a type no fixture uses goes");
    }

    #[test]
    fn a_fixture_without_a_dimmer_is_dimmed_by_its_colors() {
        let mut show = Show::default();
        add(&mut show, "airsplice/rgb", 1, 1, 1, 1);
        add(&mut show, "airsplice/moving-head", 1, 2, 1, 10);
        let params = |c: u32| show.params(show.fixture(c).unwrap()).into_iter().map(|i| i.param.name()).collect::<Vec<_>>();
        assert_eq!(params(1), ["Intensity", "Red", "Green", "Blue"]);
        assert_eq!(params(2), ["Pan", "Tilt", "Intensity", "Red", "Green", "Blue"]);
        assert_eq!(show.with_attribute(2, Attribute::Pan), vec![Param::PAN]);
        assert_eq!(show.home()[&(2, Param::PAN)], 0.5);
    }

    #[test]
    fn the_params_with_an_attribute_are_those_params_lists() {
        let mut show = Show::default();
        for (i, key) in ["airsplice/dimmer", "airsplice/rgb", "airsplice/rgb-dimmer", "airsplice/rgbw", "airsplice/moving-head", "airsplice/player"].into_iter().enumerate() {
            add(&mut show, key, 1, i as u32 + 1, 1, 1 + i as u16 * 10);
        }
        for f in &show.patch {
            for a in Attribute::ALL {
                let book: Vec<Param> = show.params(f).into_iter().filter(|i| i.attribute == a).map(|i| i.param).collect();
                assert_eq!(show.with_attribute(f.channel, a), book, "{a:?} on {}", f.name);
            }
        }
        assert!(show.with_attribute(99, Attribute::Intensity).is_empty(), "no such channel");
    }
}
