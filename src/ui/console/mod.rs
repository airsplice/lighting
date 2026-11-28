//! The console window's state and what the user can do to it: the cue list
//! on the left, the channels (Live) or the patch in the middle, the
//! programmer on the right, playback along the bottom. Drawing is in
//! `ui::view`.
//!
//! `Console` is the root: it owns the show, the playback engine and the
//! output, and the models below, and coordinates between them. The models
//! hold their own state and logic and need no window, so their tests are
//! plain unit tests:
//!
//! | Model | Holds |
//! |---|---|
//! | `document` | the show's file, unsaved changes, the working show kept between launches |
//! | `field` | which fields can be typed in, and the text of the one being typed in |
//! | `pointer` | the drag under way, where draggable controls were drawn, pad geometry |
//! | `selection` | how a click changes which channels are selected; the color mode |
//!
//! The rest are `impl Console` by area, each acting across the show, the
//! engine and the models: `playback`, `blind`, `programmer`, `drag`, `cues`,
//! `typing`, `patch` and `files`. The tests that drive the whole window are
//! in `tests/`, by the same areas.

mod blind;
mod cues;
mod document;
mod drag;
mod field;
mod files;
mod patch;
mod playback;
mod pointer;
mod programmer;
mod selection;
mod typing;

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::{App, Context, FocusHandle, KeyBinding, KeyDownEvent, PathPromptOptions, Pixels, Point, PromptLevel, Task, Window, actions};

pub use document::Document;
pub use field::{Editing, Field, Typed};
pub use pointer::{Drag, PadGrab, Pointer};
pub use selection::ColorMode;

use super::color;
use super::widgets::BoundsCell;
use crate::engine::{self, Engine, Key, Look};
use crate::output::{Frame, Output};
use crate::show::{self, CueNumber, FixtureKind, MscFormat, Param, Protocol, Show};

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

/// The patch's "Add fixtures" form.
pub struct AddForm {
    pub kind: FixtureKind,
    pub count: u32,
    pub channel: u32,
    pub universe: u16,
    pub address: u16,
}

pub struct Console {
    pub(super) show: Show,
    pub(super) engine: Engine,
    pub(super) output: Output,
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
    pub(super) add: AddForm,
    /// A message for the status bar: what a cue sent, or what went wrong.
    pub(super) notice: Option<(String, bool)>,
    /// Playback was moving at the last tick, so the view is redrawn.
    was_busy: bool,
    _ticker: Task<()>,
}

impl Console {
    pub fn new(store: Option<PathBuf>, output: Output, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let (doc, show) = Document::open(store);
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
            show: Show::default(),
            engine: Engine::new(),
            output,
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
            add: AddForm { kind: FixtureKind::Dimmer, count: 1, channel: 1, universe: 1, address: 1 },
            notice: None,
            was_busy: false,
            _ticker: ticker,
        };
        let dirty = console.doc.dirty;
        console.load_show(show);
        console.doc.dirty = dirty;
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
        self.show = show;
        self.engine = Engine::new();
        self.selected.clear();
        self.cue_selected = None;
        self.blind = false;
        self.editing = None;
        self.reset_add_form();
        self.push_frame();
    }

    fn reset_add_form(&mut self) {
        self.add.channel = self.show.next_channel();
        self.add.address = self.show.next_address(self.add.universe, self.add.kind.footprint()).unwrap_or(1);
    }

    /// The show changed: keep it, and redraw.
    pub(super) fn changed(&mut self, cx: &mut Context<Self>) {
        self.doc.dirty = true;
        self.persist(cx);
    }

    /// Keep the working show between launches, and redraw.
    fn persist(&mut self, cx: &mut Context<Self>) {
        self.doc.keep(&self.show);
        self.push_frame();
        cx.notify();
    }

    /// Hand the DMX thread the levels on stage now.
    pub(super) fn push_frame(&self) {
        let now = self.now();
        self.output.set_frame(Frame {
            universes: self.engine.universes(&self.show, now),
            protocol: Some(self.show.output.protocol),
            host: self.show.output.dmx_host.clone(),
        });
    }

    fn tick(&mut self, cx: &mut Context<Self>) {
        let now = self.now();
        if let Some(fired) = self.engine.tick(&self.show, now) {
            self.fire(fired);
        }
        let busy = self.engine.is_busy(now) || self.pointer.drag.is_some();
        self.push_frame();
        if busy || self.was_busy {
            cx.notify();
        }
        self.was_busy = busy;
    }

    /// Send what cue `number` triggers.
    fn fire(&mut self, number: CueNumber) {
        let Some(cue) = self.show.cues.iter().find(|c| c.number == number) else { return };
        let (osc, msc) = (cue.osc.clone(), cue.msc.clone());
        let mut sent = Vec::new();
        let mut failed = None;
        if !osc.trim().is_empty() {
            match self.output.send_osc(&self.show.output, &osc) {
                Ok(s) => sent.push(format!("OSC {s}")),
                Err(e) => failed = Some(e),
            }
        }
        if !msc.trim().is_empty() {
            match self.output.send_msc(&self.show.output, &msc) {
                Ok(s) => sent.push(format!("MSC {s}")),
                Err(e) => failed = Some(e),
            }
        }
        self.notice = match failed {
            Some(e) => Some((format!("Cue {number}: {e}"), true)),
            None if !sent.is_empty() => Some((format!("Cue {number} sent {}", sent.join(", ")), false)),
            None => None,
        };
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
        cx.notify();
    }

    /// The key that runs `action`, for hints.
    pub(super) fn key_for(window: &Window, action: &dyn gpui::Action) -> String {
        window.keystroke_text_for(action)
    }

    /// Where each selected parameter's value comes from, for coloring.
    pub(super) fn source(&self, key: Key) -> crate::engine::Source {
        match self.blind_cue() {
            Some(n) => engine::cue_source(&self.show, key, n),
            None => self.engine.source(&self.show, key),
        }
    }
}

#[cfg(test)]
mod tests;
