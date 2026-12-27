//! The show document: which file the show came from, whether it has
//! changes not saved to it, and the copy of the show kept between launches
//! (the working show), so nothing is lost on quitting.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use airsplice_file::store::Store;
use serde::{Deserialize, Serialize};

use crate::kept::{self, Busy, Keeper};
use crate::show::{self, Show};

/// What is kept between launches: the show being worked on, and the file
/// it came from.
#[derive(Serialize, Deserialize)]
#[serde(default)]
struct Working {
    file: Option<PathBuf>,
    show: Show,
    /// Changed since it was last saved to its file, or never saved.
    dirty: bool,
}

impl Default for Working {
    /// A working show from before saving was tracked counts as unsaved.
    fn default() -> Self {
        Working { file: None, show: Show::default(), dirty: true }
    }
}

pub struct Document {
    /// The thread that keeps the working show (`working-show`), so an edit
    /// never waits for pretty-printing a big show and a rename; none in
    /// tests that keep nothing.
    writes: Option<Keeper<Working>>,
    /// The show file last opened or saved.
    pub file: Option<PathBuf>,
    /// Changed since last saved to its file.
    pub dirty: bool,
    /// A save or open dialog is showing: another is not opened over it.
    pub dialog_open: bool,
    /// How many times the show was changed (and so marked unsaved): a save
    /// that finishes after another change leaves the show unsaved.
    pub edits: u64,
    /// How many times another show was put in place of this one: a save
    /// that finishes after that is not this document's.
    pub replaced: u64,
    /// Why the working show kept last time was not used, for the status bar.
    pub problem: Option<String>,
}

impl Document {
    /// The document kept at `store`, and its show; an empty one when there
    /// is none, or when it could not be used: that one is set aside, and
    /// `problem` says so.
    pub fn open(store: Option<PathBuf>) -> (Document, Show) {
        let store = store.map(|path| Store::new(path, kept::VERSION));
        let (working, problem) = match &store {
            Some(store) => kept::read(
                store.load_with(|_, bytes| {
                    let mut working: Working = serde_json::from_slice(bytes).map_err(|e| e.to_string())?;
                    // What was kept is checked as a file is: a bad value
                    // there would come back at every launch. Refused, it
                    // is set aside like one that cannot be read.
                    let (show, fixed) = std::mem::take(&mut working.show).checked()?;
                    fixed.iter().for_each(|what| log::warn!("working show: {what}"));
                    working.show = show;
                    Ok(working)
                }),
                "The show kept from last time",
            ),
            None => (Working::default(), None),
        };
        let writes = store.map(|store| Keeper::start("working-show", store));
        (Document { writes, file: working.file, dirty: working.dirty, dialog_open: false, edits: 0, replaced: 0, problem }, working.show)
    }

    /// Keep `show` as the working show, atomically, on the writer's
    /// thread: this only copies the show. A copy still waiting when a newer
    /// comes is not written, only the newest is; dropping the document, or
    /// `flush`, waits for the last.
    pub fn keep(&self, show: &Show) {
        let Some(writes) = &self.writes else { return };
        writes.keep(Working { file: self.file.clone(), show: show.clone(), dirty: self.dirty });
    }

    /// What the writer is doing, to wait for it at quit.
    pub fn writes(&self) -> Option<Arc<dyn Busy>> {
        self.writes.as_ref().map(Keeper::writes)
    }

    /// Wait until what was handed to `keep` is written.
    pub fn flush(&self) {
        if let Some(writes) = &self.writes {
            writes.flush();
        }
    }

    /// The show was changed: it is unsaved.
    pub fn edited(&mut self) {
        self.dirty = true;
        self.edits += 1;
    }

    /// Another show (or none) takes the place of this one, from `file`.
    pub fn replace_with(&mut self, file: Option<PathBuf>) {
        self.file = file;
        self.dirty = false;
        self.replaced += 1;
    }

    /// The name the title bar shows.
    pub fn name(&self) -> String {
        self.file.as_deref().and_then(Path::file_stem).map_or("Untitled show".into(), |s| s.to_string_lossy().into_owned())
    }

    /// Where a show chosen to be saved at `path` goes: with the
    /// `.airsplice` extension added (never swapped in), as the player does.
    pub fn file_for(path: &Path) -> PathBuf {
        if airsplice_file::is_airsplice_file(path) {
            return path.to_path_buf();
        }
        let mut named = path.as_os_str().to_owned();
        named.push(".");
        named.push(show::EXTENSION);
        PathBuf::from(named)
    }
}

#[cfg(test)]
mod tests {
    use std::time::{Duration, Instant};

    use super::*;

    #[test]
    fn the_working_show_is_kept_with_its_file_and_whether_it_is_saved() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-document-{}", std::process::id()));
        let store = dir.join("working.json");
        let _ = std::fs::remove_dir_all(&dir);
        // Nothing kept yet: an empty show, unsaved.
        let (mut doc, show) = Document::open(Some(store.clone()));
        assert_eq!((show, doc.file.clone(), doc.dirty), (Show::default(), None, true));
        doc.file = Some(dir.join("Hamlet.airsplice"));
        doc.dirty = false;
        doc.keep(&Show::demo());
        doc.flush();
        let (again, show) = Document::open(Some(store.clone()));
        assert_eq!((show, again.file.clone(), again.dirty, again.name()), (Show::demo(), Some(dir.join("Hamlet.airsplice")), false, "Hamlet".into()));
        // It names its version, and nothing is left beside it.
        assert!(std::fs::read_to_string(&store).unwrap().starts_with("{\n  \"version\": 1,\n  \"file\": "));
        assert_eq!(std::fs::read_dir(&dir).unwrap().count(), 1);
        // A working show from before saving was tracked counts as unsaved.
        std::fs::write(&store, r#"{"file":null,"show":{}}"#).unwrap();
        assert!(Document::open(Some(store)).0.dirty);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_working_show_with_a_universe_that_cannot_be_is_set_aside_not_kept_or_lost() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-rejected-{}", std::process::id()));
        let store = dir.join("working.json");
        let _ = std::fs::remove_dir_all(&dir);
        let mut show = Show::demo();
        show.patch[0].at = airsplice_fixture::Destination::Dmx { universe: 0, address: 1 };
        Document::open(Some(store.clone())).0.keep(&show);
        let (doc, shown) = Document::open(Some(store.clone()));
        assert_eq!(shown, Show::default());
        assert!(doc.problem.as_deref().is_some_and(|p| p.contains("universe 0") && p.contains("working.rejected.json")), "{:?}", doc.problem);
        assert!(dir.join("working.rejected.json").exists() && !store.exists());
        // The next launch starts clean.
        assert!(Document::open(Some(store)).0.problem.is_none());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_working_show_kept_before_files_named_their_version_still_opens() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-unversioned-{}", std::process::id()));
        let store = dir.join("working.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // As the build before this one wrote it: the document's own keys
        // and no version.
        let before = serde_json::to_vec_pretty(&Working { file: Some(dir.join("Hamlet.airsplice")), show: Show::demo(), dirty: false }).unwrap();
        assert!(!String::from_utf8_lossy(&before).contains("\"version\""));
        std::fs::write(&store, &before).unwrap();
        let (doc, show) = Document::open(Some(store.clone()));
        assert_eq!((show, doc.file.clone(), doc.dirty, doc.problem.clone()), (Show::demo(), Some(dir.join("Hamlet.airsplice")), false, None));
        drop(doc);
        assert_eq!(std::fs::read(&store).unwrap(), before, "a file that is read is left as it was");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn a_working_show_that_cannot_be_read_or_is_newer_is_set_aside_and_not_written_over() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-unreadable-{}", std::process::id()));
        let store = dir.join("working.json");
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        // Cut off part way, as a full disk leaves it.
        std::fs::write(&store, r#"{"file":null,"show":{"cues":[{"numb"#).unwrap();
        let (doc, show) = Document::open(Some(store.clone()));
        assert_eq!(show, Show::default());
        assert!(doc.problem.as_deref().is_some_and(|p| p.starts_with("The show kept from last time was not opened (") && p.ends_with("; it is set aside as working.rejected.json")), "{:?}", doc.problem);
        // The console carries on and keeps a new one. What was set aside
        // is whole.
        doc.keep(&Show::demo());
        drop(doc);
        assert_eq!(std::fs::read_to_string(dir.join("working.rejected.json")).unwrap(), r#"{"file":null,"show":{"cues":[{"numb"#);
        // Written by a version after this one: every key could be read,
        // and it is still not used, nor does it take the first one's name.
        let newer = r#"{"version": 2, "file": null, "show": {}, "dirty": false}"#;
        std::fs::write(&store, newer).unwrap();
        let (doc, show) = Document::open(Some(store.clone()));
        assert_eq!((show, doc.dirty), (Show::default(), true));
        assert_eq!(doc.problem.as_deref(), Some("The show kept from last time was not opened (it was written by a newer version of this app (version 2; this reads up to 1)); it is set aside as working.rejected-2.json"));
        drop(doc);
        assert_eq!(std::fs::read_to_string(dir.join("working.rejected-2.json")).unwrap(), newer);
        assert!(!store.exists(), "nothing was kept, so nothing is written");
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn the_extension_is_added_never_swapped_in() {
        assert_eq!(Document::file_for(Path::new("/s/Lear")), PathBuf::from("/s/Lear.airsplice"));
        assert_eq!(Document::file_for(Path::new("/s/Lear.v2")), PathBuf::from("/s/Lear.v2.airsplice"));
        assert_eq!(Document::file_for(Path::new("/s/Lear.AIRSPLICE")), PathBuf::from("/s/Lear.AIRSPLICE"));
        assert_eq!(Document { writes: None, file: None, dirty: false, dialog_open: false, edits: 0, replaced: 0, problem: None }.name(), "Untitled show");
    }

    #[test]
    fn edits_are_handed_over_without_waiting_and_only_the_newest_is_written_and_the_last_always_is() {
        let dir = std::env::temp_dir().join(format!("airsplice-lighting-keep-{}", std::process::id()));
        let store = dir.join("working.json");
        let _ = std::fs::remove_dir_all(&dir);
        let (doc, _) = Document::open(Some(store.clone()));
        let mut show = Show::demo();
        // A thousand edits in a row, as a drag in blind makes.
        let began = Instant::now();
        for i in 0..1000 {
            show.cues[0].fade = i as f64;
            doc.keep(&show);
        }
        let handing_over = began.elapsed();
        let writes = doc.writes().unwrap();
        drop(doc);
        assert!(writes.idle(), "dropping the document waited for the last write");
        assert!(writes.written() < 1000, "coalesced: {} writes", writes.written());
        let (_, kept) = Document::open(Some(store));
        assert_eq!(kept.cues[0].fade, 999.0, "the last state is what is on disk");
        // Handing over is a clone, not a pretty-printed write each time.
        assert!(handing_over < Duration::from_secs(5), "{handing_over:?}");
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
