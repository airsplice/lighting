//! What a fixture can do, and how a value is typed and shown.

use serde::{Deserialize, Serialize};

/// What a fixture can do. Every value is a fraction, 0 to 1.
// Names in files are snake_case, as in the rest of an .airsplice file; the
// aliases read shows kept before the first release.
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
}
