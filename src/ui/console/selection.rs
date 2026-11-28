//! Which channels are selected, and how a click changes that, as on a
//! desk: a click selects one channel, Shift-click adds or takes one away.

use std::collections::BTreeSet;

/// Click `channel`: select only it, or deselect it when it is all that is
/// selected; with `add` (Shift, or the platform key), add it or take it away.
pub fn click(selected: &mut BTreeSet<u32>, channel: u32, add: bool) {
    if add {
        if !selected.remove(&channel) {
            selected.insert(channel);
        }
    } else if selected.len() == 1 && selected.contains(&channel) {
        selected.clear();
    } else {
        *selected = [channel].into();
    }
}

/// How the programmer sets color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    Swatches,
    Hsv,
    Rgb,
}

impl ColorMode {
    pub const ALL: [ColorMode; 3] = [ColorMode::Swatches, ColorMode::Hsv, ColorMode::Rgb];

    pub fn label(self) -> &'static str {
        match self {
            ColorMode::Swatches => "Swatches",
            ColorMode::Hsv => "HSV",
            ColorMode::Rgb => "RGB",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_click_selects_one_and_shift_adds_or_takes_away() {
        let mut s = BTreeSet::new();
        click(&mut s, 1, false);
        click(&mut s, 3, true);
        click(&mut s, 2, true);
        assert_eq!(s.iter().copied().collect::<Vec<_>>(), [1, 2, 3]);
        click(&mut s, 2, true);
        assert_eq!(s.iter().copied().collect::<Vec<_>>(), [1, 3]);
        click(&mut s, 3, false);
        assert_eq!(s.iter().copied().collect::<Vec<_>>(), [3], "a plain click selects only it");
        click(&mut s, 3, false);
        assert!(s.is_empty(), "and again deselects it");
    }
}
