//! Show files: new, open, save, and replacing the show being worked on.

use std::collections::VecDeque;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use super::*;

impl Console {
    pub(super) fn is_empty(&self, cx: &App) -> bool {
        let desk = self.desk.read(cx);
        desk.show.patch.is_empty() && desk.show.cues.is_empty()
    }

    /// Replace the show, asking first unless there is nothing to lose.
    pub(super) fn replace_show(&mut self, show: Show, file: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_empty(cx) || !self.doc.dirty {
            self.doc.replace_with(file);
            self.load_show(show, cx);
            self.persist(cx);
            return;
        }
        let detail = match &self.doc.file {
            Some(f) => format!("Changes not saved to {} are lost.", f.display()),
            None => "This show has not been saved to a file.".into(),
        };
        let answer = window.prompt(PromptLevel::Warning, "Replace the current show?", Some(&detail), &["Replace", "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| {
                    this.doc.replace_with(file);
                    this.load_show(show, cx);
                    this.persist(cx);
                });
            }
        })
        .detach();
    }

    pub(in crate::ui) fn new_show(&mut self, _: &NewShow, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_show(Show::default(), None, window, cx);
    }

    pub(in crate::ui) fn open_demo(&mut self, _: &OpenDemo, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_show(Show::demo(), None, window, cx);
    }

    pub(in crate::ui) fn open_show(&mut self, _: &OpenShow, window: &mut Window, cx: &mut Context<Self>) {
        if self.doc.dialog_open {
            return;
        }
        self.doc.dialog_open = true;
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open Show".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = rx.await;
            let path = this
                .update(cx, |this, _| {
                    this.doc.dialog_open = false;
                    let Ok(Ok(Some(paths))) = chosen else { return None };
                    paths.into_iter().next()
                })
                .ok()
                .flatten();
            let Some(path) = path else { return };
            // Reading and checking a big show takes a while: off the UI thread.
            let loading = path.clone();
            let loaded = cx.background_executor().spawn(async move { Show::load(&loading).map_err(|e| format!("{e:#}")) }).await;
            let _ = this.update_in(cx, |this, window, cx| match loaded {
                Ok(show) => this.replace_show(show, Some(path), window, cx),
                Err(e) => {
                    this.desk.as_mut(cx).set_notice(format!("Not opened: {e}"), true);
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub(in crate::ui) fn save_show(&mut self, _: &SaveShow, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        match self.doc.file.clone() {
            Some(file) => self.save_to(&file, cx),
            None => self.save_show_as(&SaveShowAs, window, cx),
        }
    }

    pub(in crate::ui) fn save_show_as(&mut self, _: &SaveShowAs, window: &mut Window, cx: &mut Context<Self>) {
        // One dialog at a time: a second Save while one is showing does
        // nothing.
        if self.doc.dialog_open {
            return;
        }
        self.commit_editing(cx);
        self.doc.dialog_open = true;
        let folder = self.doc.file.as_deref().and_then(Path::parent).map(Path::to_path_buf).filter(|f| f.is_dir()).or_else(dirs::document_dir).or_else(dirs::home_dir).unwrap_or_default();
        let name = format!("{}.{}", self.doc.name(), show::EXTENSION);
        let rx = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            // The dialog's answer: a path, none (cancelled), or what went wrong.
            let chosen: Result<Option<PathBuf>, String> = match rx.await {
                Ok(Ok(path)) => Ok(path),
                Ok(Err(e)) => Err(format!("{e:#}")),
                Err(_) => Err("the save dialog closed".into()),
            };
            let _ = this.update(cx, |this, cx| {
                this.doc.dialog_open = false;
                match chosen {
                    Ok(Some(path)) => this.save_to(&path, cx),
                    Ok(None) => cx.notify(),
                    Err(e) => {
                        this.desk.as_mut(cx).set_notice(format!("Not saved: {e}"), true);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    /// Save the show as it is now to `path`. The write is done on a
    /// background task (taking the show file's lock can wait on another
    /// tool), so the window never waits for it; the result comes back to
    /// `save_done`. Saves run one at a time, in the order asked for.
    pub(in crate::ui) fn save_to(&mut self, path: &Path, cx: &mut Context<Self>) {
        let path = Document::file_for(path);
        let job = SaveJob { show: (*self.desk.read(cx).show).clone(), path, edits: self.doc.edits, replaced: self.doc.replaced };
        // A save waiting for the one under way, to the same file, is
        // overtaken by this newer one.
        self.saves.queue.retain(|queued| queued.path != job.path);
        self.saves.queue.push_back(job);
        self.save_next(cx);
    }

    /// Start the next waiting save, unless one is under way.
    fn save_next(&mut self, cx: &mut Context<Self>) {
        if self.saves.busy.load(Ordering::Acquire) {
            return;
        }
        let Some(SaveJob { show, path, edits, replaced }) = self.saves.queue.pop_front() else { return };
        self.saves.busy.store(true, Ordering::Release);
        cx.spawn(async move |this, cx| {
            let executor = cx.background_executor().clone();
            let timer = executor.clone();
            let saved = path.clone();
            let result = executor.spawn(async move { show.save_with(&saved, |d| timer.timer(d)).await.map_err(|e| format!("{e:#}")) }).await;
            let _ = this.update(cx, |this, cx| this.save_done(path, edits, replaced, result, cx));
        })
        .detach();
    }

    /// A save finished. The show is saved only as far as it was when the
    /// save began: a change since leaves it unsaved, and a show put in
    /// its place since has nothing to do with this file.
    fn save_done(&mut self, path: PathBuf, edits: u64, replaced: u64, result: Result<(), String>, cx: &mut Context<Self>) {
        self.saves.busy.store(false, Ordering::Release);
        match result {
            Ok(()) => {
                self.desk.as_mut(cx).set_notice(format!("Saved {}", path.display()), false);
                if self.doc.replaced == replaced {
                    self.doc.file = Some(path);
                    self.doc.dirty = self.doc.dirty && self.doc.edits != edits;
                }
            }
            Err(e) => self.desk.as_mut(cx).set_notice(format!("Not saved: {e}"), true),
        }
        self.persist(cx);
        self.save_next(cx);
    }
}

/// What a save writes, taken when it was asked for.
struct SaveJob {
    show: Show,
    path: PathBuf,
    edits: u64,
    replaced: u64,
}

/// Saves to show files: the one under way, and those waiting for it.
#[derive(Default)]
pub(in crate::ui) struct Saves {
    /// One is being written; shared so that quitting can wait for it.
    pub(in crate::ui) busy: Arc<AtomicBool>,
    queue: VecDeque<SaveJob>,
}
