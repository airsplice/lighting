//! The fixture library: the console's own types (and the kinds shows saved
//! before there was a library refer to), the Open Fixture Library that
//! ships with it, and types made in the fixture editor or imported from
//! GDTF files on this computer, kept one JSON file each in the fixtures
//! folder beside the working show.

use std::path::{Path, PathBuf};
use std::sync::{Arc, OnceLock};

use airsplice_fixture::hue::Hue as Part;
use airsplice_fixture::{Address, Attribute, Control, FixtureType, Mode, Protocol, Range, gdtf, library};

/// The console's own types' keys start with this.
pub const OWN_PREFIX: &str = "airsplice/";

/// airsplice-player's DMX personality, with control, intensity and volume
/// switched on and a one-channel clip select.
pub const PLAYER: &str = "airsplice/player";

/// A Philips Hue light, with a mode for each kind there is.
pub const HUE: &str = "airsplice/hue";
/// Its modes.
pub const HUE_COLOR: &str = "Color";
pub const HUE_AMBIANCE: &str = "White ambiance";
pub const HUE_WHITE: &str = "White";

fn hue_type() -> FixtureType {
    use Attribute::*;
    let control = |name: &str, attribute, part| Control { name: name.into(), attribute, address: Address::Hue(part), default: 0, ranges: Vec::new(), other: Default::default() };
    let intensity = || control("Intensity", Intensity, Part::Brightness);
    // Warm white (2700 K) with nothing set, as a lamp gives.
    let temperature = Control { default: 130, ..control("Color temperature", ColorTemperature, Part::Temperature) };
    let mode = |name: &str, controls| Mode { name: name.into(), protocol: Protocol::Hue, controls, other: Default::default() };
    FixtureType {
        key: HUE.into(),
        manufacturer: "Philips".into(),
        model: "Hue light".into(),
        modes: vec![
            mode(HUE_COLOR, vec![intensity(), control("Red", Red, Part::Red), control("Green", Green, Part::Green), control("Blue", Blue, Part::Blue)]),
            mode(HUE_AMBIANCE, vec![intensity(), temperature]),
            mode(HUE_WHITE, vec![intensity()]),
        ],
        other: Default::default(),
    }
}

fn dmx_type(key: &str, manufacturer: &str, model: &str, controls: Vec<Control>) -> FixtureType {
    let n = controls.iter().filter_map(|c| match &c.address {
        airsplice_fixture::Address::Dmx(ch) => ch.iter().max().copied(),
        _ => None,
    });
    let channels = n.max().unwrap_or(1);
    FixtureType {
        key: key.into(),
        manufacturer: manufacturer.into(),
        model: model.into(),
        modes: vec![Mode { name: format!("{channels} {}", if channels == 1 { "channel" } else { "channels" }), protocol: Protocol::Dmx, controls, other: Default::default() }],
        other: Default::default(),
    }
}

fn full(mut c: Control) -> Control {
    c.default = c.steps();
    c
}

/// The console's own types: simple dimmers and LEDs, a moving head,
/// airsplice-player and Philips Hue lights.
pub fn builtin() -> Vec<FixtureType> {
    use Attribute::*;
    let rgb = || vec![Control::dmx("Red", Red, vec![1]), Control::dmx("Green", Green, vec![2]), Control::dmx("Blue", Blue, vec![3])];
    let mut control = Control::dmx("Control", MediaControl, vec![2]);
    // airsplice-player's control ranges, as its settings list them.
    control.ranges = [("Playlist", 0, 9), ("Once, hold", 10, 49), ("Loop", 50, 89), ("Once, black", 90, 129), ("Pause", 130, 169), ("Stop", 170, 209)]
        .into_iter()
        .map(|(label, from, to)| Range { from, to, label: label.into(), other: Default::default() })
        .collect();
    vec![
        dmx_type("airsplice/dimmer", "", "Dimmer", vec![Control::dmx("Intensity", Intensity, vec![1])]),
        dmx_type("airsplice/rgb", "", "RGB LED", rgb()),
        dmx_type(
            "airsplice/rgb-dimmer",
            "",
            "RGB LED with dimmer",
            vec![Control::dmx("Intensity", Intensity, vec![1]), Control::dmx("Red", Red, vec![2]), Control::dmx("Green", Green, vec![3]), Control::dmx("Blue", Blue, vec![4])],
        ),
        dmx_type("airsplice/rgbw", "", "RGBW LED", {
            let mut c = rgb();
            c.push(Control::dmx("White", White, vec![4]));
            c
        }),
        dmx_type(
            "airsplice/moving-head",
            "",
            "Moving head",
            vec![
                Control::dmx("Pan", Pan, vec![1, 2]),
                Control::dmx("Tilt", Tilt, vec![3, 4]),
                Control::dmx("Intensity", Intensity, vec![5]),
                Control::dmx("Red", Red, vec![6]),
                Control::dmx("Green", Green, vec![7]),
                Control::dmx("Blue", Blue, vec![8]),
            ],
        ),
        dmx_type(PLAYER, "Airsplice", "Player", vec![Control::dmx("Clip", Clip, vec![1]), control, Control::dmx("Intensity", Intensity, vec![3]), full(Control::dmx("Volume", Volume, vec![4]))]),
        hue_type(),
    ]
}

/// The name new fixtures of a type get, before their number.
pub fn default_name(t: &FixtureType) -> String {
    match t.key.as_str() {
        "airsplice/rgb" | "airsplice/rgb-dimmer" | "airsplice/rgbw" => "Wash".into(),
        "airsplice/moving-head" => "Spot".into(),
        _ => t.model.clone(),
    }
}

/// What to know before patching one, if anything.
pub fn note(t: &FixtureType) -> Option<&'static str> {
    (t.key == PLAYER).then_some("In the player's DMX settings, switch on Control, Intensity and Volume, with a one-channel clip select.")
}

/// Where a type comes from, as the library shows it.
pub fn source_label(key: &str) -> &'static str {
    if key.starts_with(OWN_PREFIX) {
        "Built in"
    } else if key.starts_with("ofl/") {
        "OFL"
    } else if key.starts_with("gdtf/") {
        "GDTF"
    } else {
        "Made here"
    }
}

/// A search result.
#[derive(Clone, Debug, PartialEq)]
pub struct Found {
    pub key: String,
    pub title: String,
}

/// The Open Fixture Library's types, once they have been read.
type Ofl = Arc<OnceLock<Vec<FixtureType>>>;

/// The Open Fixture Library that ships with the console: read once for the
/// life of the program, on a thread of its own started when the first
/// library is made, since inflating and parsing it takes a moment that
/// launch must not wait for.
fn shipped() -> Ofl {
    static SHIPPED: OnceLock<Ofl> = OnceLock::new();
    SHIPPED
        .get_or_init(|| {
            let ofl = Ofl::default();
            let theirs = ofl.clone();
            // Without the thread it is read the first time a type is asked for.
            let _ = std::thread::Builder::new().name("fixture-library".into()).spawn(move || {
                theirs.get_or_init(library::ofl);
            });
            ofl
        })
        .clone()
}

pub struct Library {
    builtin: Vec<FixtureType>,
    /// Read off the window's thread; searched once it is there.
    ofl: Ofl,
    /// A search was made before the Open Fixture Library was read.
    partial: bool,
    /// Made or imported here, sorted by title.
    own: Vec<FixtureType>,
    dir: Option<PathBuf>,
}

impl Library {
    /// The types kept in `dir`; none, and nothing saved, without one.
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self::with_ofl(dir, shipped())
    }

    /// `new`, with the Open Fixture Library from `ofl` once it is there.
    fn with_ofl(dir: Option<PathBuf>, ofl: Ofl) -> Self {
        let mut own = Vec::new();
        if let Some(entries) = dir.as_deref().and_then(|d| std::fs::read_dir(d).ok()) {
            for e in entries.flatten() {
                let path = e.path();
                if path.extension().is_some_and(|x| x == "json")
                    && let Ok(bytes) = std::fs::read(&path)
                {
                    match serde_json::from_slice::<FixtureType>(&bytes) {
                        Ok(t) => own.push(t),
                        Err(err) => log::warn!("ignoring fixture type {}: {err}", path.display()),
                    }
                }
            }
        }
        let mut lib = Library { builtin: builtin(), ofl, partial: false, own, dir };
        lib.sort();
        lib
    }

    fn sort(&mut self) {
        self.own.sort_by_key(|t| t.title().to_lowercase());
    }

    /// The Open Fixture Library, read here if its thread has not yet: for
    /// a type asked for by key, which is one a search found (so it is
    /// there) or one the show already has.
    fn ofl(&self) -> &[FixtureType] {
        self.ofl.get_or_init(library::ofl)
    }

    /// Whether the Open Fixture Library has been read since a search that
    /// went without it, once: that search is worth making again.
    pub fn arrived(&mut self) -> bool {
        let arrived = self.partial && self.ofl.get().is_some();
        self.partial &= !arrived;
        arrived
    }

    /// Wait until the Open Fixture Library has been read (tests).
    #[cfg(test)]
    pub fn wait_for_ofl(&self) {
        self.ofl();
    }

    /// Types whose title has every word of `query` (all of them when it is
    /// empty): the console's own first, then this computer's, then the
    /// Open Fixture Library's; titles starting with the query before the
    /// rest. Until the Open Fixture Library has been read, without it:
    /// `arrived` says when to search again.
    pub fn search(&mut self, query: &str) -> Vec<Found> {
        let words: Vec<String> = query.split_whitespace().map(str::to_lowercase).collect();
        let ofl = self.ofl.get().map_or(&[][..], Vec::as_slice);
        self.partial = ofl.is_empty();
        let first = words.first().cloned().unwrap_or_default();
        let mut found: Vec<(bool, usize, Found)> = self
            .builtin
            .iter()
            .chain(&self.own)
            .chain(ofl)
            .enumerate()
            .filter_map(|(i, t)| {
                let title = t.title();
                let lower = title.to_lowercase();
                words.iter().all(|w| lower.contains(w.as_str())).then(|| {
                    let starts = lower.split_whitespace().any(|word| word.starts_with(&first));
                    (!starts, i, Found { key: t.key.clone(), title })
                })
            })
            .collect();
        found.sort_by_key(|(later, i, _)| (*later, *i));
        found.into_iter().map(|(_, _, f)| f).collect()
    }

    pub fn get(&self, key: &str) -> Option<FixtureType> {
        if let Some(t) = self.builtin.iter().chain(&self.own).find(|t| t.key == key) {
            return Some(t.clone());
        }
        self.ofl().iter().find(|t| t.key == key).cloned()
    }

    /// Made or imported here (so it can be edited in place and deleted).
    pub fn is_own(&self, key: &str) -> bool {
        self.own.iter().any(|t| t.key == key)
    }

    /// Keep `t` (replacing one with its key) and write it to the folder.
    pub fn save(&mut self, t: FixtureType) -> Result<(), String> {
        if let Some(dir) = &self.dir {
            std::fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
            let path = dir.join(file_name(&t.key));
            let json = serde_json::to_vec_pretty(&t).map_err(|e| e.to_string())?;
            let tmp = path.with_extension("json.tmp");
            std::fs::write(&tmp, json).and_then(|()| std::fs::rename(&tmp, &path)).map_err(|e| format!("{}: {e}", path.display()))?;
        }
        match self.own.iter_mut().find(|o| o.key == t.key) {
            Some(o) => *o = t,
            None => self.own.push(t),
        }
        self.sort();
        Ok(())
    }

    pub fn delete(&mut self, key: &str) {
        self.own.retain(|t| t.key != key);
        if let Some(dir) = &self.dir {
            let _ = std::fs::remove_file(dir.join(file_name(key)));
        }
    }

    /// Convert a GDTF file and keep it: its key, and what of it could not
    /// be used.
    pub fn import_gdtf(&mut self, path: &Path) -> Result<(String, Vec<String>), String> {
        let (t, dropped) = Self::read_gdtf(path)?;
        let key = t.key.clone();
        self.save(t)?;
        Ok((key, dropped))
    }

    /// Read and convert a GDTF file, without keeping it: the slow part of
    /// an import (it inflates the archive and parses its XML), which needs
    /// no library and so can run off the UI thread. `keep_gdtf` keeps it.
    pub fn read_gdtf(path: &Path) -> Result<(FixtureType, Vec<String>), String> {
        let bytes = std::fs::read(path).map_err(|e| e.to_string())?;
        let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("fixture.gdtf");
        gdtf::convert(name, &bytes)
    }

    /// A key for a new type made here, not used by any other.
    pub fn new_key(&self) -> String {
        loop {
            let n: u64 = std::hash::BuildHasher::hash_one(&std::collections::hash_map::RandomState::new(), std::time::SystemTime::now());
            let key = format!("own/{:08x}", n as u32);
            if !self.own.iter().any(|t| t.key == key) {
                return key;
            }
        }
    }
}

/// A key as a file name: `own/1a2b3c4d` as `own-1a2b3c4d.json`.
fn file_name(key: &str) -> String {
    let safe: String = key.chars().map(|c| if c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.' | '@') { c } else { '-' }).collect();
    format!("{safe}.json")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_built_in_types_are_sound() {
        let types = builtin();
        let footprint = |key: &str| types.iter().find(|t| t.key == key).unwrap().modes[0].footprint();
        assert_eq!(footprint("airsplice/moving-head"), 8);
        assert_eq!(footprint("airsplice/rgbw"), 4);
        assert!(types.iter().all(|t| t.problem().is_none()));
        let player = types.iter().find(|t| t.key == PLAYER).unwrap();
        let control = player.modes[0].control("Control").unwrap();
        // airsplice-player's control ranges, as its settings list them.
        let ranges: Vec<_> = control.ranges.iter().map(|r| (r.from, r.to)).collect();
        assert_eq!(ranges, [(0, 9), (10, 49), (50, 89), (90, 129), (130, 169), (170, 209)]);
        assert_eq!(player.modes[0].control("Volume").unwrap().default, 255, "full volume with nothing set");
    }

    #[test]
    fn types_are_found_by_name_and_kept_here() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-fixtures-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::new(Some(dir.clone()));
        lib.wait_for_ofl();
        let found = lib.search("dimmer pack");
        assert_eq!(found[0].key, "ofl/generic/4-channel-dimmer-pack");
        assert_eq!(lib.search("")[0].key, "airsplice/dimmer", "the console's own first");
        let mut t = lib.get("airsplice/dimmer").unwrap();
        t.key = lib.new_key();
        t.model = "Zebra".into();
        lib.save(t.clone()).unwrap();
        let mut again = Library::new(Some(dir.clone()));
        assert!(again.is_own(&t.key));
        assert_eq!(again.search("zebra")[0].key, t.key);
        again.delete(&t.key);
        assert!(!Library::new(Some(dir.clone())).is_own(&t.key));
        assert_eq!((source_label("ofl/a/b"), source_label(PLAYER), source_label("own/1")), ("OFL", "Built in", "Made here"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// Why the types made here are not kept through
    /// `airsplice_file::store::Store`, as the console's other files are: a
    /// type keeps every key it does not know, at the top as well, and the
    /// store takes a top-level `version` key as its own.
    #[test]
    fn a_types_own_version_key_is_kept_which_the_shared_store_would_take() {
        use airsplice_file::store::{Loaded, Store};
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-type-version-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = builtin().remove(0);
        t.key = "own/0000beef".into();
        t.other.insert("version".into(), serde_json::json!("2.1"));
        t.modes[0].other.insert("dali".into(), serde_json::json!({"address": 4}));
        let path = dir.join(file_name(&t.key));
        // The library reads it and writes it back with both.
        std::fs::write(&path, serde_json::to_vec(&t).unwrap()).unwrap();
        let mut lib = Library::with_ofl(Some(dir.clone()), Ofl::default());
        assert_eq!(lib.get(&t.key).as_ref(), Some(&t));
        lib.save(t.clone()).unwrap();
        assert_eq!(Library::with_ofl(Some(dir.clone()), Ofl::default()).get(&t.key), Some(t.clone()));
        // The store reads the type's key as the file's version and sets the
        // file aside, and will not write a type that has one.
        let store = Store::new(&path, 1);
        assert!(matches!(store.load::<FixtureType>(), Loaded::SetAside(_)), "the store took the type's version for its own");
        assert!(store.save(&t).is_err(), "the store refuses a document with a version key of its own");
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn a_search_does_not_wait_for_the_open_fixture_library() {
        let ofl = Ofl::default();
        let mut lib = Library::with_ofl(None, ofl.clone());
        // Not read yet: the console's own types are found, and nothing waits.
        assert!(lib.search("dimmer").iter().all(|f| f.key.starts_with(OWN_PREFIX)));
        assert!(ofl.get().is_none(), "the search did not read it");
        assert!(!lib.arrived());
        let _ = ofl.set(library::ofl());
        assert!(lib.arrived(), "now worth searching again");
        assert!(!lib.arrived(), "said once");
        assert_eq!(lib.search("dimmer pack")[0].key, "ofl/generic/4-channel-dimmer-pack");
        assert!(!lib.arrived(), "a search with it has nothing more to wait for");
    }
}
