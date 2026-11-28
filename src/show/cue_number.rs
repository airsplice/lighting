//! Cue numbers.

use serde::{Deserialize, Serialize};

/// A cue number, such as 1, 2.5 or 10.25, kept in thousandths so it sorts
/// and compares exactly.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct CueNumber(u32);

/// Written as a number (`2`, `2.5`); read from a number or text, as shows
/// saved before the first release have it.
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

#[cfg(test)]
mod tests {
    use super::*;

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
}
