//! Shows in `.airsplice` files, the YAML documents Airsplice tools share:
//! the show is the `lighting` section, with its own version, and the same
//! file can hold the other tools' sections (a whole show in one file).
//! Keys this version does not know are kept when the file is written back.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde_norway::Mapping;

use super::Show;

/// The file extension of a saved show: the Airsplice tools' shared one.
pub const EXTENSION: &str = airsplice_file::EXTENSION;
/// The show's section in an `.airsplice` file.
pub const SECTION: &str = "lighting";
/// The newest version of the `lighting` section this reads, and the one
/// it writes. It changes only when an existing key changes meaning or
/// shape; adding an optional key does not change it.
pub const SECTION_VERSION: u64 = 1;

/// Numbers as an .airsplice file writes them: whole seconds as `3`, not
/// `3.0`, and levels as typed (`0.7`, not the `0.699999988` an f32 widens
/// to).
pub(super) mod numbers {
    use serde::Serializer;
    use serde::ser::SerializeMap;

    use crate::show::{Moves, Param};

    pub fn seconds<S: Serializer>(s: &f64, ser: S) -> Result<S::Ok, S::Error> {
        if s.fract() == 0.0 && *s >= 0.0 && *s < 1e15 { ser.serialize_u64(*s as u64) } else { ser.serialize_f64(*s) }
    }

    pub fn some_seconds<S: Serializer>(s: &Option<f64>, ser: S) -> Result<S::Ok, S::Error> {
        match s {
            Some(s) => seconds(s, ser),
            None => ser.serialize_none(),
        }
    }

    /// The shortest decimal that reads back as the same f32.
    pub fn level(v: f32) -> f64 {
        format!("{v}").parse().unwrap_or(v as f64)
    }

    struct Levels<'a>(&'a std::collections::BTreeMap<Param, f32>);

    impl serde::Serialize for Levels<'_> {
        fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
            let mut map = ser.serialize_map(Some(self.0.len()))?;
            for (param, v) in self.0 {
                let v = level(*v);
                if v.fract() == 0.0 { map.serialize_entry(param, &(v as u64))? } else { map.serialize_entry(param, &v)? }
            }
            map.end()
        }
    }

    pub fn moves<S: Serializer>(moves: &Moves, ser: S) -> Result<S::Ok, S::Error> {
        let mut map = ser.serialize_map(Some(moves.len()))?;
        for (channel, levels) in moves {
            map.serialize_entry(channel, &Levels(levels))?;
        }
        map.end()
    }
}

/// The show is read and written by way of JSON's data model: YAML's own
/// would write where fixtures listen as tags (`!dmx`), where plain
/// mappings (`dmx: ...`) are what people write. Through JSON text, fields
/// keep their declared order; keys of digits (channels) are written as
/// numbers, without quotes.
fn to_plain<T: serde::Serialize>(t: &T) -> Result<serde_norway::Value> {
    fn numbered(v: serde_norway::Value) -> serde_norway::Value {
        use serde_norway::Value;
        match v {
            Value::Mapping(m) => Value::Mapping(
                m.into_iter()
                    .map(|(k, v)| {
                        let k = match k.as_str().and_then(|s| s.parse::<u64>().ok().filter(|n| n.to_string() == s)) {
                            Some(n) => Value::from(n),
                            None => k,
                        };
                        (k, numbered(v))
                    })
                    .collect(),
            ),
            Value::Sequence(s) => Value::Sequence(s.into_iter().map(numbered).collect()),
            v => v,
        }
    }
    let text = serde_json::to_string(t)?;
    Ok(numbered(serde_norway::from_str(&text)?))
}

fn from_plain<T: serde::de::DeserializeOwned>(section: Mapping) -> Result<T> {
    let json = serde_json::to_value(serde_norway::Value::Mapping(section))?;
    Ok(serde_json::from_value(json)?)
}

impl Show {
    /// Read the show: the `lighting` section of an `.airsplice` file.
    pub fn load(path: &Path) -> Result<Show> {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let doc = airsplice_file::Document::read(path).with_context(|| name.clone())?;
        let mut section = match doc.other.get(SECTION) {
            Some(serde_norway::Value::Mapping(map)) => map.clone(),
            Some(serde_norway::Value::Null) => Mapping::new(),
            Some(_) => bail!("{name}: {SECTION}: expected a mapping"),
            None => bail!("{name} has no lighting show in it"),
        };
        // The version first: a newer show is reported as newer, not as
        // whatever its new shape fails on.
        airsplice_file::take_section_version(SECTION, &mut section, SECTION_VERSION).with_context(|| name.clone())?;
        let mut show: Show = from_plain(section).with_context(|| format!("{name}: {SECTION}"))?;
        show.patch.sort_by_key(|f| f.channel);
        show.cues.sort_by_key(|c| c.number);
        Ok(show)
    }

    /// Write atomically: a crash mid-write never leaves a truncated file.
    /// Write the show into the `.airsplice` file at `path`, atomically.
    /// Over an existing file, every other section (such as the player's
    /// playlist) stays as it was; a file that cannot be read is left alone
    /// rather than lose what is in it. Waits up to `LOCK_TIMEOUT` for
    /// another tool saving at the same moment, sleeping the calling thread,
    /// so not for a thread that draws or plays: the console saves with
    /// `save_with`, on a background task.
    pub fn save(&self, path: &Path) -> Result<()> {
        let name = file_label(path);
        Self::make_folder(path)?;
        let lock = airsplice_file::Lock::take_within(path, LOCK_TIMEOUT).with_context(|| name.clone())?;
        self.write_locked(path, &name, lock)
    }

    /// `save`, for an async task: waits for the lock by awaiting
    /// `sleep(d)` between attempts, which is the executor's timer, so the
    /// thread it runs on is not parked while another tool saves.
    pub async fn save_with<S, F>(&self, path: &Path, sleep: S) -> Result<()>
    where
        S: FnMut(std::time::Duration) -> F,
        F: std::future::Future<Output = ()>,
    {
        let name = file_label(path);
        Self::make_folder(path)?;
        let lock = airsplice_file::Lock::take_within_async(path, LOCK_TIMEOUT, sleep).await.with_context(|| name.clone())?;
        self.write_locked(path, &name, lock)
    }

    fn make_folder(path: &Path) -> Result<()> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        Ok(())
    }

    /// Read, replace this section and write, holding `lock` (from before
    /// the read): another tool saving at the same moment waits, and then
    /// reads what this one wrote.
    fn write_locked(&self, path: &Path, name: &str, _lock: airsplice_file::Lock) -> Result<()> {
        let mut doc = match airsplice_file::Document::read(path) {
            Ok(doc) => doc,
            Err(airsplice_file::Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => airsplice_file::Document::default(),
            Err(e) => bail!("{name} is not readable as an airsplice file ({e}), so it was left alone"),
        };
        let serde_norway::Value::Mapping(section) = to_plain(self).with_context(|| name.to_string())? else {
            bail!("{name}: the show is not a mapping");
        };
        doc.other.insert(SECTION.into(), airsplice_file::with_section_version(SECTION_VERSION, section).into());
        doc.write(path).with_context(|| name.to_string())?;
        Ok(())
    }
}

/// How long a save waits for another tool saving the same file before it
/// gives up.
pub const LOCK_TIMEOUT: std::time::Duration = std::time::Duration::from_secs(5);

fn file_label(path: &Path) -> String {
    path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::show::*;

    #[test]
    fn a_show_saves_and_loads_as_it_was() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-show-{}", std::process::id()));
        let path = dir.join("demo.airsplice");
        let show = Show::demo();
        show.save(&path).unwrap();
        assert_eq!(Show::load(&path).unwrap(), show);
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("version: 1\nlighting:\n  version: 1\n  output:\n"), "an .airsplice file with a versioned lighting section:\n{text}");
        assert!(text.contains("  - number: 1\n"), "cue numbers as numbers");
        assert!(text.contains("type: airsplice/moving-head") && text.contains("protocol: artnet"), "names as the rest of the file writes them");
        assert!(text.contains("    at:\n      dmx:\n        universe: 1\n"), "where a fixture listens, as a plain mapping:\n{text}");
        assert!(text.contains("    fade: 5\n") && text.contains("Intensity: 0.7\n") && text.contains("Red: 1\n"), "numbers as typed:\n{text}");
        assert!(text.contains("      11:\n"), "channels as numbers:\n{text}");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_show_shares_its_file_with_the_players_playlist() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-shared-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("show.airsplice");
        // The player's playlist, and keys from a later version of this one.
        std::fs::write(
            &path,
            "version: 1\nplayer:\n  playlist:\n    entries:\n    - intro.mp4\nlighting:\n  cues:\n  - number: 1.5\n    fade: 2\n    color_time: 4\n  palettes: [warm]\n",
        )
        .unwrap();
        let mut show = Show::load(&path).unwrap();
        assert_eq!((show.cues[0].number.to_string(), show.cues[0].fade), ("1.5".into(), 2.0));
        show.cues[0].label = "Open".into();
        show.save(&path).unwrap();
        let doc = airsplice_file::Document::read(&path).unwrap();
        assert_eq!(doc.player.unwrap().playlist.unwrap().entries[0].path, std::path::PathBuf::from("intro.mp4"), "the playlist stays");
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("color_time: 4") && text.contains("palettes:"), "what this version does not know stays:\n{text}");
        assert_eq!(Show::load(&path).unwrap().cues[0].label, "Open");
        // Both sections carry their versions.
        assert!(text.contains("player:\n  version: 1\n") && text.contains("lighting:\n  version: 1\n"), "{text}");
        // A show from a newer version is refused, not misread.
        std::fs::write(&path, "version: 1\nlighting:\n  version: 2\n  cues: something new\n").unwrap();
        assert_eq!(
            format!("{:#}", Show::load(&path).unwrap_err()),
            "show.airsplice: lighting: written for version 2 of this section; this reads up to 1"
        );
        // A playlist alone has no show; a file that is not one is left alone.
        std::fs::write(&path, "version: 1\nplayer: {}\n").unwrap();
        assert_eq!(Show::load(&path).unwrap_err().to_string(), "show.airsplice has no lighting show in it");
        std::fs::write(&path, "not: [an, airsplice file").unwrap();
        assert!(show.save(&path).unwrap_err().to_string().contains("so it was left alone"));
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not: [an, airsplice file");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_documented_example_is_a_show() {
        let readme = include_str!("../../docs/file-format.md");
        let start = readme.find("```yaml\n").unwrap() + 8;
        let end = start + readme[start..].find("```").unwrap();
        let doc = airsplice_file::Document::from_yaml(&readme[start..end]).unwrap();
        let serde_norway::Value::Mapping(mut section) = doc.other[SECTION].clone() else { panic!("a mapping") };
        airsplice_file::take_section_version(SECTION, &mut section, SECTION_VERSION).unwrap();
        let show: Show = from_plain(section).unwrap();
        assert_eq!(show.patch[0].type_key, "airsplice/moving-head");
        assert_eq!(show.mode_of(&show.patch[0]).map(|m| m.footprint()), Some(8), "its type is in the show");
        assert_eq!((show.cues[0].number.to_string(), show.cues[0].follow), ("2.5".into(), Some(2.0)));
        assert_eq!(show.cues[0].moves[&21][&Param::PAN], 0.35);
    }

    #[test]
    fn opens_its_part_of_the_whole_show_and_keeps_the_rest() {
        // The whole show in airsplice-file's README, as every tool reads it.
        let readme = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/../player/crates/file/README.md"));
        let start = readme.find("```yaml\n").unwrap() + 8;
        let text = &readme[start..start + readme[start..].find("```").unwrap()];
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-whole-show-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("show.airsplice");
        std::fs::write(&path, text).unwrap();
        let show = Show::load(&path).unwrap();
        assert_eq!((show.cues[0].label.as_str(), show.cues[0].fade), ("Preset", 3.0));
        show.save(&path).unwrap();
        let before = airsplice_file::Document::from_yaml(text).unwrap();
        let after = airsplice_file::Document::read(&path).unwrap();
        assert_eq!(after.player, before.player, "the player's playlist stays");
        for (k, v) in &before.other {
            if k.as_str() != Some(SECTION) {
                assert_eq!(after.other.get(k), Some(v), "{k:?} stays");
            }
        }
        let order: Vec<_> = after.other.keys().filter_map(|k| k.as_str()).collect();
        assert_eq!(order, ["graphics", "lighting", "display"], "in their places");
        let _ = std::fs::remove_dir_all(dir);
    }
}
