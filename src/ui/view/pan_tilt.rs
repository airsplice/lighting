//! The programmer's pan and tilt pad.

use super::*;

impl Console {
    pub(super) fn render_pan_tilt(&self, cx: &mut Context<Self>) -> gpui::Div {
        let pan = self.shown_value(Param::Pan).unwrap_or(0.5);
        let tilt = self.shown_value(Param::Tilt).unwrap_or(0.5);
        let manual = self.param_color(Param::Pan) == Theme::error() || self.param_color(Param::Tilt) == Theme::error();
        let ring = if manual { Theme::error() } else { Theme::accent() };
        let dragging = self.pointer.drag == Some(Drag::PanTilt);
        let line = || div().absolute().bg(Theme::border_variant());
        let pad = div()
            .id("pan-tilt")
            .debug_selector(|| "pan tilt pad".into())
            .relative()
            .w_full()
            .h(px(150.))
            .rounded(px(6.))
            .border_1()
            .border_color(if dragging { Theme::accent() } else { Theme::border_variant() })
            .bg(Theme::editor_bg())
            .cursor_crosshair()
            // Center lines: where the head points straight.
            .child(line().left(relative(0.5)).top_0().bottom_0().w(px(1.)))
            .child(line().top(relative(0.5)).left_0().right_0().h(px(1.)))
            // Guides through the handle.
            .child(div().absolute().left(relative(pan)).top_0().bottom_0().w(px(1.)).bg(ring.opacity(0.35)))
            .child(div().absolute().top(relative(1.0 - tilt)).left_0().right_0().h(px(1.)).bg(ring.opacity(0.35)))
            .child(bounds_probe(self.slider_bounds(Drag::PanTilt)))
            .child(
                div()
                    .absolute()
                    .left(relative(pan))
                    .top(relative(1.0 - tilt))
                    .ml(px(-12.))
                    .mt(px(-12.))
                    .size(px(24.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded_full()
                    .border_2()
                    .border_color(ring)
                    .bg(Theme::panel_bg())
                    .shadow_sm()
                    .cursor_grab()
                    .child(icon(Icon::Move, px(12.), ring)),
            )
            .on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                this.start_drag(Drag::PanTilt, e.position, e.modifiers.shift, cx);
            }));
        let labeled = |p: Param, cx: &mut Context<Self>| {
            let v = self.shown_value(p).unwrap_or(0.5);
            div().flex().items_center().gap(px(2.)).text_xs().child(div().text_color(Theme::text_muted()).child(p.label())).child(self.value_el(Field::Param(p), format!("{}%", p.typed(v)), self.param_color(p), 52., cx))
        };
        div()
            .flex()
            .flex_col()
            .gap(px(6.))
            .child(div().flex().items_center().justify_between().child(div().text_xs().text_color(Theme::text_muted()).child("Position")).child(
                button("pt-center", "Center", None, Tone::Plain, true).h(px(20.)).text_xs().on_click(cx.listener(|this, _, _, cx| {
                    this.set_param(Param::Pan, 0.5, cx);
                    this.set_param(Param::Tilt, 0.5, cx);
                })),
            ))
            .child(pad)
            .child(div().flex().items_center().justify_between().child(labeled(Param::Pan, cx)).child(labeled(Param::Tilt, cx)))
            .child(div().text_xs().text_color(Theme::text_placeholder()).child("Drag the handle. Hold Shift for fine moves."))
    }
}
