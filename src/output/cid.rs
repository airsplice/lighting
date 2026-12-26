//! This console's sACN component id (CID): who a receiver takes its sACN
//! packets to be from. It is made once and kept with the console's own
//! settings, beside the working show (`sacn.json`), not in the show: a show
//! copied to another console must not make two consoles one source, and a
//! console that restarts must stay the source it was, or a receiver holds
//! the old one's levels until its timeout.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize)]
struct Kept {
    /// As UUIDs are written: `xxxxxxxx-xxxx-4xxx-yxxx-xxxxxxxxxxxx`.
    cid: String,
}

/// Where the id is kept, beside the working show at `store`.
pub fn path(store: Option<&Path>) -> Option<PathBuf> {
    store.and_then(Path::parent).map(|d| d.join("sacn.json"))
}

/// A new random id, a version 4 UUID.
pub fn make() -> [u8; 16] {
    use ring::rand::SecureRandom;
    let mut id = [0u8; 16];
    if ring::rand::SystemRandom::new().fill(&mut id).is_err() {
        // No randomness from the system: the clock and the process still
        // tell this console from another.
        let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_nanos());
        id = (now ^ ((std::process::id() as u128) << 96)).to_be_bytes();
    }
    id[6] = id[6] & 0x0f | 0x40;
    id[8] = id[8] & 0x3f | 0x80;
    id
}

pub fn to_text(id: &[u8; 16]) -> String {
    let hex: String = id.iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{}-{}-{}-{}", &hex[..8], &hex[8..12], &hex[12..16], &hex[16..20], &hex[20..])
}

pub fn from_text(text: &str) -> Option<[u8; 16]> {
    let hex: String = text.chars().filter(|c| *c != '-').collect();
    if hex.len() != 32 || !hex.is_ascii() {
        return None;
    }
    let mut id = [0u8; 16];
    for (i, b) in id.iter_mut().enumerate() {
        *b = u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()?;
    }
    // Never all zeros: that is no id.
    (id != [0; 16]).then_some(id)
}

/// This console's id: the one kept at `path`, or a new one, which is kept.
/// With no `path` (tests), a new one each time.
pub fn open(path: Option<&Path>) -> [u8; 16] {
    let Some(path) = path else { return make() };
    if let Some(id) = std::fs::read(path).ok().and_then(|b| serde_json::from_slice::<Kept>(&b).ok()).and_then(|k| from_text(&k.cid)) {
        return id;
    }
    let id = make();
    let write = || -> std::io::Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let tmp = path.with_extension("tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(&Kept { cid: to_text(&id) })?)?;
        std::fs::rename(&tmp, path)
    };
    if let Err(e) = write() {
        log::warn!("could not keep the sACN id at {}: {e}", path.display());
    }
    id
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_id_is_made_once_and_kept_across_launches_and_differs_between_consoles() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-cid-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = dir.join("working.json");
        let file = path(Some(&store)).unwrap();
        let first = open(Some(&file));
        assert_eq!(open(Some(&file)), first, "the next launch");
        assert_ne!(first, [0; 16]);
        assert_eq!((first[6] >> 4, first[8] >> 6), (4, 2), "a version 4 UUID");
        assert_eq!(from_text(&to_text(&first)), Some(first));
        // Another computer's settings folder: another id.
        let other = open(Some(&dir.join("elsewhere").join("sacn.json")));
        assert_ne!(other, first);
        // A file that is not an id is replaced, not trusted.
        std::fs::write(&file, r#"{"cid":"not an id"}"#).unwrap();
        let again = open(Some(&file));
        assert_ne!(again, first);
        assert_eq!(open(Some(&file)), again);
        assert_ne!(open(None), open(None), "tests keep nothing");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
