//! The status bar: where the output goes, and the last notice.

use super::*;

impl Console {
    pub(super) fn render_status_bar(&self, cx: &gpui::App) -> AnyElement {
        let desk = self.desk.read(cx);
        let out = &desk.show.output;
        let universes: Vec<u16> = desk.output.frame().universes.keys().copied().collect();
        let dmx = match desk.output.dmx_error() {
            Some(e) => (e, true),
            None if universes.is_empty() => (format!("{}: nothing patched", out.protocol.label()), false),
            None if out.protocol.is_usb() => (format!("{}, universe {}", out.protocol.label(), out.usb_universe), false),
            None => {
                let to = if out.dmx_host.trim().is_empty() {
                    let how = if out.protocol == Protocol::ArtNet { "broadcast" } else { "multicast" };
                    match out.dmx_interface.trim() {
                        "" => how.to_string(),
                        from => format!("{how} from {from}"),
                    }
                } else {
                    out.dmx_host.trim().to_string()
                };
                let list = universes.iter().map(u16::to_string).collect::<Vec<_>>().join(", ");
                (format!("{} {to}, universe {list}", out.protocol.label()), false)
            }
        };
        let item = |text: String, error: bool| div().flex_none().text_color(if error { Theme::error() } else { Theme::text_muted() }).child(text);
        div()
            .h(px(24.))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(10.))
            .bg(Theme::status_bar_bg())
            .border_t_1()
            .border_color(Theme::border_variant())
            .text_xs()
            .child(div().flex().items_center().gap(px(6.)).child(icon(Icon::Remote, px(12.), if dmx.1 { Theme::error() } else { Theme::text_muted() })).child(item(dmx.0, dmx.1)))
            .child(item(format!("OSC {}:{}", out.osc_host, out.osc_port), false))
            .children(match (&self.remote.problem, self.remote.port()) {
                (Some(e), _) => Some(item(format!("OSC in: {e}"), true)),
                (None, Some(port)) => Some(item(format!("OSC in {port}"), false)),
                (None, None) => None,
            })
            // An OSC or MIDI fixture not reached.
            .children(desk.output.fixture_problems().into_iter().next().map(|(to, e)| item(format!("{to}: {e}"), true)))
            .child(match desk.output.midi_status() {
                Ok(_) => item(format!("MSC device {}", if out.msc_device == 127 { "all".to_string() } else { out.msc_device.to_string() }), false),
                Err(e) => item(e, false),
            })
            .child(div().flex_1())
            .children(desk.notice.as_ref().map(|(text, error)| one_line(div().text_color(if *error { Theme::error() } else { Theme::text_muted() })).flex_initial().child(text.clone())))
            .into_any_element()
    }
}
