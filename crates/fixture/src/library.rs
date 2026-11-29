//! The fixture library that ships with the app: the Open Fixture Library,
//! converted when it was bundled (`examples/ofl.rs`), stored as deflated
//! JSON in `library/ofl.json.z`, with OFL's licence beside it.

use super::FixtureType;

const OFL: &[u8] = include_bytes!("../library/ofl.json.z");

/// The Open Fixture Library's licence (MIT), shown with its fixtures.
pub const OFL_LICENSE: &str = include_str!("../library/OFL-LICENSE");

/// The bundled Open Fixture Library types, sorted by key.
pub fn ofl() -> Vec<FixtureType> {
    unpack(OFL).unwrap_or_default()
}

/// Types as stored: JSON, deflated.
pub fn pack(types: &[FixtureType]) -> Vec<u8> {
    let json = serde_json::to_vec(types).expect("fixture types serialize");
    miniz_oxide::deflate::compress_to_vec(&json, 9)
}

pub fn unpack(packed: &[u8]) -> Result<Vec<FixtureType>, String> {
    let json = miniz_oxide::inflate::decompress_to_vec_with_limit(packed, 256 * 1024 * 1024).map_err(|_| "damaged".to_string())?;
    serde_json::from_slice(&json).map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_bundled_library_reads() {
        let types = super::ofl();
        assert!(types.len() > 500, "{} types", types.len());
        assert!(types.iter().all(|t| t.problem().is_none()));
        assert!(types.windows(2).all(|w| w[0].key < w[1].key), "sorted, keys unique");
        assert!(super::OFL_LICENSE.contains("MIT License"));
    }
}
