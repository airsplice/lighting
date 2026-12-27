//! The patch: finding fixture types in the library and adding them, the
//! fixture editor, and the output settings.

use airsplice_fixture::{Address, Attribute, Control, Destination, FixtureType, Midi, Mode, Protocol as Speaks, Range};

use super::*;
use crate::show::library::{self, Found, Library};

/// The patch's "Add fixtures" form: the library search, the type chosen
/// and its mode, how many, and where they go.
pub struct AddForm {
    pub query: String,
    pub found: Vec<Found>,
    /// Where the list of them is scrolled to.
    pub scroll: gpui::UniformListScrollHandle,
    pub t: Option<FixtureType>,
    pub mode: usize,
    pub count: u32,
    pub channel: u32,
    pub universe: u16,
    pub address: u16,
    pub host: String,
    pub port: u16,
    pub midi_port: String,
    pub midi_channel: u8,
    /// Philips Hue lights chosen: their bridge and id.
    pub lights: BTreeSet<(String, String)>,
}

impl Default for AddForm {
    fn default() -> Self {
        AddForm {
            query: String::new(),
            found: Vec::new(),
            scroll: gpui::UniformListScrollHandle::default(),
            t: None,
            mode: 0,
            count: 1,
            channel: 1,
            universe: 1,
            address: 1,
            host: "127.0.0.1".into(),
            port: 9000,
            midi_port: String::new(),
            midi_channel: 1,
            lights: BTreeSet::new(),
        }
    }
}

impl AddForm {
    pub fn mode(&self) -> Option<&Mode> {
        self.t.as_ref().and_then(|t| t.modes.get(self.mode))
    }

    /// DMX channels each fixture takes.
    pub fn footprint(&self) -> u16 {
        self.mode().map_or(1, Mode::footprint).max(1)
    }

    /// Adds lights from a Philips Hue bridge.
    pub fn is_hue(&self) -> bool {
        self.mode().is_some_and(|m| m.protocol == Speaks::Hue)
    }

    /// Where the first fixture goes.
    pub fn destination(&self) -> Destination {
        match self.mode().map_or(Speaks::Dmx, |m| m.protocol) {
            Speaks::Dmx => Destination::Dmx { universe: self.universe, address: self.address },
            Speaks::Osc => Destination::Osc { host: self.host.clone(), port: self.port },
            Speaks::Midi => Destination::Midi { port: self.midi_port.clone(), channel: self.midi_channel },
            // The first light chosen; the lights are patched one by one.
            Speaks::Hue => {
                let (bridge, light) = self.lights.first().cloned().unwrap_or_default();
                Destination::Hue { bridge, light }
            }
        }
    }
}

/// The names of a type's modes or of a mode's controls, in order.
fn names<T>(of: &[T], name: impl Fn(&T) -> &String) -> Vec<&str> {
    of.iter().map(|t| name(t).as_str()).collect()
}

/// The names that changed between two lists of the same things, old then
/// new. A name counts as changed only when the lists are the same length
/// and it is in the same place, gone from the new list, with a name in its
/// place the old list did not have. So taking one out, adding one or moving
/// one renames nothing: what was called Red is still Red.
fn renamed<'a>(before: &[&'a str], after: &[&'a str]) -> Vec<(&'a str, &'a str)> {
    if before.len() != after.len() {
        return Vec::new();
    }
    before.iter().zip(after).filter(|(b, a)| !after.contains(b) && !before.contains(a)).map(|(b, a)| (*b, *a)).collect()
}

/// A fixture type being made or changed.
#[derive(Clone, Debug, PartialEq)]
pub struct TypeEditor {
    pub t: FixtureType,
    /// As it was, to carry cue values over when controls are renamed.
    pub original: Option<FixtureType>,
    /// The type it is a copy of, when made from a patched fixture: saving
    /// moves that type's fixtures onto it.
    pub replaces: Option<String>,
    /// The mode shown.
    pub mode: usize,
    /// The control whose ranges are open.
    pub open: Option<usize>,
}

/// A list of choices open over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    /// A control's attribute, in the editor.
    Attribute(usize),
}

/// A new control for `protocol`, after `controls`.
pub fn new_control(protocol: Speaks, controls: &[Control]) -> Control {
    let n = controls.len() + 1;
    let address = match protocol {
        Speaks::Dmx => {
            let next = controls.iter().filter_map(|c| match &c.address {
                Address::Dmx(ch) => ch.iter().max().copied(),
                _ => None,
            });
            Address::Dmx(vec![next.max().unwrap_or(0) + 1])
        }
        Speaks::Osc => Address::Osc { path: format!("/control/{n}"), min: 0.0, max: 1.0 },
        Speaks::Midi => Address::Midi(Midi::Cc((n as u8).min(127))),
        // Not made by hand (`Speaks::EDITABLE`).
        Speaks::Hue => Address::Hue(airsplice_fixture::hue::Hue::Brightness),
    };
    Control { name: format!("Control {n}"), attribute: Attribute::Other, address, default: 0, ranges: Vec::new(), other: Default::default() }
}

/// A mode's controls moved to `protocol`, each with an address in it,
/// keeping their names and what they do.
fn to_protocol(mode: &mut Mode, protocol: Speaks) {
    if mode.protocol == protocol {
        return;
    }
    mode.protocol = protocol;
    let mut done: Vec<Control> = Vec::new();
    for c in std::mem::take(&mut mode.controls) {
        let fresh = new_control(protocol, &done);
        done.push(Control { address: fresh.address, default: 0, ranges: Vec::new(), ..c });
    }
    mode.controls = done;
}

/// A mode as a choice: its name and size.
pub fn mode_label(m: &Mode) -> String {
    match m.protocol {
        Speaks::Dmx => {
            let n = m.footprint();
            format!("{} ({n} {})", m.name, if n == 1 { "channel" } else { "channels" })
        }
        p => format!("{} ({})", m.name, p.label()),
    }
}

/// Where the library keeps types made or imported here: `fixtures` beside
/// the working show.
pub fn fixtures_dir(store: Option<&Path>) -> Option<PathBuf> {
    Some(store?.parent()?.join("fixtures"))
}

/// GDTF files read and converted: each with what it came from, and the type
/// and what could not be kept, or why it could not be read.
type Converted = Vec<(PathBuf, Result<(FixtureType, Vec<String>), String>)>;

impl Console {
    pub(super) fn new_library(store: Option<&Path>) -> Library {
        Library::new(fixtures_dir(store))
    }

    /// Search the library for what is typed.
    pub(in crate::ui) fn search_library(&mut self, query: &str) {
        self.add.query = query.into();
        self.add.found = self.library.search(query);
        // Another search's best are at its top.
        self.add.scroll.scroll_to_item(0, gpui::ScrollStrategy::Top);
    }

    /// Choose a type to add, with its first mode.
    pub(in crate::ui) fn choose_type(&mut self, key: &str, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let Some(t) = self.library.get(key).or_else(|| self.desk.show.types.iter().find(|t| t.key == key).cloned()) else { return };
        self.add.t = Some(t);
        self.set_add_mode(0, cx);
    }

    pub(in crate::ui) fn set_add_mode(&mut self, mode: usize, cx: &mut Context<Self>) {
        self.add.mode = mode;
        if self.add.mode().is_some_and(|m| m.protocol == Speaks::Midi) && self.add.midi_port.is_empty() {
            self.add.midi_port = self.midi_ports.first().cloned().unwrap_or_default();
        }
        self.add.address = self.desk.show.next_address(self.add.universe, self.add.footprint()).unwrap_or(self.add.address);
        cx.notify();
    }

    pub(in crate::ui) fn set_add_midi_port(&mut self, port: String, cx: &mut Context<Self>) {
        self.add.midi_port = port;
        cx.notify();
    }

    pub(in crate::ui) fn set_fixture_midi_port(&mut self, channel: u32, port: String, cx: &mut Context<Self>) {
        if let Some(Destination::Midi { port: p, .. }) = self.desk.show.patch.iter_mut().find(|f| f.channel == channel).map(|f| &mut f.at) {
            *p = port;
        }
        self.changed(cx);
    }

    pub(in crate::ui) fn add_fixtures(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let Some(t) = self.add.t.clone() else {
            self.desk.set_notice("Choose a fixture type first", true);
            cx.notify();
            return;
        };
        if self.add.is_hue() {
            match self.add_hue_lights() {
                Ok(done) => {
                    self.desk.set_notice(done, false);
                    self.reset_add_form();
                    self.changed(cx);
                }
                Err(e) => {
                    self.desk.set_notice(e, true);
                    cx.notify();
                }
            }
            return;
        }
        let mode = t.modes.get(self.add.mode).map(|m| m.name.clone()).unwrap_or_default();
        let (count, channel) = (self.add.count, self.add.channel);
        match self.desk.show.add_fixtures(&t, &mode, count, channel, self.add.destination()) {
            Ok(()) => {
                let title = t.title();
                self.desk.set_notice(
                    if count == 1 { format!("Patched channel {channel}: {title}") } else { format!("Patched channels {channel} thru {}: {title}", channel + count - 1) },
                    false,
                );
                self.reset_add_form();
            }
            Err(e) => self.desk.set_notice(e.to_string(), true),
        }
        self.changed(cx);
    }

    pub(in crate::ui) fn remove_fixture(&mut self, channel: u32, cx: &mut Context<Self>) {
        self.desk.show.remove_fixture(channel);
        self.desk.selected.remove(&channel);
        self.desk.engine.programmer.retain(|(c, _), _| *c != channel);
        self.reset_add_form();
        self.changed(cx);
    }

    pub(in crate::ui) fn set_protocol(&mut self, protocol: Protocol, cx: &mut Context<Self>) {
        self.desk.show.output.protocol = protocol;
        if protocol.is_usb() && self.desk.show.output.usb_port.is_empty() {
            self.desk.show.output.usb_port = self.serial_ports.first().map(|p| p.path.clone()).unwrap_or_default();
        }
        self.changed(cx);
    }

    pub(in crate::ui) fn set_usb_port(&mut self, path: String, cx: &mut Context<Self>) {
        self.desk.show.output.usb_port = path;
        self.changed(cx);
    }

    /// Look for serial ports, MIDI outputs and Hue lights again (an
    /// interface plugged in, a light added to the bridge).
    pub(in crate::ui) fn refresh_ports(&mut self, cx: &mut Context<Self>) {
        if self.desk.output.opens_devices() {
            self.serial_ports = crate::output::serial::ports();
            self.midi_ports = crate::output::midi::outputs();
            self.desk.output.look_for_hue_lights();
        }
        cx.notify();
    }

    pub(in crate::ui) fn set_msc_format(&mut self, format: MscFormat, cx: &mut Context<Self>) {
        self.desk.show.output.msc_format = format;
        self.changed(cx);
    }

    pub(in crate::ui) fn import_gdtf(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let rx = cx.prompt_for_paths(PathPromptOptions { files: true, directories: false, multiple: true, prompt: Some("Import".into()) });
        cx.spawn_in(window, async move |this, cx| {
            if let Ok(Ok(Some(paths))) = rx.await {
                // Reading and converting the files is the slow part, and
                // is done off the UI thread; only keeping them is not.
                let converted = cx.background_executor().spawn(async move { Self::read_gdtf_files(&paths) }).await;
                let _ = this.update(cx, |this, cx| this.keep_gdtf_files(converted, cx));
            }
        })
        .detach();
    }

    fn read_gdtf_files(paths: &[PathBuf]) -> Converted {
        paths.iter().map(|p| (p.clone(), Library::read_gdtf(p))).collect()
    }

    fn keep_gdtf_files(&mut self, converted: Converted, cx: &mut Context<Self>) {
        let mut problems = Vec::new();
        let mut last = None;
        for (p, result) in converted {
            let key = result.and_then(|(t, dropped)| {
                let key = t.key.clone();
                self.library.save(t)?;
                Ok((key, dropped))
            });
            match key {
                Ok((key, dropped)) => {
                    problems.extend(dropped);
                    last = Some(key);
                }
                Err(e) => problems.push(format!("{}: {e}", p.file_name().map_or_else(|| p.display().to_string(), |n| n.to_string_lossy().into_owned()))),
            }
        }
        let query = self.add.query.clone();
        self.search_library(&query);
        if let Some(key) = last {
            self.choose_type(&key, cx);
        }
        if !problems.is_empty() {
            self.desk.set_notice(problems.join("; "), true);
        }
        cx.notify();
    }

    // ---- the editor -----------------------------------------------------------

    /// Make a new type, or a copy of `from` to change. Made from a patched
    /// fixture (`replaces`), saving moves that type's fixtures onto it.
    pub(in crate::ui) fn new_fixture_type(&mut self, from: Option<&str>, replaces: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let key = self.library.new_key();
        let source = from.and_then(|k| self.desk.show.types.iter().find(|t| t.key == k).cloned().or_else(|| self.library.get(k)));
        let t = match &source {
            Some(t) => FixtureType { key, model: format!("{} (copy)", t.model), ..t.clone() },
            None => FixtureType {
                key,
                manufacturer: String::new(),
                model: "New fixture".into(),
                modes: vec![Mode { name: "Standard".into(), protocol: Speaks::Dmx, controls: vec![Control::dmx("Intensity", Attribute::Intensity, vec![1])], other: Default::default() }],
                other: Default::default(),
            },
        };
        self.editor = Some(TypeEditor { t, original: source.clone(), replaces: replaces.then(|| from.map(String::from)).flatten(), mode: 0, open: None });
        self.menu = None;
        self.editing = Some(Editing::new(Field::Editor(EditorField::Model), String::new()));
        cx.notify();
    }

    /// Change a type: one made here in place; the console's own and the
    /// Open Fixture Library's as a copy. From the patch (`patched`), the
    /// copy takes that type's fixtures.
    pub(in crate::ui) fn edit_fixture_type(&mut self, key: &str, patched: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        if key == library::HUE {
            self.desk.set_notice("A Hue light's controls are fixed by the light", false);
            cx.notify();
            return;
        }
        let builtin = key.starts_with(library::OWN_PREFIX) || key.starts_with("ofl/");
        if !builtin && (self.library.is_own(key) || self.desk.show.types.iter().any(|t| t.key == key)) {
            let t = self.desk.show.types.iter().find(|t| t.key == key).cloned().or_else(|| self.library.get(key));
            if let Some(t) = t {
                self.editor = Some(TypeEditor { original: Some(t.clone()), t, replaces: None, mode: 0, open: None });
                self.menu = None;
            }
            cx.notify();
        } else {
            self.new_fixture_type(Some(key), patched, cx);
        }
    }

    /// Change the type being edited.
    pub(in crate::ui) fn edit(&mut self, cx: &mut Context<Self>, f: impl FnOnce(&mut TypeEditor)) {
        self.commit_editing(cx);
        if let Some(e) = self.editor.as_mut() {
            f(e);
            e.mode = e.mode.min(e.t.modes.len().saturating_sub(1));
        }
        cx.notify();
    }

    pub(in crate::ui) fn close_editor(&mut self, cx: &mut Context<Self>) {
        self.editing = None;
        self.editor = None;
        self.menu = None;
        cx.notify();
    }

    /// Keep the type being edited: in the library, and in the show if it is
    /// patched. Its fixtures keep their mode if it still has it or it was
    /// renamed, else take the first; cue values follow controls that were
    /// renamed, and stay where they are when one was added, removed or moved.
    pub(in crate::ui) fn save_fixture_type(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let Some(e) = self.editor.clone() else { return };
        if let Some(p) = e.t.problem() {
            self.desk.set_notice(p, true);
            cx.notify();
            return;
        }
        if let Err(err) = self.library.save(e.t.clone()) {
            self.desk.set_notice(format!("Not saved: {err}"), true);
            cx.notify();
            return;
        }
        let old_key = e.replaces.clone().unwrap_or_else(|| e.t.key.clone());
        let moved: Vec<u32> = self.desk.show.patch.iter().filter(|f| f.type_key == old_key).map(|f| f.channel).collect();
        if !moved.is_empty() {
            let first = e.t.modes[0].name.clone();
            let mut renames: Vec<(u32, Param, Param)> = Vec::new();
            for f in self.desk.show.patch.iter_mut().filter(|f| moved.contains(&f.channel)) {
                let before = e.original.as_ref().and_then(|o| o.mode(&f.mode));
                // A fixture follows its mode through a rename.
                if e.t.mode(&f.mode).is_none()
                    && let Some(o) = &e.original
                    && let Some((_, to)) = renamed(&names(&o.modes, |m| &m.name), &names(&e.t.modes, |m| &m.name)).into_iter().find(|(from, _)| *from == f.mode)
                {
                    f.mode = to.to_owned();
                }
                if let (Some(b), Some(a)) = (before, e.t.mode(&f.mode)) {
                    for (from, to) in renamed(&names(&b.controls, |c| &c.name), &names(&a.controls, |c| &c.name)) {
                        renames.push((f.channel, Param::named(from), Param::named(to)));
                    }
                }
                f.type_key = e.t.key.clone();
                if e.t.mode(&f.mode).is_none() {
                    f.mode = first.clone();
                }
            }
            // Every value is taken out before any is put back, so one
            // rename can never land on another's.
            for cue in &mut self.desk.show.cues {
                let taken: Vec<_> = renames.iter().filter_map(|(channel, from, to)| Some((*channel, *to, cue.moves.get_mut(channel)?.remove(from)?))).collect();
                for (channel, to, v) in taken {
                    cue.moves.entry(channel).or_default().insert(to, v);
                }
            }
            let taken: Vec<_> = renames.iter().filter_map(|(channel, from, to)| Some(((*channel, *to), self.desk.engine.programmer.remove(&(*channel, *from))?))).collect();
            for (key, v) in taken {
                self.desk.engine.programmer.insert(key, v);
            }
            self.desk.show.put_type(e.t.clone());
            self.desk.show.drop_unused_types();
            self.desk.set_notice(format!("Saved {}", e.t.title()), false);
            self.changed(cx);
        }
        let query = self.add.query.clone();
        self.search_library(&query);
        self.editor = None;
        self.choose_type(&e.t.key, cx);
        cx.notify();
    }

    /// Delete a type made here from the library; a show using it keeps its
    /// copy.
    pub(in crate::ui) fn delete_fixture_type(&mut self, key: &str, cx: &mut Context<Self>) {
        self.library.delete(key);
        if self.add.t.as_ref().is_some_and(|t| t.key == key) {
            self.add.t = None;
        }
        let query = self.add.query.clone();
        self.search_library(&query);
        self.editor = None;
        cx.notify();
    }

    pub(in crate::ui) fn editor_add_mode(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            let protocol = e.t.modes.get(e.mode).map_or(Speaks::Dmx, |m| m.protocol);
            let n = e.t.modes.len() + 1;
            e.t.modes.push(Mode { name: format!("Mode {n}"), protocol, controls: vec![new_control(protocol, &[])], other: Default::default() });
            e.mode = e.t.modes.len() - 1;
            e.open = None;
        });
    }

    pub(in crate::ui) fn editor_remove_mode(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            if e.t.modes.len() > 1 {
                e.t.modes.remove(e.mode);
                e.open = None;
            }
        });
    }

    pub(in crate::ui) fn editor_protocol(&mut self, protocol: Speaks, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            if let Some(m) = e.t.modes.get_mut(e.mode) {
                to_protocol(m, protocol);
            }
        });
    }

    pub(in crate::ui) fn editor_add_control(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            if let Some(m) = e.t.modes.get_mut(e.mode) {
                let c = new_control(m.protocol, &m.controls);
                m.controls.push(c);
            }
        });
    }

    pub(in crate::ui) fn editor_remove_control(&mut self, c: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            if let Some(m) = e.t.modes.get_mut(e.mode)
                && c < m.controls.len()
            {
                m.controls.remove(c);
                e.open = None;
            }
        });
    }

    /// A DMX control on one, two or three channels from its first.
    pub(in crate::ui) fn editor_bits(&mut self, c: usize, channels: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            let Some(control) = e.t.modes.get_mut(e.mode).and_then(|m| m.controls.get_mut(c)) else { return };
            let Address::Dmx(ch) = &control.address else { return };
            let first = ch.first().copied().unwrap_or(1);
            let old = control.steps();
            control.address = Address::Dmx((first..first + channels as u16).collect());
            // Defaults and ranges keep their place in the travel.
            let new = control.steps();
            let scale = |v: u32| ((v as f64 / old as f64) * new as f64).round() as u32;
            control.default = scale(control.default);
            for r in &mut control.ranges {
                r.from = scale(r.from);
                r.to = if r.to == old { new } else { scale(r.to + 1).saturating_sub(1).max(r.from) };
            }
        });
    }

    pub(in crate::ui) fn editor_midi_kind(&mut self, c: usize, kind: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            let Some(control) = e.t.modes.get_mut(e.mode).and_then(|m| m.controls.get_mut(c)) else { return };
            let n = match control.address {
                Address::Midi(Midi::Cc(n) | Midi::Note(n)) => n,
                _ => 0,
            };
            control.address = Address::Midi(match kind {
                0 => Midi::Cc(n),
                1 => Midi::Note(n),
                2 => Midi::Program,
                _ => Midi::Pitch,
            });
            control.default = control.default.min(control.steps());
            control.ranges.clear();
        });
    }

    pub(in crate::ui) fn editor_add_range(&mut self, c: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            if let Some(control) = e.t.modes.get_mut(e.mode).and_then(|m| m.controls.get_mut(c)) {
                let from = control.ranges.last().map_or(0, |r| (r.to + 1).min(control.steps()));
                control.ranges.push(Range { from, to: control.steps(), label: String::new(), other: Default::default() });
                e.open = Some(c);
            }
        });
    }

    pub(in crate::ui) fn editor_remove_range(&mut self, c: usize, r: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            if let Some(control) = e.t.modes.get_mut(e.mode).and_then(|m| m.controls.get_mut(c))
                && r < control.ranges.len()
            {
                control.ranges.remove(r);
            }
        });
    }

    pub(in crate::ui) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
        cx.notify();
    }

    pub(in crate::ui) fn pick_attribute(&mut self, c: usize, a: Attribute, cx: &mut Context<Self>) {
        self.edit(cx, |e| {
            if let Some(control) = e.t.modes.get_mut(e.mode).and_then(|m| m.controls.get_mut(c)) {
                control.attribute = a;
            }
        });
        self.menu = None;
    }

    /// What an editor field holds.
    pub(in crate::ui) fn editor_text(&self, field: EditorField) -> String {
        let Some(e) = &self.editor else { return String::new() };
        let mode = e.t.modes.get(e.mode);
        let control = |c: usize| mode.and_then(|m| m.controls.get(c));
        match field {
            EditorField::Manufacturer => e.t.manufacturer.clone(),
            EditorField::Model => e.t.model.clone(),
            EditorField::ModeName => mode.map(|m| m.name.clone()).unwrap_or_default(),
            EditorField::ControlName(c) => control(c).map(|c| c.name.clone()).unwrap_or_default(),
            EditorField::ControlChannel(c) => control(c)
                .and_then(|c| match &c.address {
                    Address::Dmx(ch) => ch.first().map(u16::to_string),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::ControlDefault(c) => control(c)
                .map(|c| match c.address {
                    // An OSC default is in its own units.
                    Address::Osc { min, max, .. } => format!("{}", ((min + (max - min) * c.default_level() as f32) * 1000.0).round() / 1000.0),
                    _ => c.default.to_string(),
                })
                .unwrap_or_default(),
            EditorField::OscPath(c) => control(c)
                .and_then(|c| match &c.address {
                    Address::Osc { path, .. } => Some(path.clone()),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::OscMin(c) | EditorField::OscMax(c) => control(c)
                .and_then(|c| match c.address {
                    Address::Osc { min, max, .. } => Some(if matches!(field, EditorField::OscMin(_)) { min } else { max }.to_string()),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::MidiNumber(c) => control(c)
                .and_then(|c| match c.address {
                    Address::Midi(Midi::Cc(n) | Midi::Note(n)) => Some(n.to_string()),
                    _ => None,
                })
                .unwrap_or_default(),
            EditorField::RangeFrom(c, r) => control(c).and_then(|c| c.ranges.get(r)).map(|r| r.from.to_string()).unwrap_or_default(),
            EditorField::RangeTo(c, r) => control(c).and_then(|c| c.ranges.get(r)).map(|r| r.to.to_string()).unwrap_or_default(),
            EditorField::RangeLabel(c, r) => control(c).and_then(|c| c.ranges.get(r)).map(|r| r.label.clone()).unwrap_or_default(),
        }
    }

    /// Apply what was typed into an editor field.
    pub(in crate::ui) fn apply_editor_field(&mut self, field: EditorField, text: &str) -> Result<(), String> {
        let Some(e) = self.editor.as_mut() else { return Ok(()) };
        let whole = |what: &str, max: u32| -> Result<u32, String> { text.parse::<u32>().ok().filter(|n| *n <= max).ok_or_else(|| format!("{what}: 0 to {max}")) };
        match field {
            EditorField::Manufacturer => e.t.manufacturer = text.into(),
            EditorField::Model => {
                if text.is_empty() {
                    return Err("a model name".into());
                }
                e.t.model = text.into();
            }
            _ => {
                let Some(mode) = e.t.modes.get_mut(e.mode) else { return Ok(()) };
                if field == EditorField::ModeName {
                    if text.is_empty() {
                        return Err("a mode name".into());
                    }
                    mode.name = text.into();
                    return Ok(());
                }
                let c = match field {
                    EditorField::ControlName(c)
                    | EditorField::ControlChannel(c)
                    | EditorField::ControlDefault(c)
                    | EditorField::OscPath(c)
                    | EditorField::OscMin(c)
                    | EditorField::OscMax(c)
                    | EditorField::MidiNumber(c)
                    | EditorField::RangeFrom(c, _)
                    | EditorField::RangeTo(c, _)
                    | EditorField::RangeLabel(c, _) => c,
                    _ => return Ok(()),
                };
                let Some(control) = mode.controls.get_mut(c) else { return Ok(()) };
                let steps = control.steps();
                match field {
                    EditorField::ControlName(_) => {
                        if text.is_empty() {
                            return Err("a control name".into());
                        }
                        control.name = text.into();
                    }
                    EditorField::ControlChannel(_) => {
                        let first = text.parse::<u16>().ok().filter(|n| (1..=512).contains(n)).ok_or("channel: 1 to 512")?;
                        if let Address::Dmx(ch) = &mut control.address {
                            let n = ch.len().max(1) as u16;
                            *ch = (first..first + n).collect();
                        }
                    }
                    EditorField::ControlDefault(_) => {
                        control.default = match control.address {
                            Address::Osc { min, max, .. } => {
                                let v: f32 = text.parse().ok().filter(|v: &f32| v.is_finite()).ok_or("a number")?;
                                if max == min { 0 } else { control.step(((v - min) / (max - min)) as f64) }
                            }
                            _ => whole("default", steps)?,
                        };
                    }
                    EditorField::OscPath(_) => {
                        if let Address::Osc { path, .. } = &mut control.address {
                            *path = if text.starts_with('/') { text.into() } else { format!("/{text}") };
                        }
                    }
                    EditorField::OscMin(_) | EditorField::OscMax(_) => {
                        let v: f32 = text.parse().ok().filter(|v: &f32| v.is_finite()).ok_or("a number")?;
                        if let Address::Osc { min, max, .. } = &mut control.address {
                            if matches!(field, EditorField::OscMin(_)) { *min = v } else { *max = v }
                        }
                    }
                    EditorField::MidiNumber(_) => {
                        let n = whole("number", 127)? as u8;
                        if let Address::Midi(Midi::Cc(x) | Midi::Note(x)) = &mut control.address {
                            *x = n;
                        }
                    }
                    EditorField::RangeFrom(_, r) | EditorField::RangeTo(_, r) | EditorField::RangeLabel(_, r) => {
                        let Some(range) = control.ranges.get_mut(r) else { return Ok(()) };
                        match field {
                            EditorField::RangeFrom(..) => range.from = whole("from", steps)?,
                            EditorField::RangeTo(..) => range.to = whole("to", steps)?,
                            _ => range.label = text.into(),
                        }
                    }
                    _ => {}
                }
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn new_controls_and_protocol_changes() {
        let a = new_control(Speaks::Dmx, &[]);
        let b = new_control(Speaks::Dmx, &[Control::dmx("A", Attribute::Pan, vec![1, 2])]);
        assert_eq!((a.address, b.address), (Address::Dmx(vec![1]), Address::Dmx(vec![3])));
        let mut m = Mode { name: "M".into(), protocol: Speaks::Dmx, controls: vec![Control::dmx("Dim", Attribute::Intensity, vec![1])], other: Default::default() };
        to_protocol(&mut m, Speaks::Midi);
        assert_eq!((m.controls[0].name.as_str(), m.controls[0].attribute), ("Dim", Attribute::Intensity), "keeps its name and what it does");
        assert_eq!(m.controls[0].address, Address::Midi(Midi::Cc(1)));
        assert!(m.problem().is_none());
        assert_eq!(mode_label(&m), "M (MIDI)");
        assert_eq!(fixtures_dir(Some(Path::new("/c/airsplice-lighting/working.airsplice"))), Some(PathBuf::from("/c/airsplice-lighting/fixtures")));
    }

    #[test]
    fn only_a_name_changed_in_place_is_a_rename() {
        let was = ["Intensity", "Red", "Green", "Blue"];
        assert_eq!(renamed(&was, &["Dimmer", "Red", "Green", "Blue"]), [("Intensity", "Dimmer")]);
        assert_eq!(renamed(&was, &["Level", "R", "Green", "Blue"]), [("Intensity", "Level"), ("Red", "R")]);
        // One taken out: the rest moved up a place and are who they were.
        assert_eq!(renamed(&was, &["Red", "Green", "Blue"]), []);
        // One added, at either end.
        assert_eq!(renamed(&was, &["Intensity", "Red", "Green", "Blue", "White"]), []);
        // Moved about, and two that swapped names.
        assert_eq!(renamed(&was, &["Red", "Intensity", "Green", "Blue"]), []);
        // One taken out and another added in the same edit: Intensity is
        // not Red, and Blue is not White.
        assert_eq!(renamed(&was, &["Red", "Green", "Blue", "White"]), []);
    }
}
