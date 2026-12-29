//! The console window's state and what the user can do to it: the cue list
//! on the left, the channels (Live) or the patch in the middle, the
//! programmer on the right, playback along the bottom. Drawing is in
//! `ui::view`.
//!
//! `Console` is the root. The show, the playback engine and the output
//! are its `Desk` (`crate::desk`), which needs no window. The console holds
//! it as an `Entity<Desk>` and observes it, so a change to the desk
//! (through `desk.as_mut(cx)`) redraws the window; the console turns what
//! the user does into calls on it and draws it. What goes out is not
//! worked out here either: the DMX thread plays from a copy of the engine
//! and the show (see `crate::playback`), which `Desk::push_frame` keeps up
//! to date, so the levels never wait for the window. The models below hold
//! the window's own state and logic and need no window either, so their
//! tests are plain unit tests:
//!
//! | Model | Holds |
//! |---|---|
//! | `document` | the show's file, unsaved changes, the working show kept between launches |
//! | `field` | which fields can be typed in, and the text of the one being typed in |
//! | `pointer` | the drag under way, where draggable controls were drawn, pad geometry |
//! | `hue` | the Philips Hue bridges paired and their lights |
//! | `selection` | how a click changes which channels are selected; the color mode |
//! | `type_editor` | the fixture type being made or changed, and every edit to it |
//! | `timeline` | the custom preset open in the timeline, the point selected, the drag and the preview |
//!
//! The rest are `impl Console` by area, each acting across the show, the
//! engine and the models: `playback`, `blind`, `programmer`, `drag`, `cues`,
//! `typing`, `patch`, `hue`, `files` and `timeline`. The tests that drive the whole window are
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
mod timeline;
mod type_editor;
mod typing;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};

use gpui::{App, AppContext, Context, Entity, FocusHandle, KeyBinding, KeyDownEvent, PathPromptOptions, Pixels, Point, PromptLevel, Task, Window, actions};

pub use document::Document;
pub use field::{EditorField, Editing, Field, Typed};
pub use hue::Bridges;
pub use patch::{AddForm, Menu, mode_label};
pub use type_editor::TypeEditor;
pub use crate::desk::{PICKER, SHARED};
pub use pointer::{Drag, PadGrab, Pointer};
pub use selection::ColorMode;
pub use settings::SettingsTab;
pub use stage::Remembered;
pub use timeline::{Clock, Grab, Timeline};

use super::color;
use super::widgets::BoundsCell;
use crate::desk::Desk;
use crate::engine::Engine;
use crate::output::Output;
use crate::show::library::Library;
use crate::show::{self, CueNumber, Drives, Effect, MscFormat, Param, Preset, Protocol, Show};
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
    /// The show, the engine and the output: what the window draws and
    /// what the user's actions move.
    pub(super) desk: Entity<Desk>,
    /// The file the show came from, unsaved changes, the working show.
    pub(super) doc: Document,
    pub(super) focus: FocusHandle,
    pub(super) view: View,
    pub(super) editing: Option<Editing>,
    /// The field whose last typed value was refused.
    pub(super) invalid: Option<Field>,
    /// The drag under way, and where draggable controls were drawn.
    pub(super) pointer: Pointer,
    pub(super) color_mode: ColorMode,
    /// The picker's last hue, kept for greys and black, which have none.
    pub(super) hue: f32,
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
    /// The Live view's grid of tiles: where it is scrolled and how wide it was.
    pub(super) live: LiveGrid,
    /// The timeline, where a custom preset is drawn.
    pub(super) timeline: Timeline,
    /// Playback was moving at the last tick, so the view is redrawn.
    was_busy: bool,
    /// Ticks since the view was redrawn for an effect alone.
    effect_ticks: u32,
    /// Why DMX was not going out at the last tick, so the status bar is
    /// redrawn when that changes (the DMX thread died, was stuck, or
    /// recovered) with nothing else moving.
    dmx_error: Option<String>,
    _ticker: Task<()>,
}

/// The window is redrawn for a running effect once in this many ticks.
const EFFECT_REDRAW: u32 = 3;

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
            this.keep_stage(true, cx);
            // A save under way gets what time the app allows to finish.
            // So does the working show's writer: an edit just before
            // quitting is on disk before the process ends.
            // And the writers of the other kept files.
            let writes: Vec<_> = [this.doc.writes(), this.remote.writes(), this.remembered.writes(), Some(this.library.writes())].into_iter().flatten().collect();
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
        // The desk tells whoever observes it when it changes; the window
        // redraws then.
        let desk = cx.new(|_| Desk::new(output));
        cx.observe(&desk, |_, _, cx| cx.notify()).detach();
        let mut console = Console {
            desk,
            doc,
            focus,
            view: View::Live,
            editing: None,
            invalid: None,
            pointer: Pointer::default(),
            color_mode: ColorMode::Swatches,
            hue: 0.0,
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
            live: LiveGrid::default(),
            timeline: Timeline::default(),
            was_busy: false,
            effect_ticks: 0,
            dmx_error: None,
            _ticker: ticker,
        };
        let dirty = console.doc.dirty;
        console.search_library("");
        console.add.t = console.library.get("airsplice/dimmer");
        console.refresh_ports(cx);
        console.desk.read(cx).output.set_hue_bridges(&console.bridges.paired);
        console.load_show(show, cx);
        let problems = [console.doc.problem.take(), console.remembered.problem.take(), console.remote.set_aside.take(), console.bridges.problem.take()];
        problems.into_iter().for_each(|problem| console.desk.as_mut(cx).report(problem));
        // Fixture types set aside, after the files above.
        console.library.take_problems().into_iter().for_each(|problem| console.desk.as_mut(cx).report(Some(problem)));
        if let Some(stage) = stage {
            console.desk.as_mut(cx).playing(|d| d.engine = Engine::restore(&d.show, stage));
        }
        console.doc.dirty = dirty;
        console.desk.read(cx).playback.listen(console.remote.commands());
        console
    }

    pub(super) fn now(&self, cx: &App) -> f64 {
        self.desk.read(cx).now()
    }

    /// Put a show in place, with nothing active and nothing set.
    fn load_show(&mut self, show: Show, cx: &mut App) {
        self.desk.as_mut(cx).load_show(show);
        // The engine is new, so nothing of a preview is left to take off.
        self.timeline = Timeline { height: self.timeline.height, ..Timeline::default() };
        // A cue that starts a preset the show does not have does nothing: said.
        let missing = self.desk.read(cx).show.missing_presets();
        if let Some(first) = missing.first() {
            let more = if missing.len() > 1 { format!(" (and {} more like it)", missing.len() - 1) } else { String::new() };
            self.desk.as_mut(cx).set_notice(format!("In {first}{more}"), true);
        }
        self.editing = None;
        self.editor = None;
        self.menu = None;
        self.reset_add_form(cx);
    }

    fn reset_add_form(&mut self, cx: &App) {
        self.add.reset(&self.desk.read(cx).show);
    }

    /// The show changed: keep it, and redraw.
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.doc.edited();
        self.persist(cx);
    }

    /// Keep the working show between launches, and redraw.
    fn persist(&mut self, cx: &mut Context<Self>) {
        self.doc.keep(&self.desk.read(cx).show);
        self.desk.as_mut(cx).push_frame();
    }

    /// What the window does every `DMX_INTERVAL`. Nothing on the way out
    /// waits for it: fades, follows and the remote are the DMX thread's.
    fn tick(&mut self, cx: &mut Context<Self>) {
        // The desk says it changed only when playback moved or is moving.
        let (busy, animating) = self.desk.update(cx, |d, cx| {
            let busy = d.tick();
            if d.take_news() || busy {
                cx.notify();
            }
            (busy, d.animating())
        });
        let busy = busy || self.pointer.drag.is_some() || self.timeline.grab.is_some();
        // An effect alone moves the levels shown for as long as it runs,
        // which may be all night: the window follows it at a third of the
        // output's rate, which reads as moving and leaves the rest of the
        // time to everything else. What goes out is the DMX thread's, at
        // every interval.
        self.effect_ticks = if animating { (self.effect_ticks + 1) % EFFECT_REDRAW } else { 0 };
        let effect_due = animating && self.effect_ticks == 0;
        self.keep_stage(false, cx);
        // The Open Fixture Library, read off this thread, is in the search.
        for problem in self.library.take_problems() {
            self.desk.as_mut(cx).report(Some(problem));
        }
        let arrived = self.library.arrived();
        if arrived {
            self.add.found = self.library.search(&self.add.query);
        }
        let dmx_error = self.desk.read(cx).output.dmx_error();
        let dmx_changed = dmx_error != self.dmx_error;
        self.dmx_error = dmx_error;
        if arrived || dmx_changed || self.tick_hue(cx) || busy || self.was_busy || effect_due {
            cx.notify();
        }
        self.was_busy = busy;
    }

    /// Say that a file kept from last time was set aside (`Desk::report`).
    pub fn report(&mut self, problem: Option<String>, cx: &mut App) {
        self.desk.as_mut(cx).report(problem);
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
}

#[cfg(test)]
mod tests;
