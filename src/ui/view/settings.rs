//! The settings screen, over the window: tabs on the left, the chosen
//! tab's sections beside them. Laid out as airsplice-player's is.

use super::*;

impl Console {
    pub(super) fn render_settings(&self, window: &Window, cx: &Context<Self>) -> Option<AnyElement> {
        let desk = self.desk.read(cx);
        if !self.settings_open {
            return None;
        }
        let out = &desk.show.output;
        let row = |label: &str, content: AnyElement| {
            div().min_h(px(32.)).px(px(8.)).flex().items_center().gap(px(10.)).text_sm().child(div().w(px(120.)).flex_none().text_color(Theme::text()).child(label.to_string())).child(div().flex_1().min_w_0().child(content))
        };
        let note = |text: String| div().px(px(8.)).pb(px(4.)).text_xs().text_color(Theme::text_muted()).child(text);
        let protocols = div().flex().gap(px(6.)).children(Protocol::ALL.map(|p| {
            pill(gpui::SharedString::from(format!("protocol-{p:?}")), p.label(), out.protocol == p).on_click(cx.listener(move |this, _, _, cx| this.set_protocol(p, cx)))
        }));
        let formats = div().flex().gap(px(6.)).children(MscFormat::ALL.map(|f| {
            pill(gpui::SharedString::from(format!("msc-format-{f:?}")), f.label(), out.msc_format == f).on_click(cx.listener(move |this, _, _, cx| this.set_msc_format(f, cx)))
        }));
        let empty_host = if out.protocol == Protocol::ArtNet { "Broadcast" } else { "Multicast" };
        let usb_ports = div()
            .flex()
            .flex_wrap()
            .gap(px(6.))
            .children(self.serial_ports.iter().enumerate().map(|(i, p)| {
                let path = p.path.clone();
                pill(gpui::SharedString::from(format!("usb-port-{i}")), p.label.clone(), out.usb_port == p.path).on_click(cx.listener(move |this, _, _, cx| this.set_usb_port(path.clone(), cx)))
            }))
            .when(self.serial_ports.is_empty(), |el| el.child(div().text_sm().text_color(Theme::text_placeholder()).child("None found")))
            .child(icon_button("usb-refresh", Icon::Refresh, false, cx.listener(|this, _, _, cx| this.refresh_ports(cx))));
        let midi = match desk.output.midi_status() {
            Ok(name) => format!("Other apps on this computer see the MIDI input \"{name}\"."),
            Err(e) => e,
        };
        let bridges = self
            .bridges
            .paired
            .iter()
            .enumerate()
            .map(|(i, b)| {
                let id = b.id.clone();
                let problem = desk.output.hue_problem(&b.id);
                let lights = self.bridges.lights.iter().filter(|(bridge, _)| *bridge == b.id).count();
                let streaming = if desk.output.hue_streaming(&b.id) { ", streaming" } else { "" };
                let state = problem.clone().unwrap_or_else(|| format!("{}, {lights} {}{streaming}", b.host, if lights == 1 { "light" } else { "lights" }));
                // How its lights are sent: one at a time, or those of an
                // entertainment area all at once.
                let way = |n: usize, label: String, area: Option<String>| {
                    let (bridge, name) = (b.id.clone(), format!("hue-way {} {n}", b.id));
                    pill(gpui::ElementId::Name(name.clone().into()), label, b.area == area).debug_selector(move || name.clone()).on_click(cx.listener(move |this, _, _, cx| this.set_hue_area(&bridge, area.clone(), cx)))
                };
                let areas = self.bridges.areas.iter().filter(|(bridge, _)| *bridge == b.id).enumerate().map(|(n, (_, a))| way(n + 1, format!("Entertainment: {}", a.name), Some(a.id.clone())));
                let ways = div()
                    .flex()
                    .flex_wrap()
                    .gap(px(6.))
                    .child(way(0, "Standard".into(), None))
                    .children(areas.collect::<Vec<_>>())
                    .child(icon_button(("hue-look", i), Icon::Refresh, false, cx.listener(|this, _, _, cx| this.desk.read(cx).output.look_for_hue_lights())));
                div()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .h(px(32.))
                            .px(px(8.))
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(div().w(px(120.)).flex_none().overflow_hidden().whitespace_nowrap().text_sm().text_color(Theme::text()).child(b.name.clone()))
                            .child(one_line(div().text_sm().text_color(if problem.is_some() { Theme::warning() } else { Theme::text_muted() })).child(state))
                            .child(icon_button(("hue-forget", i), Icon::Trash, false, cx.listener(move |this, _, _, cx| this.forget_hue(&id, cx)))),
                    )
                    .child(row("Connection", ways.into_any_element()))
            })
            .collect::<Vec<_>>();
        let remember = self.remembered.on;
        let launch = div()
            .id("launch-choice")
            .debug_selector(|| "launch-choice".into())
            .h(px(32.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(4.))
            .text_sm()
            .hover(|s| s.bg(Theme::hover()))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.set_remember_stage(!remember, cx)))
            .child(checkbox(remember))
            .child(one_line(div().text_color(Theme::text()).child("Bring back the stage as you left it")));
        let listen = self.remote.settings.osc;
        let remote = div()
            .id("remote-osc")
            .debug_selector(|| "remote-osc".into())
            .h(px(32.))
            .px(px(8.))
            .flex()
            .items_center()
            .gap(px(10.))
            .rounded(px(4.))
            .text_sm()
            .hover(|s| s.bg(Theme::hover()))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.set_remote_osc(!listen, cx)))
            .child(checkbox(listen))
            .child(one_line(div().text_color(Theme::text()).child("Take GO, BACK and the master over OSC")));
        let section = |title: &str, rows: Vec<AnyElement>| {
            div().px(px(12.)).pt(px(12.)).flex().flex_col().gap(px(4.)).child(div().text_sm().font_weight(FontWeight::SEMIBOLD).text_color(Theme::text()).child(title.to_string())).children(rows).into_any_element()
        };
        let tab = self.settings_tab;
        let sections: Vec<AnyElement> = match tab {
            SettingsTab::Dmx => {
                let mut rows = vec![row("Protocol", protocols.into_any_element()).into_any_element()];
                if out.protocol.is_usb() {
                    rows.push(row("Interface", usb_ports.into_any_element()).into_any_element());
                    rows.push(row("Universe", self.field_el(Field::UsbUniverse, "1", cx).into_any_element()).into_any_element());
                } else {
                    rows.push(row("Send to", self.field_el(Field::DmxHost, empty_host, cx).into_any_element()).into_any_element());
                    rows.push(
                        note(match out.protocol {
                            Protocol::Sacn => "Empty sends each universe to its multicast group, which sACN devices listen to. An IP address sends to one node only.".into(),
                            _ => "Empty reaches every Art-Net device on the network. An IP address sends to one node only.".into(),
                        })
                        .into_any_element(),
                    );
                    rows.push(row("Network", self.field_el(Field::DmxInterface, "every network", cx).into_any_element()).into_any_element());
                    rows.push(note("With Send to empty: the network interface to send from, by name (such as en0) or address. Empty sends Art-Net on every network, and sACN where the computer routes multicast.".into()).into_any_element());
                }
                rows.extend(desk.output.dmx_error().map(|e| note(e).text_color(Theme::warning()).into_any_element()));
                vec![section("Output", rows)]
            }
            SettingsTab::ShowControl => vec![
                section("OSC", vec![
                    row("Host", self.field_el(Field::OscHost, "127.0.0.1", cx).into_any_element()).into_any_element(),
                    row("Port", self.field_el(Field::OscPort, "8000", cx).into_any_element()).into_any_element(),
                    note("Where each cue's OSC messages go. airsplice-player listens on port 8000, airsplice-graphics on 8100.".into()).into_any_element(),
                ]),
                section("Remote control", {
                    let mut rows = vec![
                        remote.into_any_element(),
                        row("Port", self.field_el(Field::RemotePort, "8200", cx).into_any_element()).into_any_element(),
                        note("Under /airsplice/lighting: /go, /go/<cue>, /back, /release, /blackout with 1 or 0, /master with 0 to 1. This computer's setting, not the show's.".into()).into_any_element(),
                    ];
                    rows.extend(self.remote.problem.clone().map(|e| note(e).text_color(Theme::warning()).into_any_element()));
                    rows
                }),
                section("MIDI Show Control", vec![
                    row("Device ID", self.field_el(Field::MscDevice, "127", cx).into_any_element()).into_any_element(),
                    note("0 to 111 for one device; 127 reaches every device.".into()).into_any_element(),
                    row("Format", formats.into_any_element()).into_any_element(),
                    note(midi).into_any_element(),
                ]),
            ],
            SettingsTab::Hue => {
                let pair = row(
                    "Address",
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .child(div().flex_1().min_w_0().child(self.field_el(Field::HueHost, "IP address", cx)))
                        .child(button("hue-pair", if self.bridges.is_pairing() { "Pairing" } else { "Pair" }, None, Tone::Plain, !self.bridges.is_pairing()).debug_selector(|| "hue-pair".into()).on_click(cx.listener(|this, _, _, cx| {
                            if !this.bridges.is_pairing() {
                                this.pair_hue(cx);
                            }
                        })))
                        .into_any_element(),
                );
                let status = match &self.bridges.status {
                    Some((text, error)) => note(text.clone()).text_color(if *error { Theme::warning() } else { Theme::text() }),
                    None => note("The address is in the Hue app, in the bridge's settings. Pair, then press the button on the bridge.".into()),
                };
                let mut sections = Vec::new();
                if !bridges.is_empty() {
                    let mut rows: Vec<AnyElement> = bridges.into_iter().map(IntoElement::into_any_element).collect();
                    rows.push(note("Standard sends about ten changes a second. An entertainment area, made in the Hue app, has its lights streamed to as fast as DMX.".into()).into_any_element());
                    sections.push(section("Bridges", rows));
                }
                sections.push(section("Pair a bridge", vec![pair.into_any_element(), status.into_any_element()]));
                sections
            }
            SettingsTab::Startup => vec![section("On launch", vec![
                launch.into_any_element(),
                note("The cue you were in, levels set by hand, the grand master and Blackout come back at once. Off, the console starts dark.".into()).into_any_element(),
            ])],
        };
        let tabs = SettingsTab::ALL.map(|t| {
            let (id, on) = (t.id(), t == tab);
            div()
                .id(id)
                .debug_selector(move || id.into())
                .h(px(30.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(4.))
                .text_sm()
                .text_color(if on { Theme::text() } else { Theme::text_muted() })
                .when(on, |el| el.bg(Theme::selected()))
                .hover(|s| s.bg(Theme::hover()))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.show_settings_tab(t, cx)))
                .child(icon(t.icon(), px(14.), if on { Theme::accent() } else { Theme::text_muted() }))
                .child(t.label())
        });
        let panel = div()
            .id("settings")
            .debug_selector(|| "settings".into())
            .occlude()
            .mt(px(72.))
            .w(px(668.))
            .flex()
            .flex_col()
            .bg(Theme::elevated_bg())
            .border_1()
            .border_color(Theme::border())
            .rounded(px(8.))
            .shadow_lg()
            .overflow_hidden()
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                cx.stop_propagation();
                this.commit_editing(cx);
            }))
            .child(
                div()
                    .h(px(40.))
                    .px(px(12.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .border_b_1()
                    .border_color(Theme::border_variant())
                    .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Settings"))
                    .child(icon_button("settings-close", Icon::Close, false, cx.listener(|this, _, _, cx| this.close_settings(cx))).debug_selector(|| "settings-close".into())),
            )
            .child(
                div()
                    .flex()
                    // As tall as the player's, or as the window has room for.
                    .h(window.viewport_size().height.min(px(72. + 40. + 480. + 24.)) - px(72. + 40. + 24.))
                    .child(div().w(px(148.)).flex_none().p(px(8.)).flex().flex_col().gap(px(2.)).border_r_1().border_color(Theme::border_variant()).children(tabs))
                    .child(div().id("settings-body").debug_selector(|| "settings-body".into()).overflow_y_scroll().flex_1().min_w_0().pb(px(12.)).flex().flex_col().children(sections)),
            );
        Some(
            div()
                .id("settings-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .justify_center()
                .items_start()
                // A click outside only dismisses: it does not also reach
                // what is underneath.
                .occlude()
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| this.close_settings(cx)))
                .child(panel)
                .into_any_element(),
        )
    }
}
