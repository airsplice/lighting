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

    /// A rate, size or spread: as typed, and whole numbers without a
    /// decimal point.
    pub fn number<S: Serializer>(v: &f32, ser: S) -> Result<S::Ok, S::Error> {
        let v = level(*v);
        if v.fract() == 0.0 && v.abs() < 1e15 { ser.serialize_i64(v as i64) } else { ser.serialize_f64(v) }
    }

    pub fn some_number<S: Serializer>(v: &Option<f32>, ser: S) -> Result<S::Ok, S::Error> {
        match v {
            Some(v) => number(v, ser),
            None => ser.serialize_none(),
        }
    }

    /// A color's red, green and blue, each as `number` writes it.
    pub fn some_numbers<S: Serializer>(v: &Option<[f32; 3]>, ser: S) -> Result<S::Ok, S::Error> {
        struct Number(f32);
        impl serde::Serialize for Number {
            fn serialize<S: Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
                number(&self.0, ser)
            }
        }
        match v {
            Some(v) => ser.collect_seq(v.iter().map(|v| Number(*v))),
            None => ser.serialize_none(),
        }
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
    // One copy at a time: a big show's text and its values are each
    // tens of megabytes.
    let parsed: serde_norway::Value = {
        let text = serde_json::to_string(t)?;
        serde_norway::from_str(&text)?
    };
    Ok(numbered(parsed))
}

/// The show's section as it is written: its version, then the show as
/// `to_plain` has it. The cues, which are nearly all of a big show, are
/// made plain and written one at a time, so a save never holds the whole
/// show a second and a third time over (a day's show of 4 MB on disk was
/// over 200 MB that way).
struct Section<'a>(&'a Show);

impl serde::Serialize for Section<'_> {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeMap};
        let show = self.0;
        let rest = Show { output: show.output.clone(), patch: show.patch.clone(), cues: Vec::new(), types: show.types.clone(), presets: show.presets.clone(), other: show.other.clone(), revision: show.revision };
        let serde_norway::Value::Mapping(rest) = to_plain(&rest).map_err(S::Error::custom)? else { return Err(S::Error::custom("the show is not a mapping")) };
        let mut map = ser.serialize_map(None)?;
        map.serialize_entry("version", &SECTION_VERSION)?;
        for (key, value) in &rest {
            match key.as_str() {
                Some("version") => {}
                Some("cues") => map.serialize_entry(key, &Cues(&show.cues))?,
                _ => map.serialize_entry(key, value)?,
            }
        }
        map.end()
    }
}

struct Cues<'a>(&'a [super::Cue]);

impl serde::Serialize for Cues<'_> {
    fn serialize<S: serde::Serializer>(&self, ser: S) -> Result<S::Ok, S::Error> {
        use serde::ser::{Error, SerializeSeq};
        let mut seq = ser.serialize_seq(Some(self.0.len()))?;
        for cue in self.0 {
            seq.serialize_element(&to_plain(cue).map_err(S::Error::custom)?)?;
        }
        seq.end()
    }
}

fn from_plain<T: serde::de::DeserializeOwned>(section: Mapping) -> Result<T> {
    let json = serde_json::to_value(serde_norway::Value::Mapping(section))?;
    Ok(serde_json::from_value(json)?)
}

impl Show {
    /// Read the show: the `lighting` section of an `.airsplice` file.
    pub fn load(path: &Path) -> Result<Show> {
        let name = path.file_name().map_or_else(|| path.display().to_string(), |n| n.to_string_lossy().into_owned());
        // Only this section is read: see `airsplice_file::read_section`.
        let mut section = match airsplice_file::read_section(path, SECTION).with_context(|| name.clone())? {
            Some(serde_norway::Value::Mapping(map)) => map,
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
        let (show, fixed) = show.checked().map_err(|e| anyhow::anyhow!("{name}: {e}"))?;
        for what in fixed {
            log::warn!("{name}: {what}");
        }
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

    /// Replace this section of the file and write it, holding `lock`
    /// (from before the file is read): another tool saving at the same
    /// moment waits, and then reads what this one wrote. The other
    /// sections are carried over as the text they are, and what the file
    /// had of this show is not read at all.
    fn write_locked(&self, path: &Path, name: &str, _lock: airsplice_file::Lock) -> Result<()> {
        airsplice_file::write_section(path, SECTION, &Section(self)).map_err(|e| match e {
            airsplice_file::Error::Io(_) | airsplice_file::Error::Busy => anyhow::Error::new(e).context(name.to_string()),
            e => anyhow::anyhow!("{name} is not readable as an airsplice file ({e}), so it was left alone"),
        })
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
    fn the_network_interface_is_kept_only_when_one_is_named() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-interface-{}", std::process::id()));
        let path = dir.join("show.airsplice");
        let mut show = Show::demo();
        show.save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("dmx_interface"), "a show that names none is written as before");
        show.output.dmx_interface = "en1".into();
        show.save(&path).unwrap();
        assert!(std::fs::read_to_string(&path).unwrap().contains("  dmx_interface: en1\n"));
        assert_eq!(Show::load(&path).unwrap().output.dmx_interface, "en1");
        // A show from before there was one sends as it always did.
        std::fs::write(&path, "version: 1\nlighting:\n  output:\n    protocol: sacn\n").unwrap();
        assert_eq!(Show::load(&path).unwrap().output.dmx_interface, "");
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
        // This section carries its version; the player's is as it was
        // written, to the letter.
        assert!(text.contains("player:\n  playlist:\n    entries:\n    - intro.mp4\n") && text.contains("lighting:\n  version: 1\n"), "{text}");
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
    fn effects_are_kept_in_the_cue_that_starts_them() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-effects-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("show.airsplice");
        // As a person would write them, with a key from a later version.
        std::fs::write(
            &path,
            "version: 1\nlighting:\n  cues:\n  - number: 1\n    effects:\n    - preset: wave\n      rate: 0.5\n      size: 0.3\n      spread: 1\n      channels: [1, 2, 3]\n      curve: soft\n    - preset: pan_sweep\n      channels: [4, 5]\n      only: [4]\n  - number: 2\n    release:\n      intensity: [2, 3]\n",
        )
        .unwrap();
        let show = Show::load(&path).unwrap();
        let wave = &show.cues[0].effects[0];
        assert_eq!((wave.effect.preset, wave.effect.rate, wave.effect.size, wave.effect.spread, wave.effect.phase), (Preset::Wave, 0.5, 0.3, 1.0, 0.0));
        assert_eq!((wave.effect.channels.clone(), wave.only.clone()), (vec![1, 2, 3], vec![]));
        let sweep = &show.cues[0].effects[1];
        assert_eq!((sweep.effect.preset, sweep.effect.rate, sweep.effect.size, sweep.effect.spread, sweep.only.clone()), (Preset::PanSweep, 1.0, 1.0, 0.0, vec![4]), "what is left out is the default");
        assert_eq!(show.cues[1].release[&Drives::Intensity].iter().copied().collect::<Vec<_>>(), [2, 3]);
        show.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("    effects:\n    - preset: wave\n      rate: 0.5\n      size: 0.3\n      spread: 1\n      channels:\n      - 1\n      - 2\n      - 3\n      curve: soft\n"), "numbers as typed, and the key it does not know kept:\n{text}");
        assert!(text.contains("    - preset: pan_sweep\n      channels:\n      - 4\n      - 5\n      only:\n      - 4\n"), "defaults are left out:\n{text}");
        assert!(text.contains("    release:\n      intensity:\n      - 2\n      - 3\n"), "{text}");
        assert_eq!(Show::load(&path).unwrap(), show);
        // A show with no effects is written as it was before there were any.
        Show::demo().save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(!text.contains("effects") && !text.contains("release"), "{text}");
        // And numbers no effect can have are put in range when read.
        std::fs::write(&path, "version: 1\nlighting:\n  cues:\n  - number: 1\n    effects:\n    - preset: chase\n      rate: 500\n      size: -2\n      channels: [1, 1]\n").unwrap();
        let chase = Show::load(&path).unwrap().cues[0].effects[0].effect.clone();
        assert_eq!((chase.rate, chase.size, chase.channels), (effect::MAX_RATE, 0.0, vec![1]));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn custom_presets_are_kept_in_the_show_and_cues_run_them_by_id() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-presets-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("show.airsplice");
        // As a person would write them, with keys from a later version.
        std::fs::write(
            &path,
            "version: 1\nlighting:\n  cues:\n  - number: 1\n    effects:\n    - preset: 3\n      drives: position\n      rate: 0.25\n      channels: [4, 5]\n  presets:\n  - id: 3\n    name: Sway\n    rate: 0.25\n    size: 0.2\n    zoom:\n    - at: 0\n    pan:\n    - at: 0.25\n      value: 1\n    - at: 0.75\n      value: -0.5\n      curve: linear\n      ease: 2\n    color:\n    - at: 0\n      color: [1, 0.5, 0]\n      curve: step\n    tilt: []\n",
        )
        .unwrap();
        let show = Show::load(&path).unwrap();
        let sway = &show.presets[0];
        assert_eq!((sway.id, sway.name.as_str(), sway.rate, sway.size, sway.spread), (3, "Sway", 0.25, 0.2, 0.0));
        assert_eq!(sway.tracks.keys().copied().collect::<Vec<_>>(), [Track::Color, Track::Pan, Track::Tilt]);
        let pan = &sway.tracks[&Track::Pan];
        assert_eq!((pan[0].at, pan[0].value, pan[0].curve), (0.25, custom::Value::Level(1.0), Curve::Smooth));
        assert_eq!((pan[1].at, pan[1].value, pan[1].curve), (0.75, custom::Value::Level(-0.5), Curve::Linear));
        assert_eq!(sway.tracks[&Track::Color][0].value, custom::Value::Color([1.0, 0.5, 0.0]));
        assert_eq!(show.cues[0].effects[0].effect.preset, Preset::Custom(3, Drives::Position));
        show.save(&path).unwrap();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.contains("    - preset: 3\n      drives: position\n      rate: 0.25\n      channels:\n      - 4\n      - 5\n"), "by id, a number, with what it drives:\n{text}");
        assert!(
            text.contains("  presets:\n  - id: 3\n    name: Sway\n    rate: 0.25\n    size: 0.2\n    color:\n    - at: 0\n      color:\n      - 1\n      - 0.5\n      - 0\n      curve: step\n    pan:\n    - at: 0.25\n      value: 1\n    - at: 0.75\n      value: -0.5\n      curve: linear\n      ease: 2\n    tilt: []\n    zoom:\n    - at: 0\n"),
            "numbers as typed, defaults left out, and keys it does not know kept:\n{text}"
        );
        assert_eq!(Show::load(&path).unwrap(), show);
        // A show with none is written as it was before there were any.
        Show::demo().save(&path).unwrap();
        assert!(!std::fs::read_to_string(&path).unwrap().contains("presets"));
        // Numbers no preset can have are put right when read, a custom
        // preset's effect says what it drives, and a cue that starts one
        // the show does not have is left to do nothing.
        std::fs::write(&path, "version: 1\nlighting:\n  cues:\n  - number: 1\n    effects:\n    - preset: 8\n      drives: intensity\n      channels: [1]\n  presets:\n  - id: 3\n    name: Sway\n    rate: 500\n    intensity:\n    - at: 7\n      value: -30\n    - at: 0.5\n      value: 0.5\n    - at: 0.2\n      color: [1, 1, 1]\n").unwrap();
        let show = Show::load(&path).unwrap();
        assert_eq!(show.presets[0].rate, effect::MAX_RATE);
        assert_eq!(show.presets[0].tracks[&Track::Intensity], [Point::level(0.5, 0.5, Curve::Smooth), Point::level(1.0, -1.0, Curve::Smooth)]);
        assert_eq!((show.cues[0].effects.len(), show.missing_presets().len()), (1, 1));
        std::fs::write(&path, "version: 1\nlighting:\n  cues:\n  - number: 1\n    effects:\n    - preset: 3\n      channels: [1]\n").unwrap();
        assert!(format!("{:#}", Show::load(&path).unwrap_err()).contains("must say what it drives"));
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
        let circle = &show.cues[0].effects[0].effect;
        assert_eq!((circle.preset, circle.rate, circle.size, circle.spread, circle.channels.clone()), (Preset::Circle, 0.25, 0.1, 0.0, vec![21]));
        assert_eq!(show.cues[0].release[&Drives::Intensity].iter().copied().collect::<Vec<_>>(), [21]);
        let breathe = &show.presets[0];
        assert_eq!((breathe.id, breathe.name.as_str(), breathe.rate, breathe.size), (1, "Breathe", 0.5, 0.2));
        assert_eq!(breathe.tracks[&Track::Intensity], [Point::level(0.25, 1.0, Curve::Smooth), Point::level(0.75, -1.0, Curve::Linear)]);
        assert_eq!(show.cues[0].effects[1].effect.preset, Preset::Custom(1, Drives::Intensity));
        assert!(show.clone().checked().unwrap().1.is_empty(), "nothing in it to put right");
    }

    #[test]
    fn opens_its_part_of_the_whole_show_and_keeps_the_rest() {
        // The whole show in airsplice-file's README, as every tool reads it.
        let readme = airsplice_file::README;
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

#[cfg(test)]
mod piecewise {
    use super::*;

    #[test]
    fn a_show_written_a_cue_at_a_time_is_the_show_written_whole() {
        let mut shows = vec![Show::default(), Show::demo()];
        let mut odd = Show::demo();
        odd.other.insert("version".into(), 7.into());
        odd.other.insert("later".into(), "kept".into());
        shows.push(odd);
        for show in shows {
            let serde_norway::Value::Mapping(whole) = to_plain(&show).unwrap() else { panic!("a mapping") };
            let whole = serde_norway::to_string(&airsplice_file::with_section_version(SECTION_VERSION, whole)).unwrap();
            assert_eq!(serde_norway::to_string(&Section(&show)).unwrap(), whole);
        }
    }
}
