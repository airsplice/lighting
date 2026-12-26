//! The show document: which file the show came from, whether it has
//! changes not saved to it, and the copy of the show kept between launches
//! (the working show), so nothing is lost on quitting.

use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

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
    /// Where the working show is kept; none in tests that keep nothing.
    store: Option<PathBuf>,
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
    /// is none or it cannot be read.
    pub fn open(store: Option<PathBuf>) -> (Document, Show) {
        let mut problem = None;
        let mut working: Working = store
            .as_deref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| serde_json::from_slice(&bytes).map_err(|e| log::warn!("ignoring the unreadable working show: {e}")).ok())
            .unwrap_or_default();
        // What was kept is checked as a file is: a bad value there would
        // come back at every launch.
        match working.show.checked() {
            Ok((show, fixed)) => {
                fixed.iter().for_each(|what| log::warn!("working show: {what}"));
                working.show = show;
            }
            Err(e) => {
                // Not thrown away: set aside, as the next edit keeps a new
                // working show over the same name.
                let aside = store.as_deref().map(|p| p.with_extension("rejected.json"));
                if let (Some(from), Some(to)) = (&store, &aside) {
                    let _ = std::fs::rename(from, to);
                }
                log::warn!("the working show was not used: {e}");
                problem = Some(format!("The show kept from last time was not opened ({e}); it is set aside as {}", aside.as_deref().and_then(Path::file_name).map_or_else(String::new, |n| n.to_string_lossy().into_owned())));
                working = Working::default();
            }
        }
        (Document { store, file: working.file, dirty: working.dirty, dialog_open: false, edits: 0, replaced: 0, problem }, working.show)
    }

    /// Keep `show` as the working show, atomically.
    pub fn keep(&self, show: &Show) {
        let Some(store) = &self.store else { return };
        let working = Working { file: self.file.clone(), show: show.clone(), dirty: self.dirty };
        let saved = serde_json::to_vec_pretty(&working).map_err(anyhow::Error::from).and_then(|bytes| {
            if let Some(dir) = store.parent() {
                std::fs::create_dir_all(dir)?;
            }
            let tmp = store.with_extension("tmp");
            std::fs::write(&tmp, bytes)?;
            std::fs::rename(&tmp, store)?;
            Ok(())
        });
        if let Err(e) = saved {
            log::warn!("could not keep the working show at {}: {e}", store.display());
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
        let (again, show) = Document::open(Some(store.clone()));
        assert_eq!((show, again.file.clone(), again.dirty, again.name()), (Show::demo(), Some(dir.join("Hamlet.airsplice")), false, "Hamlet".into()));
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
    fn the_extension_is_added_never_swapped_in() {
        assert_eq!(Document::file_for(Path::new("/s/Lear")), PathBuf::from("/s/Lear.airsplice"));
        assert_eq!(Document::file_for(Path::new("/s/Lear.v2")), PathBuf::from("/s/Lear.v2.airsplice"));
        assert_eq!(Document::file_for(Path::new("/s/Lear.AIRSPLICE")), PathBuf::from("/s/Lear.AIRSPLICE"));
        assert_eq!(Document { store: None, file: None, dirty: false, dialog_open: false, edits: 0, replaced: 0, problem: None }.name(), "Untitled show");
    }
}
