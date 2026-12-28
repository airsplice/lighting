//! The fixture library: the console's own types (and the kinds shows saved
//! before there was a library refer to), the Open Fixture Library that
//! ships with it, and types made in the fixture editor or imported from
//! GDTF files on this computer, kept one JSON file each in the fixtures
//! folder beside the working show, through `airsplice_file::store::Store`
//! as the console's other kept files are. A type keeps every key it does
//! not know, a `version` of its own among them, so the store keeps its
//! version under `kept_version` (`VERSION_KEY`).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc;
use std::sync::{Arc, Mutex, OnceLock};

use airsplice_file::store::Loaded;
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

/// The key a type's file keeps the store's version under: not `version`,
/// which may be the type's own.
pub const VERSION_KEY: &str = "kept_version";

/// The store a type's file is kept through.
fn store(path: &Path) -> airsplice_file::store::Store {
    airsplice_file::store::Store::new(path, crate::kept::VERSION).keyed(VERSION_KEY)
}

/// A type's file, as the store reads it: the store's key is dropped, so it
/// is not kept as a key the type does not know and written twice.
fn read_type(_version: u64, bytes: &[u8]) -> Result<FixtureType, String> {
    let mut t: FixtureType = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
    t.other.remove(VERSION_KEY);
    Ok(t)
}

/// What the fixture types' writer is asked to do, in order.
enum Write {
    Save(PathBuf, Box<FixtureType>),
    Delete(PathBuf),
}

/// What the writer and the library share: how many writes are waiting or
/// under way, how many were made, and what went wrong, to be said.
#[derive(Default)]
pub struct Writes {
    pending: AtomicUsize,
    written: AtomicUsize,
    problems: Mutex<Vec<String>>,
}

impl crate::kept::Busy for Writes {
    fn idle(&self) -> bool {
        self.pending.load(Ordering::Acquire) == 0
    }

    fn written(&self) -> usize {
        self.written.load(Ordering::Acquire)
    }
}

/// The writer of the types made here: a thread, started at the first
/// write, that writes and deletes their files in the order asked, so the
/// window never waits for a sync.
struct Writer {
    send: Option<mpsc::Sender<Write>>,
    writes: Arc<Writes>,
}

impl Writer {
    fn ask(&mut self, write: Write) {
        if self.send.is_none() {
            let (send, take) = mpsc::channel::<Write>();
            let writes = self.writes.clone();
            let started = std::thread::Builder::new().name("fixture-types".into()).spawn(move || {
                for write in take {
                    let (path, done) = match &write {
                        Write::Save(path, t) => (path, store(path).save(&**t)),
                        Write::Delete(path) => (path, std::fs::remove_file(path).or_else(|e| if e.kind() == std::io::ErrorKind::NotFound { Ok(()) } else { Err(e) })),
                    };
                    if let Err(e) = done {
                        log::warn!("fixture type {}: {e}", path.display());
                        writes.problems.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("The fixture type {} was not kept: {e}", path.display()));
                    }
                    writes.written.fetch_add(1, Ordering::AcqRel);
                    writes.pending.fetch_sub(1, Ordering::AcqRel);
                }
            });
            if started.is_ok() {
                self.send = Some(send);
            }
        }
        self.writes.pending.fetch_add(1, Ordering::AcqRel);
        let unsent = match &self.send {
            Some(send) => send.send(write).err().map(|e| e.0),
            None => Some(write),
        };
        // No thread: written here rather than not at all.
        if let Some(write) = unsent {
            if let Write::Save(path, t) = write
                && let Err(e) = store(&path).save(&*t)
            {
                self.writes.problems.lock().unwrap_or_else(std::sync::PoisonError::into_inner).push(format!("The fixture type {} was not kept: {e}", path.display()));
            }
            self.writes.pending.fetch_sub(1, Ordering::AcqRel);
        }
    }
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
    writer: Writer,
}

impl Library {
    /// The types kept in `dir`; none, and nothing saved, without one.
    pub fn new(dir: Option<PathBuf>) -> Self {
        Self::with_ofl(dir, shipped())
    }

    /// `new`, with the Open Fixture Library from `ofl` once it is there.
    fn with_ofl(dir: Option<PathBuf>, ofl: Ofl) -> Self {
        let mut own = Vec::new();
        let writes = Arc::new(Writes::default());
        if let Some(entries) = dir.as_deref().and_then(|d| std::fs::read_dir(d).ok()) {
            let mut paths: Vec<PathBuf> = entries.flatten().map(|e| e.path()).collect();
            paths.sort();
            for path in paths {
                let name = path.file_name().map_or_else(String::new, |n| n.to_string_lossy().into_owned());
                // Set aside before: the operator's to look at, not types.
                if !name.ends_with(".json") || name.contains(".rejected") || name.starts_with('.') {
                    continue;
                }
                let loaded = match store(&path).load_with(read_type) {
                    Loaded::Read(t) => Loaded::Read(Some(t)),
                    Loaded::Missing => Loaded::Missing,
                    Loaded::SetAside(aside) => Loaded::SetAside(aside),
                };
                // One that cannot be read, or is from a newer version, is
                // set aside and said on screen at the console's next tick.
                let (t, problem) = crate::kept::read(loaded, &format!("The fixture type {name}"));
                own.extend(t);
                writes.problems.lock().unwrap_or_else(std::sync::PoisonError::into_inner).extend(problem);
            }
        }
        let mut lib = Library { builtin: builtin(), ofl, partial: false, own, dir, writer: Writer { send: None, writes } };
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
    /// The file is written by the library's writer thread, after what was
    /// asked before: a failure to write it is said by `take_problems`.
    pub fn save(&mut self, t: FixtureType) -> Result<(), String> {
        if let Some(dir) = &self.dir {
            self.writer.ask(Write::Save(dir.join(file_name(&t.key)), Box::new(t.clone())));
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
            self.writer.ask(Write::Delete(dir.join(file_name(key))));
        }
    }

    /// The writer's state, to wait for it at quit.
    pub fn writes(&self) -> Arc<dyn crate::kept::Busy> {
        self.writer.writes.clone()
    }

    /// Why types handed to `save` since last asked were not written.
    pub fn take_problems(&self) -> Vec<String> {
        std::mem::take(&mut *self.writer.writes.problems.lock().unwrap_or_else(std::sync::PoisonError::into_inner))
    }

    /// Wait, up to five seconds, until everything asked has been written (tests).
    #[cfg(test)]
    pub fn flush(&self) {
        let until = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while self.writer.writes.pending.load(Ordering::Acquire) > 0 && std::time::Instant::now() < until {
            std::thread::sleep(std::time::Duration::from_millis(1));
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
        lib.flush();
        let mut again = Library::new(Some(dir.clone()));
        assert!(again.is_own(&t.key));
        assert_eq!(again.search("zebra")[0].key, t.key);
        again.delete(&t.key);
        again.flush();
        assert!(!Library::new(Some(dir.clone())).is_own(&t.key));
        assert_eq!((source_label("ofl/a/b"), source_label(PLAYER), source_label("own/1")), ("OFL", "Built in", "Made here"));
        let _ = std::fs::remove_dir_all(dir);
    }

    /// A type keeps every key it does not know, a `version` of its own
    /// among them, so the store keeps its version under `kept_version`.
    #[test]
    fn a_types_own_version_key_is_kept_beside_the_stores_and_a_bad_file_is_set_aside() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-type-version-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let mut t = builtin().remove(0);
        t.key = "own/0000beef".into();
        t.other.insert("version".into(), serde_json::json!("2.1"));
        t.modes[0].other.insert("dali".into(), serde_json::json!({"address": 4}));
        let path = dir.join(file_name(&t.key));
        // A file from before the store, with only the type's own version.
        std::fs::write(&path, serde_json::to_vec(&t).unwrap()).unwrap();
        let mut lib = Library::with_ofl(Some(dir.clone()), Ofl::default());
        assert_eq!(lib.get(&t.key).as_ref(), Some(&t), "read as version 1, its own version kept");
        lib.save(t.clone()).unwrap();
        lib.flush();
        let text = std::fs::read_to_string(&path).unwrap();
        assert!(text.starts_with("{\n  \"kept_version\": 1,") && text.contains("\"version\": \"2.1\"") && text.matches("kept_version").count() == 1, "{text}");
        let lib = Library::with_ofl(Some(dir.clone()), Ofl::default());
        assert_eq!(lib.get(&t.key), Some(t.clone()), "the store's key is not taken as the type's");
        assert!(lib.take_problems().is_empty());
        // One that cannot be read is set aside and said, and not read as a
        // type the next time.
        std::fs::write(dir.join("own-broken.json"), b"{ not json").unwrap();
        std::fs::write(dir.join("own-newer.json"), br#"{"kept_version": 9, "key": "own/newer"}"#).unwrap();
        let lib = Library::with_ofl(Some(dir.clone()), Ofl::default());
        let problems = lib.take_problems();
        assert_eq!(problems.len(), 2, "{problems:?}");
        assert!(problems.iter().all(|p| p.contains("set aside as own-")), "{problems:?}");
        let mut names: Vec<String> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        names.sort();
        assert_eq!(names, ["own-0000beef.json", "own-broken.rejected.json", "own-newer.rejected.json"]);
        let again = Library::with_ofl(Some(dir.clone()), Ofl::default());
        assert!(again.take_problems().is_empty(), "what was set aside is skipped");
        assert!(again.is_own(&t.key));
        let _ = std::fs::remove_dir_all(dir);
    }

    #[test]
    fn types_are_written_off_the_callers_thread_whole_and_a_failure_is_said() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-type-writes-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut lib = Library::with_ofl(Some(dir.clone()), Ofl::default());
        let mut t = builtin().remove(0);
        t.key = "own/00000001".into();
        lib.save(t.clone()).unwrap();
        assert!(lib.is_own(&t.key), "in the library at once");
        lib.flush();
        assert!(lib.writes().idle() && lib.writes().written() == 1);
        let names: Vec<_> = std::fs::read_dir(&dir).unwrap().map(|e| e.unwrap().file_name().into_string().unwrap()).collect();
        assert_eq!(names, ["own-00000001.json"], "no temporary file left behind");
        assert!(lib.take_problems().is_empty());
        // Where the folder is a file: not written, and said.
        let blocked = dir.join("blocked");
        std::fs::write(&blocked, b"a file").unwrap();
        let mut lib = Library::with_ofl(Some(blocked.join("fixtures")), Ofl::default());
        lib.save(t).unwrap();
        lib.flush();
        assert_eq!(lib.take_problems().len(), 1);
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
