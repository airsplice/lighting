//! Philips Hue: the bridges this computer is paired with, pairing with
//! another, and choosing lights to patch.
//!
//! A bridge's key lets whoever has it control the lights, so it is kept
//! beside the working show, for this user alone, and never in a show: a
//! show names its bridge and lights, and plays on any computer paired with
//! that bridge.

use airsplice_file::store::{Loaded, Store};
use airsplice_fixture::Destination;
use serde::{Deserialize, Serialize};

use super::*;
use crate::kept;
use crate::output::hue::{Area, Bridge, Kind, Light, Pairing, Progress, parse_host};
use crate::show::library;

/// The paired bridges, and what is being done about them.
#[derive(Default)]
pub struct Bridges {
    /// Where they are kept; none in tests that keep nothing.
    store: Option<Store>,
    /// Why the bridges kept last time were not used, for the notice.
    pub problem: Option<String>,
    pub paired: Vec<Bridge>,
    /// Their lights, by bridge, as last looked.
    pub lights: Vec<(String, Light)>,
    /// Their entertainment areas, likewise.
    pub areas: Vec<(String, Area)>,
    /// The address typed for a bridge to pair.
    pub host: String,
    pairing: Option<Pairing>,
    /// How pairing is going, or how it ended, and whether it failed.
    pub status: Option<(String, bool)>,
}

/// What `hue.json` holds, beside its version.
#[derive(Default, Deserialize)]
#[serde(default)]
struct Kept {
    bridges: Vec<Bridge>,
}

/// The same, as it is written.
#[derive(Serialize)]
struct Keeping<'a> {
    bridges: &'a [Bridge],
}

/// The bridges kept in `store`. Before kept files named their version this
/// one was a bare list of bridges: the store hands that over as version 1
/// like any other, and it is written back as an object the next time the
/// bridges are kept.
fn read(store: &Store) -> Loaded<Vec<Bridge>> {
    store.load_with(|_, bytes| {
        if bytes.iter().find(|b| !b.is_ascii_whitespace()) == Some(&b'[') {
            return serde_json::from_slice(bytes).map_err(|e| e.to_string());
        }
        serde_json::from_slice::<Kept>(bytes).map(|kept| kept.bridges).map_err(|e| e.to_string())
    })
}

impl Bridges {
    /// Those kept beside the working show at `store`. A file that cannot
    /// be read, or that a newer version wrote, is set aside with its keys,
    /// not taken as no bridges and written over at the next pairing.
    pub fn open(store: Option<&Path>) -> Self {
        let store = store.and_then(Path::parent).map(|d| Store::new(d.join("hue.json"), kept::VERSION).private());
        let (paired, problem) = match store.as_ref().map(read) {
            Some(Loaded::Read(paired)) => (paired, None),
            Some(Loaded::Missing) | None => (Vec::new(), None),
            Some(Loaded::SetAside(aside)) => {
                let notice = aside.notice("The list of paired Hue bridges");
                log::warn!("{notice}");
                (Vec::new(), Some(notice))
            }
        };
        Bridges { store, paired, problem, ..Bridges::default() }
    }

    /// The file holds the bridges' keys, so its store is a private one:
    /// it and its temporary file are readable by this user alone.
    fn keep(&self) -> Result<(), String> {
        let Some(store) = &self.store else { return Ok(()) };
        store.save(&Keeping { bridges: &self.paired }).map_err(|e| format!("{}: {e}", store.path().display()))
    }

    /// Keep `bridge`, in place of what was known of it. Paired again, it
    /// is connected to as it was.
    fn put(&mut self, bridge: Bridge) -> Result<(), String> {
        match self.paired.iter_mut().find(|b| b.id == bridge.id) {
            Some(b) => *b = Bridge { area: bridge.area.or(b.area.take()), ..bridge },
            None => self.paired.push(bridge),
        }
        self.keep()
    }

    /// Pairing started, or why it could not.
    pub fn pairing_started(&mut self, started: Result<Pairing, String>) {
        match started {
            Ok(p) => {
                self.pairing = Some(p);
                self.status = Some(("Connecting".into(), false));
            }
            Err(e) => self.status = Some((e, true)),
        }
    }

    /// Paired with `bridge`: kept, and said.
    pub fn paired_with(&mut self, bridge: Bridge) {
        self.status = Some((format!("Paired with {}", bridge.name), false));
        if let Err(e) = self.put(bridge) {
            self.status = Some((format!("Paired until you quit, but not saved: {e}"), true));
        }
        self.host.clear();
    }

    /// Take in how pairing is going: whether there was anything to show,
    /// and whether a bridge was paired.
    pub fn step_pairing(&mut self) -> (bool, bool) {
        match self.pairing.as_ref().map(Pairing::progress) {
            Some(Progress::Button) => {
                let status = Some(("Press the round button on the bridge".to_string(), false));
                let news = self.status != status;
                self.status = status;
                (news, false)
            }
            Some(Progress::Done(bridge)) => {
                self.pairing = None;
                self.paired_with(bridge);
                (true, true)
            }
            Some(Progress::Failed(e)) => {
                self.pairing = None;
                self.status = Some((format!("Not paired: {e}"), true));
                (true, false)
            }
            Some(Progress::Connecting) | None => (false, false),
        }
    }

    /// Forget a bridge, its lights and areas.
    pub fn forget(&mut self, id: &str) -> Result<(), String> {
        self.paired.retain(|b| b.id != id);
        self.lights.retain(|(b, _)| b != id);
        self.areas.retain(|(b, _)| b != id);
        self.keep()
    }

    /// Stream to one of a bridge's entertainment areas, or to none; false
    /// if the bridge is not paired.
    pub fn set_area(&mut self, id: &str, area: Option<String>) -> Result<bool, String> {
        let Some(b) = self.paired.iter_mut().find(|b| b.id == id) else { return Ok(false) };
        b.area = area;
        self.keep().map(|()| true)
    }

    /// The address typed for a bridge to pair, checked.
    pub fn set_host(&mut self, text: &str) -> Result<(), String> {
        if !text.is_empty() {
            parse_host(text)?;
        }
        self.host = text.into();
        Ok(())
    }

    pub fn is_pairing(&self) -> bool {
        self.pairing.is_some()
    }

    pub fn light(&self, bridge: &str, light: &str) -> Option<&Light> {
        self.lights.iter().find(|(b, l)| b == bridge && l.id == light).map(|(_, l)| l)
    }

    /// What the patch shows for a light: its name, or why it has none.
    pub fn light_name(&self, bridge: &str, light: &str) -> String {
        match self.light(bridge, light) {
            Some(l) => l.name.clone(),
            None if self.paired.iter().any(|b| b.id == bridge) => "Not found".into(),
            None => "Bridge not paired".into(),
        }
    }
}

/// The Hue type's mode for what a light can do.
pub fn mode_for(kind: Kind) -> &'static str {
    match kind {
        Kind::Color => library::HUE_COLOR,
        Kind::Ambiance => library::HUE_AMBIANCE,
        Kind::White => library::HUE_WHITE,
    }
}

impl Console {
    /// The channel a light is patched to.
    pub(in crate::ui) fn hue_channel(&self, bridge: &str, light: &str, cx: &App) -> Option<u32> {
        self.desk.read(cx).show.patch.iter().find(|f| matches!(&f.at, Destination::Hue { bridge: b, light: l } if b == bridge && l == light)).map(|f| f.channel)
    }

    /// Pair with the bridge at the address typed.
    pub(in crate::ui) fn pair_hue(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let started = self.desk.read(cx).output.pair_hue(&self.bridges.host);
        self.bridges.pairing_started(started);
        cx.notify();
    }

    /// Forget a bridge. Its fixtures stay patched, for when it is paired
    /// again.
    pub(in crate::ui) fn forget_hue(&mut self, id: &str, cx: &mut Context<Self>) {
        self.add.lights.retain(|(b, _)| b != id);
        if let Err(e) = self.bridges.forget(id) {
            self.desk.as_mut(cx).set_notice(format!("Not saved: {e}"), true);
        }
        self.send_hue_bridges(cx);
        cx.notify();
    }

    /// Stream to one of a bridge's entertainment areas, or with none, send
    /// its lights one at a time. Which, is this computer's to know, like
    /// the bridge's key: not the show's.
    pub(in crate::ui) fn set_hue_area(&mut self, id: &str, area: Option<String>, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        match self.bridges.set_area(id, area) {
            Ok(true) => {}
            Ok(false) => return,
            Err(e) => self.desk.as_mut(cx).set_notice(format!("Not saved: {e}"), true),
        }
        self.send_hue_bridges(cx);
        cx.notify();
    }

    /// The output sends to the bridges paired now.
    pub(super) fn send_hue_bridges(&self, cx: &App) {
        self.desk.read(cx).output.set_hue_bridges(&self.bridges.paired);
    }

    /// Take in what pairing and the bridges have done since the last tick;
    /// whether there was anything.
    pub(super) fn tick_hue(&mut self, cx: &mut App) -> bool {
        let news = self.desk.read(cx).output.hue_changed();
        if news {
            self.bridges.lights = self.desk.read(cx).output.hue_lights();
            self.bridges.areas = self.desk.read(cx).output.hue_areas();
        }
        let (pairing, paired) = self.bridges.step_pairing();
        if paired {
            self.send_hue_bridges(cx);
        }
        news || pairing
    }

    /// Choose a light to patch, or not to.
    pub(in crate::ui) fn toggle_hue_light(&mut self, bridge: &str, light: &str, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let key = (bridge.to_string(), light.to_string());
        if !self.add.lights.remove(&key) {
            self.add.lights.insert(key);
        }
        cx.notify();
    }

    /// Patch the lights chosen, in the order they are listed, each with its
    /// own name and the mode for what it can do.
    pub(super) fn add_hue_lights(&mut self, cx: &mut App) -> Result<String, String> {
        let (show, done) = self.add.patch_hue_lights(&self.desk.read(cx).show, &self.bridges.lights)?;
        self.desk.as_mut(cx).show = show.into();
        Ok(done)
    }

    /// Move a fixture on to the next light like it that is not patched.
    pub(in crate::ui) fn next_hue_light(&mut self, channel: u32, cx: &mut Context<Self>) {
        let Some(f) = self.desk.read(cx).show.fixture(channel) else { return };
        let Destination::Hue { bridge, light } = &f.at else { return };
        let here = self.bridges.lights.iter().position(|(b, l)| b == bridge && l.id == *light).map_or(0, |i| i + 1);
        let (before, after) = self.bridges.lights.split_at(here);
        let next = after.iter().chain(before).find(|(b, l)| mode_for(l.kind) == f.mode && self.hue_channel(b, &l.id, cx).is_none()).cloned();
        let Some((bridge, light)) = next else {
            self.desk.as_mut(cx).set_notice("No other Hue light like it to move to", true);
            return;
        };
        if let Some(f) = self.desk.as_mut(cx).show.patch.iter_mut().find(|f| f.channel == channel) {
            f.at = Destination::Hue { bridge, light: light.id };
        }
        self.changed(cx);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pairing_is_said_as_it_goes_and_a_paired_bridge_is_kept_and_can_be_forgotten() {
        let mut bridges = Bridges::default();
        assert!(bridges.set_host("not an address").is_err());
        bridges.set_host("10.0.0.5").unwrap();
        bridges.pairing_started(Err("no network".into()));
        assert_eq!((bridges.is_pairing(), bridges.status.clone()), (false, Some(("no network".into(), true))));
        let bridge = Bridge { id: "b1".into(), name: "Stage".into(), host: "10.0.0.5".into(), key: "secret".into(), certificate: "00".into(), client_key: "00".into(), area: None };
        bridges.pairing_started(Ok(Pairing::done(bridge)));
        assert_eq!((bridges.is_pairing(), bridges.status.clone()), (true, Some(("Connecting".into(), false))));
        assert_eq!(bridges.step_pairing(), (true, true));
        assert_eq!((bridges.is_pairing(), bridges.status.clone(), bridges.host.as_str()), (false, Some(("Paired with Stage".into(), false)), ""));
        assert_eq!(bridges.step_pairing(), (false, false), "nothing more");
        assert_eq!(bridges.set_area("b1", Some("area".into())), Ok(true));
        assert_eq!(bridges.set_area("b2", None), Ok(false), "not paired");
        assert_eq!(bridges.paired[0].area.as_deref(), Some("area"));
        bridges.lights.push(("b1".into(), Light { id: "l".into(), name: "Lamp".into(), kind: Kind::Color, mirek: (153, 500) }));
        bridges.forget("b1").unwrap();
        assert!(bridges.paired.is_empty() && bridges.lights.is_empty());
    }

    #[test]
    fn paired_bridges_are_kept_for_this_user_alone() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-hue-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let store = dir.join("working.json");
        let mut bridges = Bridges::open(Some(&store));
        assert!(bridges.paired.is_empty());
        let bridge = |host: &str, area: Option<&str>| Bridge { id: "b1".into(), name: "Stage".into(), host: host.into(), key: "secret".into(), certificate: "00".into(), client_key: "00".into(), area: area.map(String::from) };
        bridges.put(bridge("10.0.0.5", Some("area"))).unwrap();
        // Paired again at a new address: the same bridge, connected to as
        // it was.
        bridges.put(bridge("10.0.0.6", None)).unwrap();
        let again = Bridges::open(Some(&store));
        assert_eq!(again.paired.iter().map(|b| (b.host.as_str(), b.area.as_deref())).collect::<Vec<_>>(), [("10.0.0.6", Some("area"))]);
        assert_eq!((again.light_name("b1", "x"), again.light_name("b2", "x")), ("Not found".into(), "Bridge not paired".into()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            assert_eq!(std::fs::metadata(dir.join("hue.json")).unwrap().permissions().mode() & 0o777, 0o600);
        }
        assert!(std::fs::read_to_string(dir.join("hue.json")).unwrap().starts_with("{\n  \"version\": 1,\n  \"bridges\": ["));
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn bridges_kept_as_a_bare_list_are_still_read_and_ones_that_cannot_be_are_set_aside() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-hue-kept-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (store, file) = (dir.join("working.json"), dir.join("hue.json"));
        // As the build before this one wrote it: a list, with no version.
        let bridge = Bridge { id: "b1".into(), name: "Stage".into(), host: "10.0.0.5".into(), key: "secret".into(), certificate: "00".into(), client_key: "00".into(), area: None };
        std::fs::write(&file, serde_json::to_vec_pretty(&vec![bridge.clone()]).unwrap()).unwrap();
        let mut bridges = Bridges::open(Some(&store));
        assert!(bridges.paired == [bridge.clone()] && bridges.problem.is_none());
        // Kept again, it is an object with its version, and reads the same.
        bridges.put(bridge.clone()).unwrap();
        assert!(std::fs::read_to_string(&file).unwrap().starts_with("{\n  \"version\": 1,"));
        assert!(Bridges::open(Some(&store)).paired == [bridge.clone()]);
        // Cut off, a list or an object, or from a newer version: set aside
        // with its keys, and pairing again does not write over it.
        let newer = format!(r#"{{"version": 2, "bridges": [{}]}}"#, serde_json::to_string(&bridge).unwrap());
        for (bad, aside) in [(r#"[{"id": "b1", "key": "secret""#, "hue.rejected.json"), (r#"{"bridges": [{"id": "b1""#, "hue.rejected-2.json"), (newer.as_str(), "hue.rejected-3.json")] {
            std::fs::write(&file, bad).unwrap();
            let mut bridges = Bridges::open(Some(&store));
            assert!(bridges.paired.is_empty());
            let problem = bridges.problem.clone().expect("said nothing of bridges it did not use");
            assert!(problem.starts_with("The list of paired Hue bridges was not opened (") && problem.ends_with(&format!("; it is set aside as {aside}")), "{problem}");
            bridges.put(Bridge { id: "b2".into(), ..bridge.clone() }).unwrap();
            assert_eq!(std::fs::read_to_string(dir.join(aside)).unwrap(), bad);
        }
        std::fs::remove_dir_all(dir).unwrap();
    }
}
