//! Show files: new, open, save, and replacing the show being worked on.

use super::*;

impl Console {
    pub(super) fn is_empty(&self) -> bool {
        self.show.patch.is_empty() && self.show.cues.is_empty()
    }

    /// Replace the show, asking first unless there is nothing to lose.
    pub(super) fn replace_show(&mut self, show: Show, file: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_empty() || !self.doc.dirty {
            self.doc.file = file;
            self.load_show(show);
            self.doc.dirty = false;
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
                    this.doc.file = file;
                    this.load_show(show);
                    this.doc.dirty = false;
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
            let _ = this.update_in(cx, |this, window, cx| {
                this.doc.dialog_open = false;
                let Ok(Ok(Some(paths))) = chosen else { return };
                let Some(path) = paths.into_iter().next() else { return };
                match Show::load(&path) {
                    // A first-version show is saved as a new .airsplice file.
                    Ok(show) => this.replace_show(show, Some(path).filter(|p| !show::is_legacy_file(p)), window, cx),
                    Err(e) => {
                        this.set_notice(format!("Not opened: {e:#}"), true);
                        cx.notify();
                    }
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
                        this.set_notice(format!("Not saved: {e}"), true);
                        cx.notify();
                    }
                }
            });
        })
        .detach();
    }

    pub(in crate::ui) fn save_to(&mut self, path: &Path, cx: &mut Context<Self>) {
        let path = Document::file_for(path);
        match self.show.save(&path) {
            Ok(()) => {
                self.set_notice(format!("Saved {}", path.display()), false);
                self.doc.file = Some(path);
                self.doc.dirty = false;
            }
            Err(e) => self.set_notice(format!("Not saved: {e:#}"), true),
        }
        self.persist(cx);
    }
}
