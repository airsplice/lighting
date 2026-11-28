//! Shows in `.airsplice` files, the YAML documents AirSplice tools share:
//! the show is the `lighting` section, with its own version, and a file can
//! hold airsplice-player's playlist too. Keys this version does not know
//! are kept when the file is written back. Shows saved as JSON by the first
//! version still open.

use std::path::Path;

use anyhow::{Context as _, Result, bail};
use serde_norway::Mapping;

use super::Show;

/// The file extension of a saved show: the AirSplice tools' shared one.
pub const EXTENSION: &str = airsplice_file::EXTENSION;
/// The show's section in an `.airsplice` file.
pub const SECTION: &str = "lighting";
/// The newest version of the `lighting` section this reads, and the one
/// it writes. It changes only when an existing key changes meaning or
/// shape; adding an optional key does not change it.
pub const SECTION_VERSION: u64 = 1;
/// Shows saved as JSON before the first release, which can still be opened.
pub const LEGACY_EXTENSION: &str = "airlight";

/// Whether `path` is a show saved as JSON before the first release.
pub fn is_legacy_file(path: &Path) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| e.eq_ignore_ascii_case(LEGACY_EXTENSION))
}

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

impl Show {
    /// Read the show in an `.airsplice` file (or a first-version JSON
    /// show).
    pub fn load(path: &Path) -> Result<Show> {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        let mut show: Show = if is_legacy_file(path) {
            let bytes = std::fs::read(path).with_context(|| format!("reading {name}"))?;
            serde_json::from_slice(&bytes).with_context(|| format!("reading {name}"))?
        } else {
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
            serde_norway::from_value(serde_norway::Value::Mapping(section)).with_context(|| format!("{name}: {SECTION}"))?
        };
        show.patch.sort_by_key(|f| f.channel);
        show.cues.sort_by_key(|c| c.number);
        Ok(show)
    }

    /// Write atomically: a crash mid-write never leaves a truncated file.
    /// Write the show into the `.airsplice` file at `path`, atomically.
    /// Over an existing file, every other section (such as the player's
    /// playlist) stays as it was; a file that cannot be read is left alone
    /// rather than lose what is in it.
    pub fn save(&self, path: &Path) -> Result<()> {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let mut doc = match airsplice_file::Document::read(path) {
            Ok(doc) => doc,
            Err(airsplice_file::Error::Io(e)) if e.kind() == std::io::ErrorKind::NotFound => airsplice_file::Document::default(),
            Err(e) => bail!("{name} is not readable as an airsplice file ({e}), so it was left alone"),
        };
        let serde_norway::Value::Mapping(section) = serde_norway::to_value(self).with_context(|| name.clone())? else {
            bail!("{name}: the show is not a mapping");
        };
        doc.other.insert(SECTION.into(), airsplice_file::with_section_version(SECTION_VERSION, section).into());
        doc.write(path).with_context(|| name.clone())?;
        Ok(())
    }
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
        assert!(text.contains("kind: moving_head") && text.contains("protocol: artnet"), "names as the rest of the file writes them");
        assert!(text.contains("    fade: 5\n") && text.contains("intensity: 0.7\n") && text.contains("red: 1\n"), "numbers as typed:\n{text}");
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
        let show: Show = serde_norway::from_value(doc.other[SECTION].clone()).unwrap();
        assert_eq!(show.patch[0].kind, FixtureKind::MovingHead);
        assert_eq!((show.cues[0].number.to_string(), show.cues[0].follow), ("2.5".into(), Some(2.0)));
        assert_eq!(show.cues[0].moves[&21][&Param::Pan], 0.35);
    }

    #[test]
    fn a_show_from_the_first_version_still_opens() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-legacy-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("old.airlight");
        std::fs::write(
            &path,
            r#"{"patch":[{"channel":1,"name":"Spot","kind":"MovingHead","universe":1,"address":1}],"cues":[{"number":"2.5","moves":{"1":{"Intensity":0.5}}}],"output":{"protocol":"Sacn","msc_format":"All"}}"#,
        )
        .unwrap();
        let show = Show::load(&path).unwrap();
        assert_eq!(show.patch[0].kind, FixtureKind::MovingHead);
        assert_eq!(show.cues[0].moves[&1][&Param::Intensity], 0.5);
        assert_eq!((show.output.protocol, show.output.msc_format), (Protocol::Sacn, MscFormat::All));
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
