//! A show: the patch (which fixture each channel is, and where it listens),
//! the cue list, and where the output goes.
//!
//! Channels are the numbers the designer works with, as on Eos and grandMA:
//! channel 11 is "Wash 1" wherever it is addressed. Universes count from 1,
//! as on desks: universe 1 is Art-Net 0 and sACN 1.
//!
//! | Module | Holds |
//! |---|---|
//! | `param` | what a fixture can do, and how values are typed and shown |
//! | `library` | the fixture library: each kind's DMX channels and named ranges |
//! | `cue_number` | cue numbers (1, 2.5) and how they sort and print |
//! | `file` | reading and writing shows in `.airsplice` files |
//! | `demo` | the demo show |

mod cue_number;
mod demo;
mod file;
mod library;
mod param;

use std::collections::BTreeMap;

use anyhow::{Result, bail};
use serde::{Deserialize, Serialize};
use serde_norway::Mapping;

pub use cue_number::CueNumber;
pub use file::{EXTENSION, LEGACY_EXTENSION, SECTION, SECTION_VERSION, is_legacy_file};
pub use library::{FixtureKind, Range, Slot};
pub use param::Param;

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
}

#[cfg(test)]
mod tests {
    use super::*;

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
}
