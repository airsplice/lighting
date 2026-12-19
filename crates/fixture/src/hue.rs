//! Philips Hue lights: what a light's controls are, and what their levels
//! come to as the state a bridge is asked to put it in.
//!
//! A Hue light takes one state (brightness with a color or a white), not a
//! value per control, so a mode's controls are gathered into a [`State`].
//! States are in whole steps no finer than a light can show, so two that
//! look the same are equal and need not be sent twice.

use serde::{Deserialize, Serialize};

/// Which part of a light's state a control sets.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Hue {
    /// Off at 0.
    Brightness,
    Red,
    Green,
    Blue,
    /// White, warm (level 0) to cool (level 1).
    Temperature,
}

/// The warmest and coolest whites Hue lights make, in mirek (a million
/// over the kelvin): 2000 K and 6500 K. A light with a narrower span is
/// kept to its own by whoever sends to it.
pub const WARMEST: u16 = 500;
pub const COOLEST: u16 = 153;

/// The steps of a brightness: a light's own resolution.
pub const FULL: u8 = 254;

/// A light's color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Color {
    /// CIE x and y, in ten-thousandths.
    Xy(u16, u16),
    /// A white, in mirek.
    Mirek(u16),
}

impl Color {
    /// As CIE x and y, in ten-thousandths: a white is where a glowing
    /// body of its temperature is (Kim's approximation, good from 1667 K).
    pub fn xy(self) -> (u16, u16) {
        let Color::Mirek(m) = self else {
            let Color::Xy(x, y) = self else { unreachable!() };
            return (x, y);
        };
        let t = 1e6 / m.max(1) as f64;
        let x = if t < 4000.0 { -0.2661239e9 / t.powi(3) - 0.2343589e6 / t.powi(2) + 0.8776956e3 / t + 0.179910 } else { -3.0258469e9 / t.powi(3) + 2.1070379e6 / t.powi(2) + 0.2226347e3 / t + 0.240390 };
        let y = if t < 2222.0 {
            -1.1063814 * x.powi(3) - 1.34811020 * x.powi(2) + 2.18555832 * x - 0.20219683
        } else if t < 4000.0 {
            -0.9549476 * x.powi(3) - 1.37418593 * x.powi(2) + 2.09137015 * x - 0.16748867
        } else {
            3.0817580 * x.powi(3) - 5.87338670 * x.powi(2) + 3.75112997 * x - 0.37001483
        };
        ((x * 1e4).round() as u16, (y * 1e4).round() as u16)
    }
}

/// What a light is asked to show.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// 0 (off) to [`FULL`].
    pub brightness: u8,
    /// None when it is off, or has no color to set.
    pub color: Option<Color>,
}

impl State {
    /// The state controls at these levels (0 to 1) come to. Red, green and
    /// blue are a color as a screen shows it: how bright it is dims the
    /// light, and the rest is its color.
    pub fn of(levels: &[(Hue, f64)]) -> State {
        let get = |h: Hue| levels.iter().find(|(k, _)| *k == h).map(|(_, v)| v.clamp(0.0, 1.0));
        let mut brightness = get(Hue::Brightness).unwrap_or(1.0);
        let rgb = [Hue::Red, Hue::Green, Hue::Blue].map(get);
        let mut color = get(Hue::Temperature).map(|t| Color::Mirek(WARMEST - (t * (WARMEST - COOLEST) as f64).round() as u16));
        if rgb.iter().any(Option::is_some) {
            let rgb = rgb.map(|v| v.unwrap_or(0.0));
            let max = rgb.into_iter().fold(0.0, f64::max);
            brightness *= max;
            if max > 0.0 {
                let (x, y) = xy(rgb.map(|v| v / max));
                color = Some(Color::Xy((x * 1e4).round() as u16, (y * 1e4).round() as u16));
            }
        }
        // Any light at all is the lowest step, not off.
        let brightness = if brightness <= 0.0 { 0 } else { ((brightness * FULL as f64).round() as u8).max(1) };
        State { brightness, color: color.filter(|_| brightness > 0) }
    }
}

/// An sRGB color (not black) as CIE x and y.
fn xy(rgb: [f64; 3]) -> (f64, f64) {
    let [r, g, b] = rgb.map(|c| if c <= 0.04045 { c / 12.92 } else { ((c + 0.055) / 1.055).powf(2.4) });
    let x = 0.4124 * r + 0.3576 * g + 0.1805 * b;
    let y = 0.2126 * r + 0.7152 * g + 0.0722 * b;
    let z = 0.0193 * r + 0.1192 * g + 0.9505 * b;
    let sum = x + y + z;
    (x / sum, y / sum)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rgb(i: f64, r: f64, g: f64, b: f64) -> State {
        State::of(&[(Hue::Brightness, i), (Hue::Red, r), (Hue::Green, g), (Hue::Blue, b)])
    }

    #[test]
    fn colors_are_the_screens_and_dim_the_light() {
        assert_eq!(rgb(1.0, 1.0, 0.0, 0.0), State { brightness: 254, color: Some(Color::Xy(6401, 3300)) }, "sRGB's red");
        assert_eq!(rgb(1.0, 1.0, 1.0, 1.0).color, Some(Color::Xy(3127, 3290)), "daylight white");
        let half = rgb(0.5, 0.5, 0.0, 0.0);
        assert_eq!((half.brightness, half.color), (64, Some(Color::Xy(6401, 3300))), "half a half-bright red is the same red");
    }

    #[test]
    fn nothing_is_off_and_a_glimmer_is_not() {
        assert_eq!(rgb(0.0, 1.0, 0.0, 0.0), State::default(), "a color in the dark is nothing to send");
        assert_eq!(rgb(1.0, 0.0, 0.0, 0.0), State::default(), "black is dark");
        assert_eq!(State::of(&[(Hue::Brightness, 0.0001)]), State { brightness: 1, color: None });
    }

    #[test]
    fn whites_go_from_warm_to_cool() {
        let white = |t| State::of(&[(Hue::Brightness, 1.0), (Hue::Temperature, t)]).color;
        assert_eq!((white(0.0), white(1.0)), (Some(Color::Mirek(500)), Some(Color::Mirek(153))));
        // As colors, for a bridge that is streamed to: 2000 K, 2700 K and
        // 6500 K are where they are on the curve of whites.
        let near = |m: u16, x: i32, y: i32| {
            let (a, b) = Color::Mirek(m).xy();
            assert!((a as i32 - x).abs() <= 15 && (b as i32 - y).abs() <= 15, "{m}: {a}, {b}");
        };
        near(500, 5267, 4133);
        near(370, 4599, 4106);
        near(154, 3135, 3237);
        assert_eq!(Color::Xy(1, 2).xy(), (1, 2));
    }
}
