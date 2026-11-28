//! The console window: the cue list on the left, the channels (Live) or the
//! patch in the middle, the programmer on the right, playback along the
//! bottom.

use std::cell::RefCell;
use std::collections::{BTreeSet, HashMap};
use std::path::{Path, PathBuf};
use std::time::Instant;

use gpui::{App, Context, FocusHandle, KeyBinding, KeyDownEvent, PathPromptOptions, Pixels, Point, PromptLevel, Task, Window, actions};
use serde::{Deserialize, Serialize};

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

/// Something that can be typed into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Field {
    CueNumber,
    CueLabel,
    CueFade,
    CueFollow,
    CueOsc,
    CueMsc,
    FixtureName(u32),
    FixtureUniverse(u32),
    FixtureAddress(u32),
    AddCount,
    AddChannel,
    AddUniverse,
    AddAddress,
    DmxHost,
    OscHost,
    OscPort,
    MscDevice,
    /// A value in the programmer, for the selected channels.
    Param(Param),
    /// The selected channels' color as hex, hue, saturation, brightness.
    Hex,
    Hue,
    Saturation,
    Brightness,
}

impl Field {
    pub fn id(self) -> gpui::SharedString {
        format!("field-{self:?}").into()
    }

    /// Sets the programmer, not the show.
    pub fn is_programmer(self) -> bool {
        matches!(self, Field::Param(_) | Field::Hex | Field::Hue | Field::Saturation | Field::Brightness)
    }
}

pub struct Editing {
    pub field: Field,
    pub text: String,
    /// The text is selected: the first key typed replaces it, as in any
    /// number box.
    pub fresh: bool,
}

/// What a mouse drag is moving.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Drag {
    Param(Param),
    Master,
    /// The color picker's hue strip, and its saturation and brightness
    /// square.
    Hue,
    SatVal,
    /// The pan and tilt pad.
    PanTilt,
}

/// How the programmer sets color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ColorMode {
    Swatches,
    Hsv,
    Rgb,
}

impl ColorMode {
    pub const ALL: [ColorMode; 3] = [ColorMode::Swatches, ColorMode::Hsv, ColorMode::Rgb];

    pub fn label(self) -> &'static str {
        match self {
            ColorMode::Swatches => "Swatches",
            ColorMode::Hsv => "HSV",
            ColorMode::Rgb => "RGB",
        }
    }
}

/// Where a pan and tilt drag started: the pointer, and pan and tilt then.
#[derive(Clone, Copy, Debug)]
pub struct PadGrab {
    pub at: Point<Pixels>,
    pub pan: f32,
    pub tilt: f32,
    pub fine: bool,
}

/// The patch's "Add fixtures" form.
pub struct AddForm {
    pub kind: FixtureKind,
    pub count: u32,
    pub channel: u32,
    pub universe: u16,
    pub address: u16,
}

/// What is saved between launches: the show being worked on, and the
/// file it came from.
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

pub struct Console {
    pub(super) show: Show,
    pub(super) engine: Engine,
    pub(super) output: Output,
    /// Where the working show is kept between launches.
    store: Option<PathBuf>,
    /// The show file last opened or saved.
    pub(super) file: Option<PathBuf>,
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
    pub(super) drag: Option<Drag>,
    pub(super) pad_grab: Option<PadGrab>,
    pub(super) color_mode: ColorMode,
    /// The picker's last hue, kept for greys and black, which have none.
    pub(super) hue: f32,
    /// Changed since last saved to a file.
    pub(super) dirty: bool,
    /// A save or open dialog is showing: another is not opened over it.
    dialog_open: bool,
    /// Editing the cue open in the cue editor without playing it: the
    /// channels show its look, and what is set goes into it.
    pub(super) blind: bool,
    pub(super) slider_bounds: RefCell<HashMap<Drag, BoundsCell>>,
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
        let working: Working = store
            .as_deref()
            .and_then(|p| std::fs::read(p).ok())
            .and_then(|bytes| {
                serde_json::from_slice(&bytes).map_err(|e| log::warn!("ignoring the unreadable working show: {e}")).ok()
            })
            .unwrap_or_default();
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
            store,
            file: working.file,
            epoch: Instant::now(),
            #[cfg(test)]
            fake_now: None,
            focus,
            view: View::Live,
            selected: BTreeSet::new(),
            cue_selected: None,
            editing: None,
            invalid: None,
            drag: None,
            pad_grab: None,
            color_mode: ColorMode::Swatches,
            hue: 0.0,
            dirty: false,
            dialog_open: false,
            blind: false,
            slider_bounds: RefCell::default(),
            settings_open: false,
            add: AddForm { kind: FixtureKind::Dimmer, count: 1, channel: 1, universe: 1, address: 1 },
            notice: None,
            was_busy: false,
            _ticker: ticker,
        };
        console.load_show(working.show);
        console.dirty = working.dirty;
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
        self.dirty = true;
        self.persist(cx);
    }

    /// Keep the working show between launches, and redraw.
    fn persist(&mut self, cx: &mut Context<Self>) {
        self.keep_working();
        self.push_frame();
        cx.notify();
    }

    /// Write the working show where it is kept between launches.
    fn keep_working(&self) {
        if let Some(store) = &self.store {
            let working = Working { file: self.file.clone(), show: self.show.clone(), dirty: self.dirty };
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
        let busy = self.engine.is_busy(now) || self.drag.is_some();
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

    // ---- playback -----------------------------------------------------------

    pub(super) fn go(&mut self, _: &Go, _: &mut Window, cx: &mut Context<Self>) {
        let now = self.now();
        match self.engine.go(&self.show, now) {
            Some(n) => self.fire(n),
            None if self.show.cues.is_empty() => self.set_notice("No cues yet: set some levels and press Record", false),
            None => self.set_notice("End of the cue list", false),
        }
        self.push_frame();
        cx.notify();
    }

    pub(super) fn go_to(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        let now = self.now();
        if let Some(n) = self.engine.go_to(&self.show, number, now) {
            self.fire(n);
        }
        self.push_frame();
        cx.notify();
    }

    pub(super) fn back(&mut self, _: &Back, _: &mut Window, cx: &mut Context<Self>) {
        let now = self.now();
        self.engine.back(&self.show, now);
        self.push_frame();
        cx.notify();
    }

    pub(super) fn release(&mut self, _: &Release, _: &mut Window, cx: &mut Context<Self>) {
        let now = self.now();
        self.engine.release(&self.show, now);
        self.push_frame();
        cx.notify();
    }

    pub(super) fn record(&mut self, _: &Record, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if let Some(n) = self.blind_cue() {
            self.set_notice(format!("Editing cue {n} blind: changes are already in it"), false);
            cx.notify();
            return;
        }
        let after = self.cue_selected.filter(|n| self.show.cues.iter().any(|c| c.number == *n));
        match self.engine.record(&mut self.show, after) {
            Ok(n) => {
                self.cue_selected = Some(n);
                self.set_notice(self.stored_notice("Recorded", n), false);
            }
            Err(e) => self.set_notice(e.to_string(), true),
        }
        self.changed(cx);
    }

    /// The cue Update adds to: the one open in the cue editor, or else
    /// the active one.
    pub(super) fn update_target(&self) -> Option<CueNumber> {
        self.cue_selected.filter(|n| self.show.cues.iter().any(|c| c.number == *n)).or(self.engine.active())
    }

    pub(super) fn update(&mut self, _: &Update, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if let Some(n) = self.blind_cue() {
            self.set_notice(format!("Editing cue {n} blind: changes are already in it"), false);
            cx.notify();
            return;
        }
        let target = self.update_target();
        match self.engine.update(&mut self.show, target) {
            Ok(n) => self.set_notice(self.stored_notice("Updated", n), false),
            Err(e) => self.set_notice(e.to_string(), true),
        }
        self.changed(cx);
    }

    /// What Record or Update says: whether what was set is still on stage.
    fn stored_notice(&self, what: &str, n: CueNumber) -> String {
        if self.engine.programmer.is_empty() {
            format!("{what} cue {n}")
        } else {
            format!("{what} cue {n}. What you set stays on stage until you Clear.")
        }
    }

    // ---- blind ------------------------------------------------------------------

    /// The cue being edited blind.
    pub(super) fn blind_cue(&self) -> Option<CueNumber> {
        self.cue_selected.filter(|n| self.blind && self.show.cues.iter().any(|c| c.number == *n))
    }

    pub(super) fn toggle_blind(&mut self, _: &Blind, _: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if self.blind {
            self.blind = false;
        } else if self.cue_selected.is_some() {
            self.blind = true;
            self.view = View::Live;
        } else {
            self.set_notice("Click a cue first to edit it blind", false);
        }
        cx.notify();
    }

    /// The look the channels show: the cue being edited blind, or the stage.
    pub(super) fn look(&self) -> Look {
        match self.blind_cue() {
            Some(n) => engine::tracked(&self.show, Some(n)),
            None => self.engine.look(&self.show, self.now()),
        }
    }

    /// Set values: into the cue being edited blind, or the programmer.
    fn put(&mut self, values: Look) {
        let Some(n) = self.blind_cue() else {
            self.engine.programmer.extend(values);
            return;
        };
        let Some(at) = self.show.cues.iter().position(|c| c.number == n) else { return };
        engine::write(&mut self.show, at, &values);
        self.dirty = true;
        self.keep_working();
    }

    pub(super) fn clear_programmer(&mut self, _: &ClearProgrammer, _: &mut Window, cx: &mut Context<Self>) {
        self.engine.programmer.clear();
        self.push_frame();
        cx.notify();
    }

    pub(super) fn set_blackout(&mut self, on: bool, cx: &mut Context<Self>) {
        self.engine.blackout = on;
        self.push_frame();
        cx.notify();
    }

    pub(super) fn set_master(&mut self, level: f32, cx: &mut Context<Self>) {
        self.engine.grand_master = level.clamp(0.0, 1.0);
        self.push_frame();
        cx.notify();
    }

    // ---- selection and the programmer --------------------------------------

    /// Click a channel: select only it; with shift or the platform key,
    /// add it or take it away.
    pub(super) fn click_channel(&mut self, channel: u32, add: bool, cx: &mut Context<Self>) {
        if add {
            if !self.selected.remove(&channel) {
                self.selected.insert(channel);
            }
        } else if self.selected.len() == 1 && self.selected.contains(&channel) {
            self.selected.clear();
        } else {
            self.selected = [channel].into();
        }
        cx.notify();
    }

    pub(super) fn select_all(&mut self, _: &SelectAll, _: &mut Window, cx: &mut Context<Self>) {
        self.selected = self.show.patch.iter().map(|f| f.channel).collect();
        cx.notify();
    }

    pub(super) fn escape(&mut self, _: &Escape, _: &mut Window, cx: &mut Context<Self>) {
        if self.settings_open {
            self.settings_open = false;
        } else {
            self.selected.clear();
        }
        cx.notify();
    }

    /// Parameters of the selected channels, in console order.
    pub(super) fn selected_params(&self) -> Vec<Param> {
        let mut params: Vec<Param> =
            self.selected.iter().filter_map(|c| self.show.fixture(*c)).flat_map(|f| f.kind.params()).collect::<BTreeSet<_>>().into_iter().collect();
        params.sort_by_key(|p| Param::ALL.iter().position(|q| q == p));
        params
    }

    /// Set `param` by hand on every selected channel that has it.
    pub(super) fn set_param(&mut self, param: Param, value: f32, cx: &mut Context<Self>) {
        self.program(param, value);
        self.push_frame();
        cx.notify();
    }

    fn program(&mut self, param: Param, value: f32) {
        let value = value.clamp(0.0, 1.0);
        let value = if param.is_level() { (value * 255.0).round() / 255.0 } else { value };
        let values: Look = self
            .selected
            .iter()
            .copied()
            .filter(|c| self.show.fixture(*c).is_some_and(|f| f.kind.params().contains(&param)))
            .map(|c| ((c, param), value))
            .collect();
        self.put(values);
    }

    /// Set the selected channels to a color given as red, green and blue.
    /// An RGBW fixture makes the part the three share with its white.
    pub(super) fn set_rgb(&mut self, rgb: [f32; 3], cx: &mut Context<Self>) {
        self.program_rgb(rgb);
        self.push_frame();
        cx.notify();
    }

    fn program_rgb(&mut self, rgb: [f32; 3]) {
        let fixtures: Vec<(u32, bool)> = self
            .selected
            .iter()
            .filter_map(|c| self.show.fixture(*c))
            .filter(|f| f.kind.has_color())
            .map(|f| (f.channel, f.kind.params().contains(&Param::White)))
            .collect();
        let mut look = Look::new();
        for (channel, white) in fixtures {
            let values = if white { color::rgb_to_rgbw(rgb).to_vec() } else { rgb.to_vec() };
            for (param, v) in [Param::Red, Param::Green, Param::Blue, Param::White].into_iter().zip(values) {
                look.insert((channel, param), v.clamp(0.0, 1.0));
            }
        }
        self.put(look);
    }

    /// The color the first selected color fixture makes, as red, green and
    /// blue.
    pub(super) fn shown_rgb(&self) -> Option<[f32; 3]> {
        let look = self.look();
        let f = self.selected.iter().filter_map(|c| self.show.fixture(*c)).find(|f| f.kind.has_color())?;
        let get = |p: Param| look.get(&(f.channel, p)).copied().unwrap_or(p.home());
        let rgb = [get(Param::Red), get(Param::Green), get(Param::Blue)];
        Some(if f.kind.params().contains(&Param::White) { color::rgbw_to_rgb([rgb[0], rgb[1], rgb[2], get(Param::White)]) } else { rgb })
    }

    /// The shown color as hue, saturation and brightness. Greys and black
    /// keep the picker's last hue.
    pub(super) fn shown_hsv(&self) -> [f32; 3] {
        let [h, s, v] = color::rgb_to_hsv(self.shown_rgb().unwrap_or([1.0; 3]));
        [if s <= 0.001 || v <= 0.001 { self.hue } else { h }, s, v]
    }

    /// Set the selected channels' color from hue, saturation, brightness.
    pub(super) fn set_hsv(&mut self, [h, s, v]: [f32; 3], cx: &mut Context<Self>) {
        self.hue = h.rem_euclid(360.0);
        self.set_rgb(color::hsv_to_rgb(self.hue, s.clamp(0.0, 1.0), v.clamp(0.0, 1.0)), cx);
    }

    /// The programmer's tab order: the values with a field showing.
    pub(super) fn value_fields(&self) -> Vec<Param> {
        self.selected_params().into_iter().filter(|p| !p.is_color() || self.color_mode == ColorMode::Rgb).collect()
    }

    pub(super) fn full(&mut self, _: &Full, _: &mut Window, cx: &mut Context<Self>) {
        self.set_param(Param::Intensity, 1.0, cx);
    }

    pub(super) fn out(&mut self, _: &Out, _: &mut Window, cx: &mut Context<Self>) {
        self.set_param(Param::Intensity, 0.0, cx);
    }

    /// Set the selected channels' color: red, green, blue and white.
    pub(super) fn set_color(&mut self, rgbw: [f32; 4], cx: &mut Context<Self>) {
        for (param, v) in [Param::Red, Param::Green, Param::Blue, Param::White].into_iter().zip(rgbw) {
            self.set_param(param, v, cx);
        }
    }

    /// The value of `param` on the first selected channel that has it.
    pub(super) fn shown_value(&self, param: Param) -> Option<f32> {
        let look = self.look();
        self.selected.iter().find_map(|c| look.get(&(*c, param)).copied())
    }

    pub(super) fn start_drag(&mut self, drag: Drag, at: Point<Pixels>, fine: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.drag = Some(drag);
        if drag == Drag::PanTilt {
            self.start_pad(at, fine);
            cx.notify();
        } else {
            self.update_drag(at, fine, cx);
        }
    }

    /// Grab the pan and tilt pad: on the handle it moves from where it is,
    /// elsewhere it jumps to the pointer first.
    fn start_pad(&mut self, at: Point<Pixels>, fine: bool) {
        let pan = self.shown_value(Param::Pan).unwrap_or(0.5);
        let tilt = self.shown_value(Param::Tilt).unwrap_or(0.5);
        let bounds = self.slider_bounds.borrow().get(&Drag::PanTilt).and_then(|b| b.get());
        let (pan, tilt) = match bounds {
            Some(b) => {
                let handle = super::widgets::pad_point(b, pan, tilt);
                let near = (f32::from(handle.x - at.x)).abs() <= 14.0 && (f32::from(handle.y - at.y)).abs() <= 14.0;
                if near { (pan, tilt) } else { super::widgets::pad_values(b, at) }
            }
            None => (pan, tilt),
        };
        self.program(Param::Pan, pan);
        self.program(Param::Tilt, tilt);
        self.push_frame();
        self.pad_grab = Some(PadGrab { at, pan, tilt, fine });
    }

    pub(super) fn update_drag(&mut self, at: Point<Pixels>, fine: bool, cx: &mut Context<Self>) {
        let Some(drag) = self.drag else { return };
        let Some(bounds) = self.slider_bounds.borrow().get(&drag).cloned() else { return };
        if drag == Drag::PanTilt {
            let (Some(b), Some(grab)) = (bounds.get(), self.pad_grab) else { return };
            // Shift moves a tenth as far; switching it mid-drag carries on
            // from where the handle is.
            if grab.fine != fine {
                let pan = self.shown_value(Param::Pan).unwrap_or(grab.pan);
                let tilt = self.shown_value(Param::Tilt).unwrap_or(grab.tilt);
                self.pad_grab = Some(PadGrab { at, pan, tilt, fine });
                return;
            }
            let scale = if fine { 0.1 } else { 1.0 };
            let dx = f32::from(at.x - grab.at.x) / f32::from(b.size.width).max(1.0) * scale;
            let dy = f32::from(at.y - grab.at.y) / f32::from(b.size.height).max(1.0) * scale;
            self.program(Param::Pan, grab.pan + dx);
            self.program(Param::Tilt, grab.tilt - dy);
            self.push_frame();
            cx.notify();
            return;
        }
        if drag == Drag::SatVal {
            let Some(b) = bounds.get() else { return };
            let (s, v) = super::widgets::pad_values(b, at);
            let h = self.hue;
            self.set_hsv([h, s, v], cx);
            return;
        }
        let Some(f) = super::widgets::fraction_in(&bounds, at.x) else { return };
        match drag {
            Drag::Param(p) => self.set_param(p, f, cx),
            Drag::Master => self.set_master(f, cx),
            Drag::Hue => {
                let [_, s, v] = self.shown_hsv();
                // A grey or black has no hue to change: show it at full.
                let (s, v) = if s < 0.05 || v < 0.05 { (1.0, 1.0) } else { (s, v) };
                self.set_hsv([f * 360.0, s, v], cx);
            }
            Drag::SatVal | Drag::PanTilt => {}
        }
    }

    pub(super) fn end_drag(&mut self, cx: &mut Context<Self>) {
        self.drag = None;
        self.pad_grab = None;
        cx.notify();
    }

    pub(super) fn set_color_mode(&mut self, mode: ColorMode, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.color_mode = mode;
        cx.notify();
    }

    pub(super) fn slider_bounds(&self, drag: Drag) -> BoundsCell {
        self.slider_bounds.borrow_mut().entry(drag).or_default().clone()
    }

    // ---- cues -----------------------------------------------------------------

    pub(super) fn select_cue(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.cue_selected = Some(number);
        cx.notify();
    }

    /// Number every cue 1, 2, 3 and on, after asking.
    pub(super) fn renumber_cues(&mut self, _: &RenumberCues, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let count = self.show.cues.len();
        if self.show.cues.iter().enumerate().all(|(i, c)| c.number == CueNumber::whole(i as u32 + 1)) {
            self.set_notice(if count == 0 { "No cues to renumber".to_string() } else { format!("Cues are already 1 to {count}") }, false);
            cx.notify();
            return;
        }
        let answer = window.prompt(
            PromptLevel::Warning,
            &format!("Renumber the cues 1 to {count}?"),
            Some("Point cues become whole numbers. Cue numbers written in a script or sent by other cues' MSC will no longer match."),
            &["Renumber", "Cancel"],
            cx,
        );
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| {
                    let moved = this.engine.renumber_all(&mut this.show);
                    if let Some(sel) = this.cue_selected {
                        this.cue_selected = moved.iter().find(|(from, _)| *from == sel).map_or(Some(sel), |(_, to)| Some(*to));
                    }
                    this.set_notice(format!("Renumbered the cues 1 to {}", this.show.cues.len()), false);
                    this.changed(cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn delete_cue(&mut self, number: CueNumber, cx: &mut Context<Self>) {
        let now = self.now();
        self.engine.delete(&mut self.show, number, now);
        if self.cue_selected == Some(number) {
            self.cue_selected = None;
            self.blind = false;
        }
        self.set_notice(format!("Deleted cue {number}"), false);
        self.changed(cx);
    }

    // ---- typing ---------------------------------------------------------------

    /// The text a field holds when not being typed in.
    pub(super) fn field_text(&self, field: Field) -> String {
        let cue = self.cue_selected.and_then(|n| self.show.cues.iter().find(|c| c.number == n));
        let fixture = |c: u32| self.show.fixture(c);
        let secs = |s: f64| {
            let t = format!("{s:.2}");
            t.trim_end_matches('0').trim_end_matches('.').to_string()
        };
        match field {
            Field::CueNumber => cue.map(|c| c.number.to_string()).unwrap_or_default(),
            Field::CueLabel => cue.map(|c| c.label.clone()).unwrap_or_default(),
            Field::CueFade => cue.map(|c| secs(c.fade)).unwrap_or_default(),
            Field::CueFollow => cue.and_then(|c| c.follow).map(secs).unwrap_or_default(),
            Field::CueOsc => cue.map(|c| c.osc.clone()).unwrap_or_default(),
            Field::CueMsc => cue.map(|c| c.msc.clone()).unwrap_or_default(),
            Field::FixtureName(c) => fixture(c).map(|f| f.name.clone()).unwrap_or_default(),
            Field::FixtureUniverse(c) => fixture(c).map(|f| f.universe.to_string()).unwrap_or_default(),
            Field::FixtureAddress(c) => fixture(c).map(|f| f.address.to_string()).unwrap_or_default(),
            Field::AddCount => self.add.count.to_string(),
            Field::AddChannel => self.add.channel.to_string(),
            Field::AddUniverse => self.add.universe.to_string(),
            Field::AddAddress => self.add.address.to_string(),
            Field::DmxHost => self.show.output.dmx_host.clone(),
            Field::OscHost => self.show.output.osc_host.clone(),
            Field::OscPort => self.show.output.osc_port.to_string(),
            Field::MscDevice => self.show.output.msc_device.to_string(),
            Field::Param(p) => self.shown_value(p).map(|v| p.typed(v)).unwrap_or_default(),
            Field::Hex => self.shown_rgb().map(color::to_hex).unwrap_or_default(),
            Field::Hue => format!("{}", self.shown_hsv()[0].round() as u32 % 360),
            Field::Saturation => format!("{}", (self.shown_hsv()[1] * 100.0).round() as u32),
            Field::Brightness => format!("{}", (self.shown_hsv()[2] * 100.0).round() as u32),
        }
    }

    /// What a field shows: the typed text while typing in it.
    pub(super) fn field_shown(&self, field: Field) -> (String, bool) {
        match &self.editing {
            Some(e) if e.field == field => (e.text.clone(), true),
            _ => (self.field_text(field), false),
        }
    }

    pub(super) fn start_editing(&mut self, field: Field, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.editing = Some(Editing { field, text: self.field_text(field), fresh: field.is_programmer() });
        cx.notify();
    }

    /// Keys typed into the field being edited.
    pub(super) fn editing_key(&mut self, event: &KeyDownEvent, _: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if ks.modifiers.control || ks.modifiers.platform || ks.modifiers.alt {
            return;
        }
        let Some(editing) = self.editing.as_mut() else {
            // A number typed with channels selected is their intensity, as
            // on a desk's keypad: "5" "0" Enter sets 50%.
            let digit = ks.key_char.as_deref().filter(|c| c.len() == 1 && c.chars().all(|ch| ch.is_ascii_digit()));
            if let Some(d) = digit
                && self.view == View::Live
                && !self.settings_open
                && self.selected_params().contains(&Param::Intensity)
            {
                self.editing = Some(Editing { field: Field::Param(Param::Intensity), text: d.to_string(), fresh: false });
                cx.stop_propagation();
                cx.notify();
            }
            return;
        };
        match ks.key.as_str() {
            "enter" => self.commit_editing(cx),
            "tab" => {
                // Tab moves on through the programmer's values.
                let field = editing.field;
                let back = ks.modifiers.shift;
                self.commit_editing(cx);
                if let Field::Param(p) = field {
                    let fields = self.value_fields();
                    if let Some(i) = fields.iter().position(|q| *q == p) {
                        let next = if back { i.checked_sub(1) } else { Some(i + 1) };
                        if let Some(&q) = next.and_then(|n| fields.get(n)) {
                            self.start_editing(Field::Param(q), cx);
                        }
                    }
                }
            }
            "escape" => self.editing = None,
            "backspace" => {
                if editing.fresh {
                    editing.text.clear();
                } else {
                    editing.text.pop();
                }
                editing.fresh = false;
            }
            _ => match ks.key_char.as_ref().filter(|c| !c.chars().any(char::is_control)) {
                Some(ch) => {
                    if editing.fresh {
                        editing.text.clear();
                    }
                    editing.fresh = false;
                    editing.text.push_str(ch);
                }
                None => return,
            },
        }
        cx.stop_propagation();
        cx.notify();
    }

    /// Apply what was typed; a value that does not fit is refused, with
    /// the reason in the status bar.
    pub(super) fn commit_editing(&mut self, cx: &mut Context<Self>) {
        let Some(Editing { field, text, .. }) = self.editing.take() else { return };
        // Untouched: nothing to apply (and no rounding of what is there).
        if text == self.field_text(field) {
            if self.invalid == Some(field) {
                self.invalid = None;
            }
            cx.notify();
            return;
        }
        match self.apply_field(field, text.trim()) {
            Ok(()) => {
                if self.invalid == Some(field) {
                    self.invalid = None;
                }
                if field.is_programmer() {
                    self.push_frame();
                    cx.notify();
                } else {
                    self.changed(cx);
                }
            }
            Err(e) => {
                self.invalid = Some(field);
                self.set_notice(e, true);
                cx.notify();
            }
        }
    }

    fn apply_field(&mut self, field: Field, text: &str) -> Result<(), String> {
        fn number<T: std::str::FromStr + PartialOrd + std::fmt::Display>(text: &str, what: &str, min: T, max: T) -> Result<T, String> {
            match text.parse::<T>() {
                Ok(v) if v >= min && v <= max => Ok(v),
                _ => Err(format!("{what}: {min} to {max}")),
            }
        }
        let seconds = |text: &str| -> Result<f64, String> {
            match text.trim_end_matches('s').trim().parse::<f64>() {
                Ok(v) if (0.0..=3600.0).contains(&v) => Ok(v),
                _ => Err("a time in seconds, 0 to 3600".into()),
            }
        };
        let cue_number = self.cue_selected;
        let cue = |show: &mut Show| cue_number.and_then(|n| show.cues.iter().position(|c| c.number == n));
        match field {
            Field::CueNumber => {
                let (Some(from), Some(to)) = (cue_number, CueNumber::parse(text)) else {
                    return Err(format!("not a cue number: {text}"));
                };
                self.engine.renumber(&mut self.show, from, to).map_err(|e| e.to_string())?;
                self.cue_selected = Some(to);
            }
            Field::CueLabel | Field::CueFade | Field::CueFollow | Field::CueOsc | Field::CueMsc => {
                let Some(ix) = cue(&mut self.show) else { return Ok(()) };
                match field {
                    Field::CueLabel => self.show.cues[ix].label = text.into(),
                    Field::CueFade => self.show.cues[ix].fade = seconds(text)?,
                    Field::CueFollow => self.show.cues[ix].follow = if text.is_empty() { None } else { Some(seconds(text)?) },
                    Field::CueOsc => {
                        crate::output::packets::parse_osc(text)?;
                        self.show.cues[ix].osc = text.into();
                    }
                    Field::CueMsc => {
                        if !text.is_empty() {
                            crate::output::packets::parse_msc(text, 0, 0)?;
                        }
                        self.show.cues[ix].msc = text.into();
                    }
                    _ => unreachable!(),
                }
            }
            Field::FixtureName(c) => {
                if let Some(f) = self.show.patch.iter_mut().find(|f| f.channel == c) {
                    f.name = text.into();
                }
            }
            Field::FixtureUniverse(c) | Field::FixtureAddress(c) => {
                let Some(f) = self.show.patch.iter_mut().find(|f| f.channel == c) else { return Ok(()) };
                if let Field::FixtureUniverse(_) = field {
                    f.universe = number(text, "universe", 1, 63999)?;
                } else {
                    let last = 513 - f.kind.footprint();
                    f.address = number(text, "address", 1, last)?;
                }
            }
            Field::AddCount => self.add.count = number(text, "count", 1, 512)?,
            Field::AddChannel => self.add.channel = number(text, "channel", 1, 99999)?,
            Field::AddUniverse => {
                self.add.universe = number(text, "universe", 1, 63999)?;
                self.add.address = self.show.next_address(self.add.universe, self.add.kind.footprint()).unwrap_or(1);
            }
            Field::AddAddress => self.add.address = number(text, "address", 1, 512)?,
            Field::DmxHost => {
                if !text.is_empty() {
                    crate::output::destination(self.show.output.protocol, text, 1)?;
                }
                self.show.output.dmx_host = text.into();
            }
            Field::OscHost => {
                if text.is_empty() {
                    return Err("an OSC host, such as 127.0.0.1".into());
                }
                self.show.output.osc_host = text.into();
            }
            Field::OscPort => self.show.output.osc_port = number(text, "port", 1, 65535)?,
            Field::MscDevice => {
                let d: u8 = number(text, "device ID", 0, 127)?;
                if (112..127).contains(&d) {
                    return Err("device ID: 0 to 111, or 127 for every device".into());
                }
                self.show.output.msc_device = d;
            }
            Field::Param(p) => {
                let v = p.parse_typed(text).ok_or_else(|| p.typed_range())?;
                self.program(p, v);
            }
            Field::Hex => {
                let rgb = color::parse_hex(text).ok_or("a hex color, such as #FF8000")?;
                self.program_rgb(rgb);
            }
            Field::Hue | Field::Saturation | Field::Brightness => {
                let [mut h, mut s, mut v] = self.shown_hsv();
                match field {
                    Field::Hue => h = number(text.trim_end_matches('°'), "hue", 0.0, 360.0)?,
                    Field::Saturation => s = number(text.trim_end_matches('%'), "saturation", 0.0, 100.0)? / 100.0,
                    _ => v = number(text.trim_end_matches('%'), "brightness", 0.0, 100.0)? / 100.0,
                }
                self.hue = h.rem_euclid(360.0);
                self.program_rgb(color::hsv_to_rgb(self.hue, s, v));
            }
        }
        Ok(())
    }

    // ---- patch ------------------------------------------------------------------

    pub(super) fn set_add_kind(&mut self, kind: FixtureKind, cx: &mut Context<Self>) {
        self.add.kind = kind;
        self.add.address = self.show.next_address(self.add.universe, kind.footprint()).unwrap_or(self.add.address);
        cx.notify();
    }

    pub(super) fn add_fixtures(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let a = &self.add;
        match self.show.add_fixtures(a.kind, a.count, a.channel, a.universe, a.address) {
            Ok(()) => {
                let (kind, count, channel) = (a.kind, a.count, a.channel);
                self.set_notice(
                    if count == 1 { format!("Patched channel {channel}: {}", kind.label()) } else { format!("Patched channels {channel} thru {}: {}", channel + count - 1, kind.label()) },
                    false,
                );
                self.reset_add_form();
            }
            Err(e) => self.set_notice(e.to_string(), true),
        }
        self.changed(cx);
    }

    pub(super) fn remove_fixture(&mut self, channel: u32, cx: &mut Context<Self>) {
        self.show.remove_fixture(channel);
        self.selected.remove(&channel);
        self.engine.programmer.retain(|(c, _), _| *c != channel);
        self.reset_add_form();
        self.changed(cx);
    }

    // ---- settings -----------------------------------------------------------------

    pub(super) fn set_protocol(&mut self, protocol: Protocol, cx: &mut Context<Self>) {
        self.show.output.protocol = protocol;
        self.changed(cx);
    }

    pub(super) fn set_msc_format(&mut self, format: MscFormat, cx: &mut Context<Self>) {
        self.show.output.msc_format = format;
        self.changed(cx);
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

    // ---- show files -----------------------------------------------------------------

    /// The name the title bar shows.
    pub(super) fn show_name(&self) -> String {
        self.file.as_deref().and_then(Path::file_stem).map_or("Untitled show".into(), |s| s.to_string_lossy().into_owned())
    }

    fn is_empty(&self) -> bool {
        self.show.patch.is_empty() && self.show.cues.is_empty()
    }

    /// Replace the show, asking first unless there is nothing to lose.
    fn replace_show(&mut self, show: Show, file: Option<PathBuf>, window: &mut Window, cx: &mut Context<Self>) {
        if self.is_empty() || !self.dirty {
            self.file = file;
            self.load_show(show);
            self.dirty = false;
            self.persist(cx);
            return;
        }
        let detail = match &self.file {
            Some(f) => format!("Changes not saved to {} are lost.", f.display()),
            None => "This show has not been saved to a file.".into(),
        };
        let answer = window.prompt(PromptLevel::Warning, "Replace the current show?", Some(&detail), &["Replace", "Cancel"], cx);
        cx.spawn_in(window, async move |this, cx| {
            if answer.await == Ok(0) {
                let _ = this.update(cx, |this, cx| {
                    this.file = file;
                    this.load_show(show);
                    this.dirty = false;
                    this.persist(cx);
                });
            }
        })
        .detach();
    }

    pub(super) fn new_show(&mut self, _: &NewShow, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_show(Show::default(), None, window, cx);
    }

    pub(super) fn open_demo(&mut self, _: &OpenDemo, window: &mut Window, cx: &mut Context<Self>) {
        self.replace_show(Show::demo(), None, window, cx);
    }

    pub(super) fn open_show(&mut self, _: &OpenShow, window: &mut Window, cx: &mut Context<Self>) {
        if self.dialog_open {
            return;
        }
        self.dialog_open = true;
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: false, prompt: Some("Open Show".into()) });
        cx.spawn_in(window, async move |this, cx| {
            let chosen = rx.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.dialog_open = false;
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

    pub(super) fn save_show(&mut self, _: &SaveShow, window: &mut Window, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        match self.file.clone() {
            Some(file) => self.save_to(&file, cx),
            None => self.save_show_as(&SaveShowAs, window, cx),
        }
    }

    pub(super) fn save_show_as(&mut self, _: &SaveShowAs, window: &mut Window, cx: &mut Context<Self>) {
        // One dialog at a time: a second Save while one is showing does
        // nothing.
        if self.dialog_open {
            return;
        }
        self.commit_editing(cx);
        self.dialog_open = true;
        let folder = self.file.as_deref().and_then(Path::parent).map(Path::to_path_buf).filter(|f| f.is_dir()).or_else(dirs::document_dir).or_else(dirs::home_dir).unwrap_or_default();
        let name = format!("{}.{}", self.show_name(), show::EXTENSION);
        let rx = cx.prompt_for_new_path(&folder, Some(&name));
        cx.spawn_in(window, async move |this, cx| {
            // The dialog's answer: a path, none (cancelled), or what went wrong.
            let chosen: Result<Option<PathBuf>, String> = match rx.await {
                Ok(Ok(path)) => Ok(path),
                Ok(Err(e)) => Err(format!("{e:#}")),
                Err(_) => Err("the save dialog closed".into()),
            };
            let _ = this.update(cx, |this, cx| {
                this.dialog_open = false;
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

    pub(super) fn save_to(&mut self, path: &Path, cx: &mut Context<Self>) {
        // As the player does: the extension is added, never swapped in.
        let path = if airsplice_file::is_airsplice_file(path) {
            path.to_path_buf()
        } else {
            let mut named = path.as_os_str().to_owned();
            named.push(".");
            named.push(show::EXTENSION);
            PathBuf::from(named)
        };
        match self.show.save(&path) {
            Ok(()) => {
                self.set_notice(format!("Saved {}", path.display()), false);
                self.file = Some(path);
                self.dirty = false;
            }
            Err(e) => self.set_notice(format!("Not saved: {e:#}"), true),
        }
        self.persist(cx);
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
