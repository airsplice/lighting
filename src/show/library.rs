//! The fixture library: each kind's DMX channels, in order from its
//! address, and the named ranges of channels that have them.

use serde::{Deserialize, Serialize};

use super::Param;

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

#[cfg(test)]
mod tests {
    use super::*;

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
    fn fixtures_have_the_channels_and_parameters_of_their_kind() {
        assert_eq!(FixtureKind::MovingHead.footprint(), 8);
        assert_eq!(FixtureKind::Rgb.params(), vec![Param::Intensity, Param::Red, Param::Green, Param::Blue]);
        assert!(FixtureKind::Rgbw.virtual_intensity());
        assert!(!FixtureKind::RgbDimmer.virtual_intensity());
        assert_eq!(FixtureKind::Player.params(), vec![Param::Intensity, Param::Clip, Param::Control, Param::Volume]);
        assert_eq!(FixtureKind::Dimmer.params(), vec![Param::Intensity]);
    }
}
