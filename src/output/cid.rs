//! This console's sACN component id (CID): who a receiver takes its sACN
//! packets to be from. It is made once and kept with the console's own
//! settings, beside the working show (`sacn.json`), not in the show: a show
//! copied to another console must not make two consoles one source, and a
//! console that restarts must stay the source it was, or a receiver holds
//! the old one's levels until its timeout.

use std::path::{Path, PathBuf};

use airsplice_file::store::{Loaded, Store};
use serde::{Deserialize, Serialize};

use crate::kept;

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
/// With no `path` (tests), a new one each time. A file that is there and
/// holds no id is set aside, not written over: then also what to tell the
/// operator.
pub fn open(path: Option<&Path>) -> ([u8; 16], Option<String>) {
    let Some(path) = path else { return (make(), None) };
    let store = Store::new(path, kept::VERSION);
    let read = store.load_with(|_, bytes| {
        let kept: Kept = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
        from_text(&kept.cid).ok_or_else(|| format!("cid: \"{}\" is not an id", kept.cid))
    });
    let problem = match read {
        Loaded::Read(id) => return (id, None),
        Loaded::Missing => None,
        Loaded::SetAside(aside) => Some(aside.notice("This console's sACN id")),
    };
    let id = make();
    if let Err(e) = store.save(&Kept { cid: to_text(&id) }) {
        log::warn!("could not keep the sACN id at {}: {e}", path.display());
    }
    (id, problem)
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
        let first = open(Some(&file)).0;
        assert_eq!(open(Some(&file)), (first, None), "the next launch");
        assert_ne!(first, [0; 16]);
        assert_eq!((first[6] >> 4, first[8] >> 6), (4, 2), "a version 4 UUID");
        assert_eq!(from_text(&to_text(&first)), Some(first));
        assert_eq!(std::fs::read_to_string(&file).unwrap(), format!("{{\n  \"version\": 1,\n  \"cid\": \"{}\"\n}}", to_text(&first)));
        // Another computer's settings folder: another id.
        let other = open(Some(&dir.join("elsewhere").join("sacn.json"))).0;
        assert_ne!(other, first);
        // As the build before this one kept it, with no version: the same
        // console.
        std::fs::write(&file, format!(r#"{{"cid":"{}"}}"#, to_text(&other))).unwrap();
        assert_eq!(open(Some(&file)), (other, None));
        assert_ne!(open(None).0, open(None).0, "tests keep nothing");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_file_that_holds_no_id_or_is_newer_is_set_aside_and_a_new_id_is_kept() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-cid-aside-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("sacn.json");
        let asides = ["sacn.rejected.json", "sacn.rejected-2.json", "sacn.rejected-3.json"];
        let newer = format!(r#"{{"version": 2, "cid": "{}"}}"#, to_text(&make()));
        for (bad, aside) in [r#"{"cid":"not an id"}"#, "{ half an", newer.as_str()].into_iter().zip(asides) {
            std::fs::write(&file, bad).unwrap();
            let (id, problem) = open(Some(&file));
            let problem = problem.expect("said nothing of a file it did not use");
            assert!(problem.starts_with("This console's sACN id was not opened (") && problem.ends_with(&format!("; it is set aside as {aside}")), "{problem}");
            assert_eq!(std::fs::read_to_string(dir.join(aside)).unwrap(), bad, "set aside whole");
            // The new id is kept in its place: the next launch has it.
            assert_eq!(open(Some(&file)), (id, None));
        }
        // The notice names what was wrong with it.
        std::fs::write(&file, r#"{"cid":"not an id"}"#).unwrap();
        assert_eq!(open(Some(&file)).1.as_deref(), Some("This console's sACN id was not opened (cid: \"not an id\" is not an id); it is set aside as sacn.rejected-4.json"));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
