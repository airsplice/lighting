//! The console window's state and what the user can do to it: the cue list
//! on the left, the channels (Live) or the patch in the middle, the
//! programmer on the right, playback along the bottom. Drawing is in
//! `ui::view`.
//!
//! `Console` is the root: it owns the show, the playback engine and the
//! output, and the models below, and coordinates between them. What goes
//! out is not worked out here, though: the DMX thread plays from a copy of
//! the engine and the show (see `crate::playback`), which `push_frame`
//! keeps up to date, so the levels never wait for the window. The models
//! hold their own state and logic and need no window, so their tests are
//! plain unit tests:
//!
//! | Model | Holds |
//! |---|---|
//! | `document` | the show's file, unsaved changes, the working show kept between launches |
//! | `field` | which fields can be typed in, and the text of the one being typed in |
//! | `pointer` | the drag under way, where draggable controls were drawn, pad geometry |
//! | `hue` | the Philips Hue bridges paired and their lights |
//! | `selection` | how a click changes which channels are selected; the color mode |
//!
//! The rest are `impl Console` by area, each acting across the show, the
//! engine and the models: `playback`, `blind`, `programmer`, `drag`, `cues`,
//! `typing`, `patch`, `hue` and `files`. The tests that drive the whole window are
//! in `tests/`, by the same areas.

mod blind;
mod cues;
mod document;
mod drag;
mod field;
mod files;
mod hue;
mod patch;
mod playback;
mod pointer;
mod programmer;
mod remote;
mod selection;
mod settings;
mod stage;
mod typing;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::{App, Context, FocusHandle, KeyBinding, KeyDownEvent, PathPromptOptions, Pixels, Point, PromptLevel, Task, Window, actions};

pub use document::Document;
pub use field::{EditorField, Editing, Field, Typed};
pub use hue::Bridges;
pub use patch::{AddForm, Menu, TypeEditor, mode_label};
pub use programmer::{PICKER, SHARED};
pub use pointer::{Drag, PadGrab, Pointer};
pub use selection::ColorMode;
pub use settings::SettingsTab;
pub use stage::Remembered;

use super::color;
use super::widgets::BoundsCell;
use crate::engine::{self, Engine, Key, Look};
use crate::output::Output;
use crate::playback::Playback;
use crate::show::library::Library;
use crate::show::{self, CueNumber, MscFormat, Param, Protocol, Show, Watched};
use airsplice_fixture::Destination;

actions!(
    console,
    [
        Go,
        Back,
        Release,
        Record,
        Update,
        ClearProgrammer,
        SelectAll,
        Escape,
        Full,
        Out,
        ShowLive,
        ShowPatch,
        OpenSettings,
        NewShow,
        OpenShow,
        SaveShow,
        SaveShowAs,
        OpenDemo,
        RenumberCues,
        Blind,
        Quit,
    ]
);

pub const CONSOLE_CONTEXT: &str = "Console";

pub fn bind_keys(cx: &mut App) {
    // Single keys only while not typing in a field.
    let keys = Some("Console && !editing");
    cx.bind_keys([
        KeyBinding::new("space", Go, keys),
        KeyBinding::new("shift-space", Back, keys),
        KeyBinding::new("escape", Escape, keys),
        KeyBinding::new("f", Full, keys),
        KeyBinding::new("o", Out, keys),
        KeyBinding::new("secondary-r", Record, None),
        KeyBinding::new("secondary-u", Update, None),
        KeyBinding::new("secondary-backspace", ClearProgrammer, None),
        KeyBinding::new("secondary-a", SelectAll, keys),
        KeyBinding::new("secondary-1", ShowLive, None),
        KeyBinding::new("secondary-2", ShowPatch, None),
        KeyBinding::new("secondary-,", OpenSettings, None),
        KeyBinding::new("secondary-n", NewShow, None),
        KeyBinding::new("secondary-o", OpenShow, None),
        KeyBinding::new("secondary-s", SaveShow, None),
        KeyBinding::new("secondary-shift-s", SaveShowAs, None),
        KeyBinding::new("secondary-shift-r", RenumberCues, None),
        KeyBinding::new("secondary-b", Blind, None),
        KeyBinding::new("secondary-q", Quit, None),
    ]);
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum View {
    Live,
    Patch,
}

pub struct Console {
    pub(super) show: Watched,
    pub(super) engine: Engine,
    pub(super) output: Output,
    /// The output side's copy of the engine and the show, played by the
    /// DMX thread.
    pub(super) playback: Playback,
    /// How deep in `playing` the console is: while it is, playback starts
    /// nothing by itself.
    holding: u32,
    /// Playback moved by itself (a follow, the remote) and the window has
    /// not been drawn since.
    news: bool,
    /// The file the show came from, unsaved changes, the working show.
    pub(super) doc: Document,
    epoch: Instant,
    #[cfg(test)]
    pub(super) fake_now: Option<f64>,
    pub(super) focus: FocusHandle,
    pub(super) view: View,
    pub(super) selected: BTreeSet<u32>,
    /// The cue shown in the cue editor.
    pub(super) cue_selected: Option<CueNumber>,
    pub(super) editing: Option<Editing>,
    /// The field whose last typed value was refused.
    pub(super) invalid: Option<Field>,
    /// The drag under way, and where draggable controls were drawn.
    pub(super) pointer: Pointer,
    pub(super) color_mode: ColorMode,
    /// The picker's last hue, kept for greys and black, which have none.
    pub(super) hue: f32,
    /// Editing the cue open in the cue editor without playing it: the
    /// channels show its look, and what is set goes into it.
    pub(super) blind: bool,
    pub(super) settings_open: bool,
    pub(super) settings_tab: SettingsTab,
    pub(super) add: AddForm,
    /// The fixture types to choose from.
    pub(super) library: Library,
    /// The fixture type being made or changed, shown in place of the patch.
    pub(super) editor: Option<TypeEditor>,
    /// A list of choices open over the window.
    pub(super) menu: Option<Menu>,
    /// Serial ports (USB DMX interfaces) and MIDI outputs, as last looked.
    pub(super) serial_ports: Vec<crate::output::serial::PortInfo>,
    pub(super) midi_ports: Vec<String>,
    /// Philips Hue bridges.
    pub(super) bridges: Bridges,
    /// The stage as kept between launches, and whether it is.
    pub(super) remembered: Remembered,
    /// Remote control over OSC.
    pub(super) remote: remote::Remote,
    /// Saves to show files, under way and waiting.
    pub(super) saves: files::Saves,
    /// A message for the status bar: what a cue sent, or what went wrong.
    pub(super) notice: Option<(String, bool)>,
    /// The Live view's grid of tiles: where it is scrolled and how wide it was.
    pub(super) live: LiveGrid,
    /// Playback was moving at the last tick, so the view is redrawn.
    was_busy: bool,
    /// Why DMX was not going out at the last tick, so the status bar is
    /// redrawn when that changes (the DMX thread died, was stuck, or
    /// recovered) with nothing else moving.
    dmx_error: Option<String>,
    _ticker: Task<()>,
}

/// What the Live view keeps between frames to draw only the rows in sight.
#[derive(Default)]
pub(super) struct LiveGrid {
    pub scroll: gpui::UniformListScrollHandle,
    /// The grid's bounds as last laid out.
    pub bounds: BoundsCell,
}

impl Console {
    pub fn new(store: Option<PathBuf>, output: Output, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let library = Self::new_library(store.as_deref());
        let bridges = Bridges::open(store.as_deref());
        let (remembered, stage) = Remembered::open(store.as_deref());
        let remote = remote::Remote::open(store.as_deref());
        let (doc, show) = Document::open(store);
        // What changed in the last moment is kept on the way out.
        cx.on_app_quit(|this, cx| {
            this.keep_stage(true);
            // A save under way gets what time the app allows to finish.
            // So does the working show's writer: an edit just before
            // quitting is on disk before the process ends.
            // And the writers of the other kept files.
            let writes: Vec<_> = [this.doc.writes(), this.remote.writes(), this.remembered.writes()].into_iter().flatten().collect();
            let (busy, executor) = (this.saves.busy.clone(), cx.background_executor().clone());
            async move {
                while busy.load(std::sync::atomic::Ordering::Acquire) || writes.iter().any(|w| !w.idle()) {
                    executor.timer(std::time::Duration::from_millis(5)).await;
                }
            }
        })
        .detach();
        let focus = cx.focus_handle();
        window.focus(&focus);
        let ticker = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(crate::output::DMX_INTERVAL).await;
                if this.update(cx, |this, cx| this.tick(cx)).is_err() {
                    break;
                }
            }
        });
        let mut console = Console {
            show: Watched::default(),
            engine: Engine::new(),
            output,
            playback: Playback::new(),
            holding: 0,
            news: false,
            doc,
            epoch: Instant::now(),
            #[cfg(test)]
            fake_now: None,
            focus,
            view: View::Live,
            selected: BTreeSet::new(),
            cue_selected: None,
            editing: None,
            invalid: None,
            pointer: Pointer::default(),
            color_mode: ColorMode::Swatches,
            hue: 0.0,
            blind: false,
            settings_open: false,
            settings_tab: SettingsTab::default(),
            add: AddForm::default(),
            library,
            editor: None,
            menu: None,
            serial_ports: Vec::new(),
            midi_ports: Vec::new(),
            bridges,
            remembered,
            remote,
            saves: files::Saves::default(),
            notice: None,
            live: LiveGrid::default(),
            was_busy: false,
            dmx_error: None,
            _ticker: ticker,
        };
        let dirty = console.doc.dirty;
        console.search_library("");
        console.add.t = console.library.get("airsplice/dimmer");
        console.refresh_ports(cx);
        console.output.set_hue_bridges(&console.bridges.paired);
        console.load_show(show);
        let problems = [console.doc.problem.take(), console.remembered.problem.take(), console.remote.set_aside.take(), console.bridges.problem.take()];
        problems.into_iter().for_each(|problem| console.report(problem));
        if let Some(stage) = stage {
            console.playing(|c| c.engine = Engine::restore(&c.show, stage));
        }
        console.doc.dirty = dirty;
        console.playback.listen(console.remote.commands());
        // From here the DMX thread keeps playback's time, on this clock.
        if !console.output.is_silent() {
            let (playback, epoch) = (console.playback.clone(), console.epoch);
            console.output.drive(move |wire| playback.step(|| epoch.elapsed().as_secs_f64(), wire));
        }
        console
    }

    pub(super) fn now(&self) -> f64 {
        #[cfg(test)]
        if let Some(t) = self.fake_now {
            return t;
        }
        self.epoch.elapsed().as_secs_f64()
    }

    /// Put a show in place, with nothing active and nothing set.
    fn load_show(&mut self, show: Show) {
        // The new show's OSC and MIDI fixtures are sent their values afresh.
        self.output.forget_fixtures();
        self.playing(|c| {
            c.show = show.into();
            c.engine = Engine::new();
        });
        self.selected.clear();
        self.cue_selected = None;
        self.blind = false;
        self.editing = None;
        self.editor = None;
        self.menu = None;
        self.reset_add_form();
    }

    fn reset_add_form(&mut self) {
        self.add.channel = self.show.next_channel();
        self.add.address = self.show.next_address(self.add.universe, self.add.footprint()).unwrap_or(1);
    }

    /// The show changed: keep it, and redraw.
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.doc.edited();
        self.persist(cx);
    }

    /// Keep the working show between launches, and redraw.
    fn persist(&mut self, cx: &mut Context<Self>) {
        self.doc.keep(&self.show);
        self.push_frame();
        cx.notify();
    }

    /// Hand the DMX thread's playback the stage as it is now. It works out
    /// the levels from it, at every interval, by itself.
    pub(super) fn push_frame(&mut self) {
        self.exchange();
        // No DMX thread (a test's console): the levels are worked out here.
        if self.output.is_silent() && self.holding == 0 {
            self.playback.render(self.now(), &self.output);
        }
    }

    /// Take in what playback did by itself since the last time (a follow,
    /// what the remote asked for), then give it the engine and the show as
    /// they are here.
    fn exchange(&mut self) {
        let news = self.playback.publish(&mut self.engine, &self.show, self.holding > 0);
        self.news |= news.is_any();
        for notice in news.notices {
            self.notice = notice;
        }
    }

    /// Do something that moves playback from here (GO, BACK, Record, the
    /// master: anything but setting values by hand). It is done to the
    /// stage as playback has it now, and playback starts nothing by itself
    /// meanwhile, so a follow that falls due at the same instant goes
    /// either before `f` or after it, never across it.
    pub(super) fn playing<R>(&mut self, f: impl FnOnce(&mut Self) -> R) -> R {
        self.holding += 1;
        self.exchange();
        let done = f(self);
        self.holding -= 1;
        self.push_frame();
        done
    }

    /// What the window does every `DMX_INTERVAL`. Nothing on the way out
    /// waits for it: fades, follows and the remote are the DMX thread's.
    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        // No DMX thread (a test's console): its work is done here.
        if self.output.is_silent() {
            self.playback.step(|| now, &self.output);
        }
        self.engine.settle(now);
        self.exchange();
        let busy = self.engine.is_busy(now) || self.pointer.drag.is_some();
        self.keep_stage(false);
        // The Open Fixture Library, read off this thread, is in the search.
        let arrived = self.library.arrived();
        if arrived {
            self.add.found = self.library.search(&self.add.query);
        }
        let dmx_error = self.output.dmx_error();
        let dmx_changed = dmx_error != self.dmx_error;
        self.dmx_error = dmx_error;
        if arrived || dmx_changed || self.tick_hue() || std::mem::take(&mut self.news) || busy || self.was_busy {
            cx.notify();
        }
        self.was_busy = busy;
    }

    /// Send what cue `number` triggers, off this thread: what was sent is
    /// said when playback's news is next taken in. Called inside `playing`,
    /// so playback has the show as it is here.
    fn fire(&mut self, number: CueNumber) {
        if self.show.cues.iter().any(|c| c.number == number) {
            self.playback.trigger(number, &self.output);
        }
    }

    /// Say that a file kept from last time was set aside, after any other
    /// that was: each is a file the operator may want back.
    pub fn report(&mut self, problem: Option<String>) {
        let Some(problem) = problem else { return };
        self.notice = Some(match self.notice.take() {
            Some((before, true)) => (format!("{before}; {problem}"), true),
            _ => (problem, true),
        });
    }

    pub(super) fn set_notice(&mut self, text: impl Into<String>, error: bool) {
        self.notice = Some((text.into(), error));
    }

    pub(super) fn open_settings(&mut self, _: &OpenSettings, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.settings_open = !self.settings_open;
        cx.notify();
    }

    pub(super) fn show_view(&mut self, view: View, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.view = view;
        // An interface plugged in since: in the lists.
        if view == View::Patch {
            self.refresh_ports(cx);
        }
        cx.notify();
    }

    /// The key that runs `action`, for hints.
    pub(super) fn key_for(window: &Window, action: &dyn gpui::Action) -> String {
        window.keystroke_text_for(action)
    }

    /// Where each selected parameter's value comes from, for coloring.
    pub(super) fn source(&self, key: Key) -> crate::engine::Source {
        match self.blind_cue() {
            Some(n) => self.engine.cue_source(&self.show, key, n),
            None => self.engine.source(&self.show, key),
        }
    }
}

#[cfg(test)]
mod tests;
