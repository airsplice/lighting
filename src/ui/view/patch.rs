//! Patch: the library and the Add fixtures form, the patch table, and the
//! fixture editor in their place while a type is being made or changed.

use airsplice_fixture::{Address, Attribute, Destination, Midi, Protocol as Speaks};
use gpui::{ElementId, anchored, deferred};

use super::*;
use crate::show::library;

impl Console {
    /// A field with a small label over it.
    fn labeled(&self, label: &str, field: Field, width: f32, placeholder: &str, cx: &Context<Self>) -> gpui::Div {
        div().w(px(width)).flex().flex_col().gap(px(2.)).child(div().text_xs().text_color(Theme::text_muted()).child(label.to_string())).child(self.field_el(field, placeholder, cx))
    }

    pub(super) fn render_patch(&self, cx: &Context<Self>) -> AnyElement {
        let desk = self.desk.read(cx);
        // Each column's width, its heading's and its cells' alike.
        const CHANNEL: f32 = 72.;
        const TYPE: f32 = 180.;
        const PLACE: f32 = 80.;
        const STATUS: f32 = 84.;
        if self.editor.is_some() {
            return self.render_fixture_editor(cx);
        }
        let conflicts = desk.show.conflicts();
        let chosen = self.add.t.as_ref().map(|t| t.key.clone());
        // The whole library is hundreds of types: only the rows in sight
        // are made.
        let results = gpui::uniform_list("library-results", self.add.found.len(), cx.processor(move |this, rows: std::ops::Range<usize>, _, cx| {
            this.add.found[rows.start.min(this.add.found.len())..rows.end.min(this.add.found.len())]
            .iter()
            .map(|f| {
                let key = f.key.clone();
                let on = chosen.as_deref() == Some(f.key.as_str());
                let selector = format!("library {}", f.key);
                div()
                    .id(ElementId::Name(format!("library-{}", f.key).into()))
                    .debug_selector(move || selector.clone())
                    .h(px(26.))
                    .px(px(8.))
                    .flex()
                    .flex_none()
                    .items_center()
                    .gap(px(8.))
                    .rounded(px(4.))
                    .when(on, |el| el.bg(Theme::selected()))
                    .hover(|s| s.bg(Theme::hover()))
                    .cursor_pointer()
                    .on_mouse_down(MouseButton::Left, cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.choose_type(&key, cx);
                    }))
                    .child(one_line(div().text_sm().text_color(Theme::text())).child(f.title.clone()))
                    .child(div().flex_none().text_xs().text_color(Theme::text_placeholder()).child(library::source_label(&f.key)))
            })
            .collect::<Vec<_>>()
        }))
        .track_scroll(self.add.scroll.clone());
        let detail = self.add.t.as_ref().map(|t| {
            let key = t.key.clone();
            let own = self.library.is_own(&key);
            let mode = self.add.mode();
            let modes = t
                .modes
                .iter()
                .enumerate()
                .map(|(i, m)| {
                    pill(ElementId::Name(format!("add-mode-{i}").into()), mode_label(m), i == self.add.mode)
                        .debug_selector(move || format!("add-mode-{i}"))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_add_mode(i, cx)))
                })
                .collect::<Vec<_>>();
            let place: Vec<AnyElement> = match mode.map_or(Speaks::Dmx, |m| m.protocol) {
                Speaks::Dmx => vec![
                    self.labeled("Universe", Field::AddUniverse, 72., "", cx).into_any_element(),
                    self.labeled("Address", Field::AddAddress, 72., "", cx).into_any_element(),
                ],
                Speaks::Osc => vec![self.labeled("Host", Field::AddHost, 140., "127.0.0.1", cx).into_any_element(), self.labeled("Port", Field::AddPort, 72., "", cx).into_any_element()],
                Speaks::Midi => vec![
                    div()
                        .flex()
                        .flex_col()
                        .gap(px(2.))
                        .child(div().text_xs().text_color(Theme::text_muted()).child("MIDI output"))
                        .child(div().flex().flex_wrap().gap(px(4.)).children(self.midi_ports.iter().enumerate().map(|(i, p)| {
                            let name = p.clone();
                            pill(ElementId::Name(format!("add-midi-{i}").into()), p.clone(), *p == self.add.midi_port).on_click(cx.listener(move |this, _, _, cx| this.set_add_midi_port(name.clone(), cx)))
                        })).when(self.midi_ports.is_empty(), |el| el.child(div().text_xs().text_color(Theme::text_placeholder()).child("None found"))))
                        .into_any_element(),
                    self.labeled("Channel", Field::AddMidiChannel, 64., "", cx).into_any_element(),
                ],
                Speaks::Hue => Vec::new(),
            };
            let hue = self.add.is_hue();
            let footprint = self.add.footprint();
            let (edit_key, delete_key) = (key.clone(), key.clone());
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap(px(10.))
                .child(div().flex().items_center().gap(px(8.)).child(one_line(div().text_sm().font_weight(FontWeight::SEMIBOLD)).child(t.title())).children((!hue).then(||
                    button("library-edit", if own { "Edit" } else { "Edit a copy" }, None, Tone::Plain, true).debug_selector(|| "library-edit".into()).on_click(cx.listener(move |this, _, _, cx| this.edit_fixture_type(&edit_key, false, cx)))
                )).when(own, |el| el.child(icon_button("library-delete", Icon::Trash, false, cx.listener(move |this, _, _, cx| this.delete_fixture_type(&delete_key, cx))).debug_selector(|| "library-delete".into()))))
                .map(|el| if hue { el.child(self.render_hue_lights(cx)) } else { el.child(div().flex().flex_wrap().gap(px(6.)).children(modes)) })
                .child(
                    div()
                        .flex()
                        .items_end()
                        .gap(px(10.))
                        .when(!hue, |el| el.child(self.labeled("How many", Field::AddCount, 72., "", cx)))
                        .child(self.labeled("From channel", Field::AddChannel, 96., "", cx))
                        .children(place)
                        .child(button("patch-add", "Add", Some(Icon::Plus), Tone::Primary, true).on_click(cx.listener(|this, _, _, cx| this.add_fixtures(cx)))),
                )
                .when(mode.is_some_and(|m| m.protocol == Speaks::Dmx), |el| {
                    el.child(div().text_xs().text_color(Theme::text_placeholder()).child(format!("{footprint} DMX channel{} each", if footprint == 1 { "" } else { "s" })))
                })
                .children(library::note(t).map(|n| div().text_xs().text_color(Theme::warning()).child(n)))
                .when(key.starts_with("ofl/"), |el| el.child(div().text_xs().text_color(Theme::text_placeholder()).child("From the Open Fixture Library (MIT licence)")))
        });
        // A column's heading, on one line: its text measured on its own, so
        // a test can tell it fits.
        let header = |text: &str, width: Option<f32>| {
            let (selector, column) = (format!("patch-heading {text}"), format!("patch-column {text}"));
            let el = div().debug_selector(move || column.clone()).flex().text_xs().text_color(Theme::text_placeholder()).whitespace_nowrap().overflow_hidden().child(div().debug_selector(move || selector.clone()).flex_none().w_auto().child(text.to_string()));
            match width {
                Some(w) => el.w(px(w)).flex_none(),
                None => el.flex_1().min_w_0(),
            }
        };
        let rows = self
            .desk
            .read(cx)
            .show
            .patch
            .iter()
            .map(|f| {
                let channel = f.channel;
                let conflict = conflicts.contains(&channel);
                let t = desk.show.type_of(f);
                let type_text = match (t, desk.show.mode_of(f)) {
                    (Some(t), Some(m)) if t.modes.len() > 1 => format!("{}, {}", t.title(), m.name),
                    (Some(t), Some(_)) => t.title(),
                    (Some(t), None) => format!("{}, no mode {}", t.title(), f.mode),
                    (None, _) => "Type missing".into(),
                };
                let key = f.type_key.clone();
                let place: Vec<AnyElement> = match &f.at {
                    Destination::Dmx { .. } => vec![
                        div().w(px(PLACE)).flex_none().child(self.field_el(Field::FixtureUniverse(channel), "", cx)).into_any_element(),
                        div().w(px(PLACE)).flex_none().child(self.field_el(Field::FixtureAddress(channel), "", cx)).into_any_element(),
                    ],
                    Destination::Osc { .. } => vec![
                        div().w(px(PLACE)).flex_none().child(self.field_el(Field::FixtureHost(channel), "Host", cx)).into_any_element(),
                        div().w(px(PLACE)).flex_none().child(self.field_el(Field::FixturePort(channel), "Port", cx)).into_any_element(),
                    ],
                    Destination::Midi { port, .. } => {
                        // A click moves it to the next MIDI output.
                        let next = self.midi_ports.iter().position(|p| p == port).map_or(0, |i| i + 1) % self.midi_ports.len().max(1);
                        let next = self.midi_ports.get(next).cloned();
                        vec![
                            pill(("midi-port", channel as usize), if port.is_empty() { "No output".to_string() } else { port.clone() }, false)
                                .w(px(PLACE))
                                .overflow_hidden()
                                .on_click(cx.listener(move |this, _, _, cx| {
                                    if let Some(p) = next.clone() {
                                        this.set_fixture_midi_port(channel, p, cx);
                                    }
                                }))
                                .into_any_element(),
                            div().w(px(PLACE)).flex_none().child(self.field_el(Field::FixtureMidiChannel(channel), "", cx)).into_any_element(),
                        ]
                    }
                    // A click moves it to the next light not patched.
                    Destination::Hue { bridge, light } => vec![
                        pill(("hue-light", channel as usize), self.bridges.light_name(bridge, light), false)
                            .debug_selector(move || format!("hue-light {channel}"))
                            .w(px(PLACE * 2. + 10.))
                            .overflow_hidden()
                            .on_click(cx.listener(move |this, _, _, cx| this.next_hue_light(channel, cx)))
                            .into_any_element(),
                    ],
                };
                let status = match desk.show.last_address(f) {
                    _ if conflict => "Overlaps".to_string(),
                    Some(last) => format!("to {last}"),
                    None => String::new(),
                };
                div()
                    .id(("patch-row", channel as usize))
                    .h(px(32.))
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .px(px(8.))
                    .border_b_1()
                    .border_color(Theme::border_variant())
                    .text_sm()
                    .child(mono(channel.to_string()).w(px(CHANNEL)).flex_none())
                    .child(div().flex_1().min_w_0().child(self.field_el(Field::FixtureName(channel), "No name", cx)))
                    .child(
                        div()
                            .id(("patch-type", channel as usize))
                            .debug_selector(move || format!("patch-type {channel}"))
                            .w(px(TYPE))
                            .flex_none()
                            .cursor_pointer()
                            .hover(|s| s.text_color(Theme::text()))
                            .text_color(Theme::text_muted())
                            .on_click(cx.listener(move |this, _, _, cx| this.edit_fixture_type(&key, true, cx)))
                            .child(one_line(div()).child(type_text)),
                    )
                    .children(place)
                    .child(
                        div()
                            .w(px(STATUS))
                            .flex_none()
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .text_xs()
                            .text_color(if conflict { Theme::error() } else { Theme::text_placeholder() })
                            .when(conflict, |el| el.child(icon(Icon::Warning, px(12.), Theme::error())))
                            .child(status),
                    )
                    .child(icon_button(("unpatch", channel as usize), Icon::Close, false, cx.listener(move |this, _, _, cx| this.remove_fixture(channel, cx))))
            })
            .collect::<Vec<_>>();
        div()
            .id("patch")
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .bg(Theme::editor_bg())
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(16.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .p(px(12.))
                    .rounded(px(6.))
                    .border_1()
                    .border_color(Theme::border_variant())
                    .bg(Theme::panel_bg())
                    .child(heading("ADD FIXTURES"))
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(8.))
                            .child(div().w(px(320.)).flex_none().child(self.field_el(Field::AddSearch, "Search fixtures", cx)))
                            .child(div().flex_1())
                            .child(button("library-new", "New type", Some(Icon::Plus), Tone::Plain, true).debug_selector(|| "library-new".into()).on_click(cx.listener(|this, _, _, cx| this.new_fixture_type(None, false, cx))))
                            .child(button("library-import", "Import GDTF", None, Tone::Plain, true).debug_selector(|| "library-import".into()).on_click(cx.listener(|this, _, window, cx| this.import_gdtf(window, cx)))),
                    )
                    .child(
                        div()
                            .flex()
                            .gap(px(16.))
                            .child(
                                div()
                                    .w(px(320.))
                                    .h(px(200.))
                                    .flex_none()
                                    .flex()
                                    .flex_col()
                                    .rounded(px(4.))
                                    .border_1()
                                    .border_color(Theme::border_variant())
                                    .p(px(4.))
                                    .when(self.add.found.is_empty(), |el| el.child(div().p(px(6.)).text_sm().text_color(Theme::text_placeholder()).child("No fixtures found")))
                                    .child(results.flex_1().min_h_0()),
                            )
                            .children(detail),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(24.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .px(px(8.))
                            .child(header("CHANNEL", Some(CHANNEL)))
                            .child(header("NAME", None))
                            .child(header("TYPE", Some(TYPE)))
                            .map(|el| {
                                // DMX fixtures' universe and address; others' host and port, or output and channel.
                                if desk.show.patch.iter().all(|f| f.dmx().is_some()) {
                                    el.child(header("UNIVERSE", Some(PLACE))).child(header("ADDRESS", Some(PLACE)))
                                } else {
                                    el.child(header("WHERE", Some(PLACE * 2. + 10.)))
                                }
                            })
                            .child(header("", Some(STATUS)))
                            .child(div().w(px(24.)).flex_none()),
                    )
                    .when(desk.show.patch.is_empty(), |el| el.child(div().px(px(8.)).py(px(8.)).text_sm().text_color(Theme::text_placeholder()).child("Nothing patched yet.")))
                    .children(rows),
            )
            .into_any_element()
    }

    /// The lights on the paired Philips Hue bridges, to choose from; those
    /// patched already show their channel.
    fn render_hue_lights(&self, cx: &Context<Self>) -> gpui::Div {
        let note = |text: String| div().text_xs().text_color(Theme::text_placeholder()).child(text);
        if self.bridges.paired.is_empty() {
            return div().flex().items_center().gap(px(10.)).child(note("No Hue bridge is paired.".into())).child(
                button("hue-settings", "Pair a bridge", None, Tone::Plain, true).debug_selector(|| "hue-settings".into()).on_click(cx.listener(|this, _, _, cx| this.show_settings_tab(SettingsTab::Hue, cx))),
            );
        }
        let bridges = self.bridges.paired.iter().map(|b| {
            let lights = self.bridges.lights.iter().filter(|(id, _)| *id == b.id).map(|(_, l)| {
                let (bridge, light) = (b.id.clone(), l.id.clone());
                let id = format!("hue {bridge} {light}");
                let patched = self.hue_channel(&bridge, &light, cx);
                let label = match patched {
                    Some(channel) => format!("{} (channel {channel})", l.name),
                    None => l.name.clone(),
                };
                let chosen = self.add.lights.contains(&(bridge.clone(), light.clone()));
                let el = pill(ElementId::Name(id.clone().into()), label, chosen).debug_selector(move || id.clone());
                if patched.is_some() { el.opacity(0.5) } else { el.on_click(cx.listener(move |this, _, _, cx| this.toggle_hue_light(&bridge, &light, cx))) }
            });
            let lights: Vec<_> = lights.collect();
            let none = lights.is_empty().then(|| note(self.desk.read(cx).output.hue_problem(&b.id).unwrap_or_else(|| "No lights found".into())));
            div().flex().flex_col().gap(px(4.)).child(div().text_xs().text_color(Theme::text_muted()).child(b.name.clone())).child(div().flex().flex_wrap().gap(px(4.)).children(lights).children(none))
        });
        div().flex().flex_col().gap(px(8.)).child(div().id("hue-lights").max_h(px(120.)).overflow_y_scroll().flex().flex_col().gap(px(8.)).children(bridges))
    }

    fn render_fixture_editor(&self, cx: &Context<Self>) -> AnyElement {
        let Some(e) = &self.editor else { return div().into_any_element() };
        let t = &e.t;
        let mode = &t.modes[e.mode.min(t.modes.len() - 1)];
        let ed = |f: EditorField| Field::Editor(f);
        let modes = t
            .modes
            .iter()
            .enumerate()
            .map(|(i, m)| {
                pill(ElementId::Name(format!("editor-mode-{i}").into()), m.name.clone(), i == e.mode).debug_selector(move || format!("editor-mode-{i}")).on_click(cx.listener(move |this, _, _, cx| {
                    this.edit(cx, |e| {
                        e.mode = i;
                        e.open = None;
                    })
                }))
            })
            .collect::<Vec<_>>();
        let protocols = Speaks::EDITABLE
            .iter()
            .map(|&p| {
                let id = format!("editor-protocol-{}", p.label());
                pill(ElementId::Name(id.clone().into()), p.label(), mode.protocol == p).debug_selector(move || id.clone()).on_click(cx.listener(move |this, _, _, cx| this.editor_protocol(p, cx)))
            })
            .collect::<Vec<_>>();
        let rows = mode
            .controls
            .iter()
            .enumerate()
            .map(|(c, control)| {
                let address: Vec<AnyElement> = match &control.address {
                    Address::Dmx(ch) => {
                        let bits = ch.len().clamp(1, 3);
                        let mut v = vec![div().w(px(48.)).flex_none().child(self.field_el(ed(EditorField::ControlChannel(c)), "", cx)).into_any_element()];
                        v.extend([(1, "8 bit"), (2, "16"), (3, "24")].map(|(n, label)| {
                            pill(ElementId::Name(format!("control-{c}-bits-{n}").into()), label, bits == n).on_click(cx.listener(move |this, _, _, cx| this.editor_bits(c, n, cx))).into_any_element()
                        }));
                        v
                    }
                    Address::Osc { .. } => vec![
                        div().w(px(140.)).flex_none().child(self.field_el(ed(EditorField::OscPath(c)), "/address", cx)).into_any_element(),
                        div().w(px(48.)).flex_none().child(self.field_el(ed(EditorField::OscMin(c)), "", cx)).into_any_element(),
                        div().w(px(48.)).flex_none().child(self.field_el(ed(EditorField::OscMax(c)), "", cx)).into_any_element(),
                    ],
                    Address::Midi(m) => {
                        let kind = match m {
                            Midi::Cc(_) => 0,
                            Midi::Note(_) => 1,
                            Midi::Program => 2,
                            Midi::Pitch => 3,
                        };
                        let mut v: Vec<AnyElement> = ["CC", "Note", "Program", "Pitch"]
                            .iter()
                            .enumerate()
                            .map(|(k, label)| pill(ElementId::Name(format!("control-{c}-midi-{k}").into()), *label, kind == k).on_click(cx.listener(move |this, _, _, cx| this.editor_midi_kind(c, k, cx))).into_any_element())
                            .collect();
                        if matches!(m, Midi::Cc(_) | Midi::Note(_)) {
                            v.push(div().w(px(44.)).flex_none().child(self.field_el(ed(EditorField::MidiNumber(c)), "", cx)).into_any_element());
                        }
                        v
                    }
                    Address::Hue(_) => Vec::new(),
                };
                let osc = matches!(control.address, Address::Osc { .. });
                let open = e.open == Some(c) && !osc;
                let ranges = control.ranges.len();
                let menu_open = self.menu == Some(Menu::Attribute(c));
                let attribute = div()
                    .relative()
                    .flex_none()
                    .child(
                        pill(ElementId::Name(format!("control-{c}-attribute").into()), control.attribute.label(), menu_open)
                            .w(px(124.))
                            .debug_selector(move || format!("control-{c}-attribute"))
                            .on_click(cx.listener(move |this, _, _, cx| this.toggle_menu(Menu::Attribute(c), cx))),
                    )
                    .when(menu_open, |el| {
                        let items = Attribute::ALL.iter().map(|&a| {
                            let id = format!("attribute-{}", a.label());
                            div()
                                .id(ElementId::Name(id.clone().into()))
                                .debug_selector(move || id.clone())
                                .h(px(24.))
                                .px(px(8.))
                                .flex()
                                .flex_none()
                                .items_center()
                                .rounded(px(4.))
                                .text_sm()
                                .text_color(if a == control.attribute { Theme::accent() } else { Theme::text() })
                                .hover(|s| s.bg(Theme::hover()))
                                .cursor_pointer()
                                .on_click(cx.listener(move |this, _, _, cx| this.pick_attribute(c, a, cx)))
                                .child(a.label())
                        });
                        el.child(div().absolute().top(relative(1.)).left_0().child(deferred(
                            anchored().snap_to_window_with_margin(px(8.)).child(
                                div()
                                    .id("attribute-menu")
                                    .occlude()
                                    .mt(px(4.))
                                    .w(px(200.))
                                    .max_h(px(280.))
                                    .overflow_y_scroll()
                                    .p(px(4.))
                                    .flex()
                                    .flex_col()
                                    .bg(Theme::elevated_bg())
                                    .border_1()
                                    .border_color(Theme::border())
                                    .rounded(px(6.))
                                    .shadow_lg()
                                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                        this.menu = None;
                                        cx.notify();
                                    }))
                                    .children(items),
                            ),
                        )))
                    });
                div()
                    .flex_none()
                    .flex()
                    .flex_col()
                    .gap(px(4.))
                    .py(px(4.))
                    .border_b_1()
                    .border_color(Theme::border_variant())
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(6.))
                            .child(div().w(px(150.)).flex_none().child(self.field_el(ed(EditorField::ControlName(c)), "Name", cx)))
                            .child(attribute)
                            .children(address)
                            .child(div().text_xs().text_color(Theme::text_muted()).child("Default"))
                            .child(div().w(px(64.)).flex_none().child(self.field_el(ed(EditorField::ControlDefault(c)), "", cx)))
                            .child(div().flex_1())
                            .when(!osc, |el| {
                                el.child(button(ElementId::Name(format!("control-{c}-ranges").into()), if ranges > 0 { format!("Ranges ({ranges})") } else { "Ranges".into() }, None, Tone::Plain, true).on_click(cx.listener(move |this, _, _, cx| {
                                    this.edit(cx, |e| e.open = if e.open == Some(c) { None } else { Some(c) })
                                })))
                            })
                            .child(icon_button(ElementId::Name(format!("control-{c}-remove").into()), Icon::Close, false, cx.listener(move |this, _, _, cx| this.editor_remove_control(c, cx)))),
                    )
                    .when(open, |el| {
                        el.child(
                            div()
                                .pl(px(24.))
                                .flex()
                                .flex_col()
                                .gap(px(4.))
                                .children(control.ranges.iter().enumerate().map(|(r, _)| {
                                    div()
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(div().w(px(64.)).flex_none().child(self.field_el(ed(EditorField::RangeFrom(c, r)), "", cx)))
                                        .child(div().text_xs().text_color(Theme::text_muted()).child("to"))
                                        .child(div().w(px(64.)).flex_none().child(self.field_el(ed(EditorField::RangeTo(c, r)), "", cx)))
                                        .child(div().w(px(240.)).flex_none().child(self.field_el(ed(EditorField::RangeLabel(c, r)), "What it does", cx)))
                                        .child(icon_button(ElementId::Name(format!("range-{c}-{r}-remove").into()), Icon::Close, false, cx.listener(move |this, _, _, cx| this.editor_remove_range(c, r, cx))))
                                }))
                                .child(div().flex().child(button(ElementId::Name(format!("control-{c}-add-range").into()), "Add range", Some(Icon::Plus), Tone::Plain, true).on_click(cx.listener(move |this, _, _, cx| this.editor_add_range(c, cx))))),
                        )
                    })
            })
            .collect::<Vec<_>>();
        let problem = t.problem();
        div()
            .id("fixture-editor")
            .debug_selector(|| "fixture-editor".into())
            .flex_1()
            .min_w_0()
            .overflow_y_scroll()
            .bg(Theme::editor_bg())
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(12.))
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .child(self.labeled("Manufacturer", ed(EditorField::Manufacturer), 180., "", cx))
                    .child(self.labeled("Model", ed(EditorField::Model), 220., "", cx))
                    .child(div().flex_1())
                    .child(button("editor-cancel", "Cancel", None, Tone::Plain, true).debug_selector(|| "editor-cancel".into()).on_click(cx.listener(|this, _, _, cx| this.close_editor(cx))))
                    .child(button("editor-save", "Save", None, Tone::Primary, true).debug_selector(|| "editor-save".into()).on_click(cx.listener(|this, _, _, cx| this.save_fixture_type(cx)))),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .children(modes)
                    .child(icon_button("editor-add-mode", Icon::Plus, false, cx.listener(|this, _, _, cx| this.editor_add_mode(cx)))),
            )
            .child(
                div()
                    .flex()
                    .items_end()
                    .gap(px(10.))
                    .child(self.labeled("Mode", ed(EditorField::ModeName), 180., "", cx))
                    .child(div().flex().gap(px(4.)).children(protocols))
                    .child(div().flex_1())
                    .when(t.modes.len() > 1, |el| el.child(button("editor-remove-mode", "Remove mode", None, Tone::Plain, true).on_click(cx.listener(|this, _, _, cx| this.editor_remove_mode(cx))))),
            )
            .child(div().flex().flex_col().children(rows))
            .child(div().flex().child(button("editor-add-control", "Add control", Some(Icon::Plus), Tone::Plain, true).debug_selector(|| "editor-add-control".into()).on_click(cx.listener(|this, _, _, cx| this.editor_add_control(cx)))))
            .when_some(problem, |el, p| el.child(div().text_xs().text_color(Theme::warning()).child(p)))
            .into_any_element()
    }
}
