//! The output settings: DMX, OSC and MIDI Show Control.

use super::*;

impl Console {
    pub(super) fn render_settings(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        if !self.settings_open {
            return None;
        }
        let out = &self.show.output;
        let row = |label: &str, content: AnyElement| {
            div().flex().items_center().gap(px(12.)).child(div().w(px(96.)).flex_none().text_sm().text_color(Theme::text_muted()).child(label.to_string())).child(div().flex_1().min_w_0().child(content))
        };
        let note = |text: String| div().pl(px(108.)).text_xs().text_color(Theme::text_placeholder()).child(text);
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
        let midi = match self.output.midi_status() {
            Ok(name) => format!("Other apps on this computer see the MIDI input \"{name}\"."),
            Err(e) => e,
        };
        let section = |title: &str| div().pt(px(6.)).child(heading(title.to_string()));
        Some(
            div()
                .id("settings-backdrop")
                .absolute()
                .inset_0()
                .flex()
                .items_start()
                .justify_center()
                .pt(px(72.))
                .bg(gpui::rgba(0x00000066))
                .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                    this.commit_editing(cx);
                    this.settings_open = false;
                    cx.notify();
                }))
                .child(
                    div()
                        .id("settings")
                        .debug_selector(|| "settings".into())
                        .w(px(540.))
                        .flex()
                        .flex_col()
                        .gap(px(10.))
                        .p(px(16.))
                        .rounded(px(8.))
                        .border_1()
                        .border_color(Theme::border())
                        .bg(Theme::elevated_bg())
                        .shadow_lg()
                        .on_mouse_down(MouseButton::Left, cx.listener(|this, _, _, cx| {
                            cx.stop_propagation();
                            this.commit_editing(cx);
                        }))
                        .child(
                            div()
                                .flex()
                                .items_center()
                                .justify_between()
                                .child(div().font_weight(FontWeight::SEMIBOLD).child("Output"))
                                .child(icon_button("settings-close", Icon::Close, false, cx.listener(|this, _, _, cx| {
                                    this.commit_editing(cx);
                                    this.settings_open = false;
                                    cx.notify();
                                }))),
                        )
                        .child(section("DMX"))
                        .child(row("Protocol", protocols.into_any_element()))
                        .map(|el| {
                            if out.protocol.is_usb() {
                                el.child(row("Interface", usb_ports.into_any_element()))
                                    .child(row("Universe", self.field_el(Field::UsbUniverse, "1", cx).into_any_element()))
                            } else {
                                el.child(row("Send to", self.field_el(Field::DmxHost, empty_host, cx).into_any_element())).child(note(match out.protocol {
                                    Protocol::Sacn => "Empty sends each universe to its multicast group, which sACN devices listen to. An IP address sends to one node only.".into(),
                                    _ => "Empty reaches every Art-Net device on the network. An IP address sends to one node only.".into(),
                                }))
                            }
                        })
                        .when_some(self.output.dmx_error(), |el, e| el.child(note(e).text_color(Theme::warning())))
                        .child(section("OSC"))
                        .child(row("Host", self.field_el(Field::OscHost, "127.0.0.1", cx).into_any_element()))
                        .child(row("Port", self.field_el(Field::OscPort, "8000", cx).into_any_element()))
                        .child(note("Where each cue's OSC messages go. airsplice-player listens on port 8000.".into()))
                        .child(section("MIDI SHOW CONTROL"))
                        .child(row("Device ID", self.field_el(Field::MscDevice, "127", cx).into_any_element()))
                        .child(note("0 to 111 for one device; 127 reaches every device.".into()))
                        .child(row("Format", formats.into_any_element()))
                        .child(note(midi))
                        .into_any_element(),
                )
                .into_any_element(),
        )
    }
}
