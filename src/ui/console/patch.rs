//! The patch: finding fixture types in the library and adding them, the
//! fixture editor, and the output settings.

use airsplice_fixture::{Attribute, Control, Destination, FixtureType, Mode, Protocol as Speaks};

use super::*;
use crate::show::library::{self, Found, Library};
use super::hue::mode_for;
use crate::output::hue::Light;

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

    /// Choose `t` to add, with its first mode.
    pub fn choose(&mut self, t: FixtureType, show: &Show, midi_ports: &[String]) {
        self.t = Some(t);
        self.set_mode(0, show, midi_ports);
    }

    /// Add the type's `mode`: a MIDI one goes to the first MIDI output if
    /// none was chosen, and the address moves to the first free one that
    /// fits.
    pub fn set_mode(&mut self, mode: usize, show: &Show, midi_ports: &[String]) {
        self.mode = mode;
        if self.mode().is_some_and(|m| m.protocol == Speaks::Midi) && self.midi_port.is_empty() {
            self.midi_port = midi_ports.first().cloned().unwrap_or_default();
        }
        self.address = show.next_address(self.universe, self.footprint()).unwrap_or(self.address);
    }

    /// Add to `universe`, at its first free address.
    pub fn set_universe(&mut self, universe: u16, show: &Show) {
        self.universe = universe;
        self.address = show.next_address(universe, self.footprint()).unwrap_or(1);
    }

    /// Ready for the next fixtures: the next free channel and address.
    pub fn reset(&mut self, show: &Show) {
        self.channel = show.next_channel();
        self.address = show.next_address(self.universe, self.footprint()).unwrap_or(1);
    }

    /// `show` with the Hue lights chosen patched from the channel typed on,
    /// each named as its light, and what to say; all of them or none. The
    /// lights chosen are cleared once they are.
    pub fn patch_hue_lights(&mut self, show: &Show, lights: &[(String, Light)]) -> Result<(Show, String), String> {
        let t = self.t.clone().ok_or("Choose a fixture type first")?;
        let chosen: Vec<&(String, Light)> = lights.iter().filter(|(b, l)| self.lights.contains(&(b.clone(), l.id.clone()))).collect();
        if chosen.is_empty() {
            return Err("Choose the lights to add first".into());
        }
        let first = self.channel;
        let last = first + chosen.len() as u32 - 1;
        let mut show = show.clone();
        for (channel, (bridge, light)) in (first..).zip(&chosen) {
            show.add_fixtures(&t, mode_for(light.kind), 1, channel, Destination::Hue { bridge: bridge.clone(), light: light.id.clone() }).map_err(|e| e.to_string())?;
            if let Some(f) = show.patch.iter_mut().find(|f| f.channel == channel) {
                f.name = light.name.clone();
            }
        }
        self.lights.clear();
        Ok((show, if first == last { format!("Patched channel {first}: {}", chosen[0].1.name) } else { format!("Patched channels {first} thru {last}: Hue lights") }))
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

/// A list of choices open over the window.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Menu {
    /// A control's attribute, in the editor.
    Attribute(usize),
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
        let Some(t) = self.library.get(key).or_else(|| self.desk.read(cx).show.types.iter().find(|t| t.key == key).cloned()) else { return };
        self.add.choose(t, &self.desk.read(cx).show, &self.midi_ports);
        cx.notify();
    }

    pub(in crate::ui) fn set_add_mode(&mut self, mode: usize, cx: &mut Context<Self>) {
        self.add.set_mode(mode, &self.desk.read(cx).show, &self.midi_ports);
        cx.notify();
    }

    pub(in crate::ui) fn set_add_midi_port(&mut self, port: String, cx: &mut Context<Self>) {
        self.add.midi_port = port;
        cx.notify();
    }

    pub(in crate::ui) fn set_fixture_midi_port(&mut self, channel: u32, port: String, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).set_fixture_midi_port(channel, port);
        self.changed(cx);
    }

    pub(in crate::ui) fn add_fixtures(&mut self, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let Some(t) = self.add.t.clone() else {
            self.desk.as_mut(cx).set_notice("Choose a fixture type first", true);
            return;
        };
        if self.add.is_hue() {
            match self.add_hue_lights(cx) {
                Ok(done) => {
                    self.desk.as_mut(cx).set_notice(done, false);
                    self.reset_add_form(cx);
                    self.changed(cx);
                }
                Err(e) => {
                    self.desk.as_mut(cx).set_notice(e, true);
                }
            }
            return;
        }
        let mode = t.modes.get(self.add.mode).map(|m| m.name.clone()).unwrap_or_default();
        let (count, channel) = (self.add.count, self.add.channel);
        if self.desk.as_mut(cx).add_fixtures(&t, &mode, count, channel, self.add.destination()) {
            self.reset_add_form(cx);
        }
        self.changed(cx);
    }

    pub(in crate::ui) fn remove_fixture(&mut self, channel: u32, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).remove_fixture(channel);
        self.reset_add_form(cx);
        self.changed(cx);
    }

    pub(in crate::ui) fn set_protocol(&mut self, protocol: Protocol, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).set_protocol(protocol, self.serial_ports.first().map(|p| p.path.clone()));
        self.changed(cx);
    }

    pub(in crate::ui) fn set_usb_port(&mut self, path: String, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).show.output.usb_port = path;
        self.changed(cx);
    }

    /// Look for serial ports, MIDI outputs and Hue lights again (an
    /// interface plugged in, a light added to the bridge).
    pub(in crate::ui) fn refresh_ports(&mut self, cx: &mut Context<Self>) {
        let output = &self.desk.read(cx).output;
        self.serial_ports = output.serial_ports();
        self.midi_ports = output.midi_outputs();
        output.look_for_hue_lights();
        cx.notify();
    }

    pub(in crate::ui) fn set_msc_format(&mut self, format: MscFormat, cx: &mut Context<Self>) {
        self.desk.as_mut(cx).show.output.msc_format = format;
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
            self.desk.as_mut(cx).set_notice(problems.join("; "), true);
        }
        cx.notify();
    }

    // ---- the editor -----------------------------------------------------------

    /// Make a new type, or a copy of `from` to change. Made from a patched
    /// fixture (`replaces`), saving moves that type's fixtures onto it.
    pub(in crate::ui) fn new_fixture_type(&mut self, from: Option<&str>, replaces: bool, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        let key = self.library.new_key();
        let source = from.and_then(|k| self.desk.read(cx).show.types.iter().find(|t| t.key == k).cloned().or_else(|| self.library.get(k)));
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
            self.desk.as_mut(cx).set_notice("A Hue light's controls are fixed by the light", false);
            return;
        }
        let builtin = key.starts_with(library::OWN_PREFIX) || key.starts_with("ofl/");
        if !builtin && (self.library.is_own(key) || self.desk.read(cx).show.types.iter().any(|t| t.key == key)) {
            let t = self.desk.read(cx).show.types.iter().find(|t| t.key == key).cloned().or_else(|| self.library.get(key));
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
            e.keep_mode_in_range();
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
            self.desk.as_mut(cx).set_notice(p, true);
            return;
        }
        if let Err(err) = self.library.save(e.t.clone()) {
            self.desk.as_mut(cx).set_notice(format!("Not saved: {err}"), true);
            cx.notify();
            return;
        }
        let old_key = e.replaces.clone().unwrap_or_else(|| e.t.key.clone());
        if self.desk.as_mut(cx).retype(&old_key, &e.t, e.original.as_ref()) {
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
        self.edit(cx, |e| e.add_mode());
    }

    pub(in crate::ui) fn editor_remove_mode(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.remove_mode());
    }

    pub(in crate::ui) fn editor_protocol(&mut self, protocol: Speaks, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.set_protocol(protocol));
    }

    pub(in crate::ui) fn editor_add_control(&mut self, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.add_control());
    }

    pub(in crate::ui) fn editor_remove_control(&mut self, c: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.remove_control(c));
    }

    /// A DMX control on one, two or three channels from its first.
    pub(in crate::ui) fn editor_bits(&mut self, c: usize, channels: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.set_bits(c, channels));
    }

    pub(in crate::ui) fn editor_midi_kind(&mut self, c: usize, kind: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.set_midi_kind(c, kind));
    }

    pub(in crate::ui) fn editor_add_range(&mut self, c: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.add_range(c));
    }

    pub(in crate::ui) fn editor_remove_range(&mut self, c: usize, r: usize, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.remove_range(c, r));
    }

    pub(in crate::ui) fn toggle_menu(&mut self, menu: Menu, cx: &mut Context<Self>) {
        self.commit_editing(cx);
        self.menu = if self.menu == Some(menu) { None } else { Some(menu) };
        cx.notify();
    }

    pub(in crate::ui) fn pick_attribute(&mut self, c: usize, a: Attribute, cx: &mut Context<Self>) {
        self.edit(cx, |e| e.set_attribute(c, a));
        self.menu = None;
    }

    /// What an editor field holds.
    pub(in crate::ui) fn editor_text(&self, field: EditorField) -> String {
        self.editor.as_ref().map(|e| e.text(field)).unwrap_or_default()
    }

    /// Apply what was typed into an editor field.
    pub(in crate::ui) fn apply_editor_field(&mut self, field: EditorField, text: &str) -> Result<(), String> {
        self.editor.as_mut().map_or(Ok(()), |e| e.apply(field, text))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_add_form_follows_the_mode_and_universe_to_the_next_free_address() {
        let mut show = Show::default();
        let dimmer = Library::new(None).get("airsplice/dimmer").expect("the dimmer");
        show.add_fixtures(&dimmer, &dimmer.modes[0].name, 4, 1, Destination::Dmx { universe: 1, address: 1 }).unwrap();
        let mut form = AddForm::default();
        form.choose(dimmer.clone(), &show, &["Synth".into()]);
        assert_eq!((form.mode, form.address, form.midi_port.as_str()), (0, 5, ""), "after the four patched; not MIDI");
        form.set_universe(2, &show);
        assert_eq!(form.address, 1);
        form.reset(&show);
        assert_eq!((form.channel, form.address), (5, 1));
        let midi = FixtureType { key: "own/m".into(), manufacturer: String::new(), model: "M".into(), modes: vec![Mode { name: "M".into(), protocol: Speaks::Midi, controls: vec![super::super::type_editor::new_control(Speaks::Midi, &[])], other: Default::default() }], other: Default::default() };
        form.choose(midi, &show, &["Synth".into(), "Other".into()]);
        assert_eq!(form.midi_port, "Synth", "the first MIDI output when none was chosen");
        assert_eq!(form.destination(), Destination::Midi { port: "Synth".into(), channel: 1 });
    }

    #[test]
    fn hue_lights_are_patched_all_or_none_and_named_as_their_lights() {
        use crate::output::hue::Kind;
        let hue = Library::new(None).get(library::HUE).expect("the Hue type");
        let light = |id: &str, name: &str, kind| ("b1".to_string(), Light { id: id.into(), name: name.into(), kind, mirek: (153, 500) });
        let lights = [light("c", "Floor", Kind::Color), light("w", "Porch", Kind::White)];
        let mut form = AddForm::default();
        let show = Show::default();
        assert_eq!(form.patch_hue_lights(&show, &lights).err().as_deref(), Some("Choose a fixture type first"));
        form.choose(hue, &show, &[]);
        assert_eq!(form.patch_hue_lights(&show, &lights).err().as_deref(), Some("Choose the lights to add first"));
        form.lights = [("b1".to_string(), "c".to_string()), ("b1".to_string(), "w".to_string())].into();
        form.channel = 7;
        let (patched, said) = form.patch_hue_lights(&show, &lights).unwrap();
        assert_eq!(said, "Patched channels 7 thru 8: Hue lights");
        assert_eq!(patched.patch.iter().map(|f| (f.channel, f.name.as_str(), f.mode.as_str())).collect::<Vec<_>>(), [(7, "Floor", "Color"), (8, "Porch", "White")]);
        assert!(form.lights.is_empty(), "the lights chosen are cleared");
        assert!(show.patch.is_empty(), "the show given is left as it was");
    }

    #[test]
    fn fixture_types_made_here_are_kept_beside_the_working_show() {
        assert_eq!(fixtures_dir(Some(Path::new("/c/airsplice-lighting/working.airsplice"))), Some(PathBuf::from("/c/airsplice-lighting/fixtures")));
    }
}
