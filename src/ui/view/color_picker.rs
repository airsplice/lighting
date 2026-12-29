//! The programmer's color: swatches, the HSV picker, or RGB sliders. The
//! picker's square and strip are drawn here for the timeline's too.

use super::*;

/// A picker's square: saturation across and brightness up at the hue of
/// `hsv`, with a handle where `hsv` is. Its bounds go in `bounds`, for
/// whoever handles the press on it.
pub(super) fn sat_val_square(id: &'static str, selector: &'static str, [h, s, v]: [f32; 3], bounds: BoundsCell) -> Stateful<gpui::Div> {
    let pure: Hsla = { let [r, g, b] = color::hsv_to_rgb(h, 1.0, 1.0); Rgba { r, g, b, a: 1.0 }.into() };
    let white: Hsla = gpui::white();
    let black: Hsla = gpui::black();
    div()
        .id(id)
        .debug_selector(move || selector.into())
        .relative()
        .w_full()
        .h(px(120.))
        .rounded(px(4.))
        .bg(pure)
        .cursor_crosshair()
        .child(div().absolute().inset_0().rounded(px(4.)).bg(linear_gradient(90., linear_color_stop(white, 0.), linear_color_stop(white.opacity(0.), 1.))))
        .child(div().absolute().inset_0().rounded(px(4.)).bg(linear_gradient(180., linear_color_stop(black.opacity(0.), 0.), linear_color_stop(black, 1.))))
        .child(bounds_probe(bounds))
        .child(div().absolute().size(px(12.)).ml(px(-6.)).mt(px(-6.)).rounded_full().border_2().border_color(if v > 0.6 && s < 0.4 { black } else { white }).shadow_sm().left(relative(s)).top(relative(1.0 - v)))
}

/// A picker's hue strip, with a handle at `h` (0 to 360).
pub(super) fn hue_strip(id: &'static str, selector: &'static str, h: f32, bounds: BoundsCell) -> Stateful<gpui::Div> {
    let rgba = |[r, g, b]: [f32; 3]| -> Hsla { Rgba { r, g, b, a: 1.0 }.into() };
    let hues = (0..6).map(|i| {
        let from = rgba(color::hsv_to_rgb(i as f32 * 60.0, 1.0, 1.0));
        let to = rgba(color::hsv_to_rgb((i + 1) as f32 * 60.0, 1.0, 1.0));
        div().flex_1().h_full().bg(linear_gradient(90., linear_color_stop(from, 0.), linear_color_stop(to, 1.)))
    });
    div()
        .id(id)
        .debug_selector(move || selector.into())
        .relative()
        .w_full()
        .h(px(14.))
        .cursor_pointer()
        .child(div().size_full().flex().rounded(px(3.)).overflow_hidden().children(hues))
        .child(bounds_probe(bounds))
        .child(div().absolute().top(px(-2.)).bottom(px(-2.)).w(px(4.)).ml(px(-2.)).left(relative(h / 360.0)).rounded(px(2.)).border_1().border_color(gpui::black()).bg(gpui::white()))
}

impl Console {
    pub(super) fn render_color(&self, cx: &Context<Self>) -> gpui::Div {
        let desk = self.desk.read(cx);
        let modes = ColorMode::ALL.map(|m| {
            pill(gpui::SharedString::from(format!("color-mode-{m:?}")), m.label(), self.color_mode == m)
                .debug_selector(move || format!("color mode {}", m.label()))
                .on_click(cx.listener(move |this, _, _, cx| this.set_color_mode(m, cx)))
        });
        let header = div().flex().items_center().justify_between().child(div().text_xs().text_color(Theme::text_muted()).child("Color")).child(div().flex().gap(px(4.)).children(modes));
        let body = match self.color_mode {
            ColorMode::Swatches => {
                let swatches = SWATCHES.iter().enumerate().map(|(i, (name, rgbw))| {
                    let rgbw = *rgbw;
                    div()
                        .id(("swatch", i))
                        .debug_selector(move || format!("swatch {name}"))
                        .size(px(22.))
                        .rounded(px(4.))
                        .border_1()
                        .border_color(Theme::border())
                        .bg(color_of(rgbw))
                        .cursor_pointer()
                        .hover(|s| s.border_color(Theme::text()))
                        .on_click(cx.listener(move |this, _, _, cx| this.set_color(rgbw, cx)))
                });
                div().flex().flex_wrap().gap(px(4.)).children(swatches)
            }
            ColorMode::Hsv => self.render_hsv(cx),
            ColorMode::Rgb => {
                let params: Vec<Param> = desk.selected_params().into_iter().filter(|p| crate::ui::console::PICKER.contains(p)).collect();
                let hex = desk.shown_rgb().map(color::to_hex).unwrap_or_default();
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .children(params.into_iter().map(|p| self.param_slider(p, cx)))
                    .child(div().flex().items_center().justify_between().text_xs().child(div().text_color(Theme::text_muted()).child("Hex")).child(self.value_el(Field::Hex, hex, Theme::text(), 72., cx)))
            }
        };
        div().flex().flex_col().gap(px(8.)).child(header).child(body)
    }

    pub(super) fn render_hsv(&self, cx: &Context<Self>) -> gpui::Div {
        let [h, s, v] = self.shown_hsv(cx);
        let square = sat_val_square("color-square", "color square", [h, s, v], self.slider_bounds(Drag::SatVal)).on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.start_drag(Drag::SatVal, e.position, e.modifiers.shift, cx);
        }));
        let strip = hue_strip("hue-strip", "hue strip", h, self.slider_bounds(Drag::Hue)).on_mouse_down(MouseButton::Left, cx.listener(|this, e: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            this.start_drag(Drag::Hue, e.position, e.modifiers.shift, cx);
        }));
        let labeled = |label: &'static str, field: Field, shown: String, cx: &Context<Self>| {
            div().flex().items_center().gap(px(2.)).text_xs().child(div().text_color(Theme::text_muted()).child(label)).child(self.value_el(field, shown, Theme::text(), 40., cx))
        };
        let hex = self.desk.read(cx).shown_rgb().map(color::to_hex).unwrap_or_default();
        div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(square)
            .child(strip)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(labeled("H", Field::Hue, format!("{}°", h.round() as u32 % 360), cx))
                    .child(labeled("S", Field::Saturation, format!("{}%", (s * 100.0).round() as u32), cx))
                    .child(labeled("B", Field::Brightness, format!("{}%", (v * 100.0).round() as u32), cx)),
            )
            .child(div().flex().items_center().justify_between().text_xs().child(div().text_color(Theme::text_muted()).child("Hex")).child(self.value_el(Field::Hex, hex, Theme::text(), 72., cx)))
    }
}
