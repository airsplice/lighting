//! Color conversions for the programmer's color picker: hue, saturation
//! and brightness; hex; and red, green and blue to an RGBW fixture's four
//! emitters.

/// Hue (0 to 360), saturation and brightness (0 to 1) to red, green, blue.
pub fn hsv_to_rgb(h: f32, s: f32, v: f32) -> [f32; 3] {
    let h = h.rem_euclid(360.0) / 60.0;
    let c = v * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = v - c;
    [r + m, g + m, b + m]
}

/// Red, green, blue to hue (0 to 360), saturation and brightness. A grey
/// has no hue: 0.
pub fn rgb_to_hsv([r, g, b]: [f32; 3]) -> [f32; 3] {
    let max = r.max(g).max(b);
    let min = r.min(g).min(b);
    let d = max - min;
    let h = if d <= f32::EPSILON {
        0.0
    } else if max == r {
        60.0 * ((g - b) / d).rem_euclid(6.0)
    } else if max == g {
        60.0 * ((b - r) / d + 2.0)
    } else {
        60.0 * ((r - g) / d + 4.0)
    };
    let s = if max <= f32::EPSILON { 0.0 } else { d / max };
    [h, s, max]
}

/// "#FF8000".
pub fn to_hex(rgb: [f32; 3]) -> String {
    let [r, g, b] = rgb.map(|c| (c.clamp(0.0, 1.0) * 255.0).round() as u8);
    format!("#{r:02X}{g:02X}{b:02X}")
}

/// "#ff8000", "FF8000" or "f80".
pub fn parse_hex(text: &str) -> Option<[f32; 3]> {
    let t = text.trim().trim_start_matches('#');
    let digits: Vec<u8> = t.chars().map(|c| c.to_digit(16).map(|d| d as u8)).collect::<Option<_>>()?;
    let bytes = match digits.len() {
        3 => [digits[0] * 17, digits[1] * 17, digits[2] * 17],
        6 => [digits[0] * 16 + digits[1], digits[2] * 16 + digits[3], digits[4] * 16 + digits[5]],
        _ => return None,
    };
    Some(bytes.map(|b| b as f32 / 255.0))
}

/// What an RGBW fixture's four emitters set for a color: the white
/// emitter makes the part the three share, which is brighter and cleaner
/// than mixing it.
pub fn rgb_to_rgbw([r, g, b]: [f32; 3]) -> [f32; 4] {
    let w = r.min(g).min(b);
    [r - w, g - w, b - w, w]
}

/// The color an RGBW fixture's emitters make, as red, green and blue.
pub fn rgbw_to_rgb([r, g, b, w]: [f32; 4]) -> [f32; 3] {
    [(r + w).min(1.0), (g + w).min(1.0), (b + w).min(1.0)]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: [f32; 3], b: [f32; 3]) -> bool {
        a.iter().zip(b).all(|(x, y)| (x - y).abs() < 0.002)
    }

    #[test]
    fn hue_saturation_and_brightness_round_trip() {
        assert!(close(hsv_to_rgb(0.0, 1.0, 1.0), [1.0, 0.0, 0.0]));
        assert!(close(hsv_to_rgb(120.0, 1.0, 1.0), [0.0, 1.0, 0.0]));
        assert!(close(hsv_to_rgb(240.0, 1.0, 0.5), [0.0, 0.0, 0.5]));
        assert!(close(hsv_to_rgb(360.0, 1.0, 1.0), [1.0, 0.0, 0.0]), "360 is red again");
        for rgb in [[1.0, 0.5, 0.0], [0.2, 0.4, 0.9], [0.7, 0.1, 0.6], [0.3, 0.3, 0.3]] {
            let [h, s, v] = rgb_to_hsv(rgb);
            assert!(close(hsv_to_rgb(h, s, v), rgb), "{rgb:?}");
        }
        assert_eq!(rgb_to_hsv([0.0, 0.0, 0.0]), [0.0, 0.0, 0.0]);
    }

    #[test]
    fn hex_reads_as_typed_and_prints_upper_case() {
        assert_eq!(to_hex([1.0, 0.5, 0.0]), "#FF8000");
        assert!(close(parse_hex("#ff8000").unwrap(), [1.0, 128.0 / 255.0, 0.0]));
        assert_eq!(parse_hex("f80"), parse_hex("FF8800"));
        assert_eq!(parse_hex("#ff80"), None);
        assert_eq!(parse_hex("orange"), None);
    }

    #[test]
    fn white_takes_the_part_the_three_colors_share() {
        assert_eq!(rgb_to_rgbw([1.0, 0.5, 0.25]), [0.75, 0.25, 0.0, 0.25]);
        assert_eq!(rgb_to_rgbw([0.0, 0.0, 1.0]), [0.0, 0.0, 1.0, 0.0]);
        assert_eq!(rgbw_to_rgb(rgb_to_rgbw([1.0, 0.5, 0.25])), [1.0, 0.5, 0.25]);
    }
}
