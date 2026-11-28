//! The title bar: the show's name and Save, the Live and Patch tabs, settings.

use super::*;

impl Console {
    pub(super) fn render_title_bar(&self, cx: &mut Context<Self>) -> AnyElement {
        let tab = |id: &'static str, label: &'static str, glyph: Icon, view: View, cx: &mut Context<Self>| {
            let on = self.view == view;
            div()
                .id(id)
                .h(px(24.))
                .px(px(10.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(4.))
                .text_sm()
                .when(on, |el| el.bg(Theme::selected()))
                .text_color(if on { Theme::text() } else { Theme::text_muted() })
                .hover(|s| s.bg(Theme::hover()))
                .cursor_pointer()
                .on_click(cx.listener(move |this, _, _, cx| this.show_view(view, cx)))
                .child(icon(glyph, px(13.), if on { Theme::accent() } else { Theme::text_muted() }))
                .child(label)
        };
        div()
            .id("title-bar")
            .h(px(34.))
            .flex_none()
            .flex()
            .items_center()
            .justify_between()
            .bg(Theme::title_bar_bg())
            .border_b_1()
            .border_color(Theme::border_variant())
            .pl(if cfg!(target_os = "macos") { px(80.) } else { px(12.) })
            .pr(px(8.))
            .on_click(|e: &ClickEvent, window, _| {
                if e.click_count() == 2 {
                    window.titlebar_double_click();
                }
            })
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .text_sm()
                    .min_w_0()
                    .child(div().text_color(Theme::text()).font_weight(FontWeight::MEDIUM).child("airsplice-lighting"))
                    .child(icon(Icon::ChevronRight, px(12.), Theme::text_placeholder()))
                    .child(div().text_color(Theme::text_muted()).overflow_hidden().whitespace_nowrap().child(self.doc.name()))
                    .when(self.doc.dirty, |el| el.child(div().debug_selector(|| "unsaved".into()).size(px(6.)).flex_none().rounded_full().bg(Theme::text_muted())))
                    .child(
                        button("tb-save", if self.doc.dirty { "Save" } else { "Saved" }, None, Tone::Plain, true)
                            .h(px(22.))
                            .ml(px(4.))
                            .text_xs()
                            .debug_selector(|| "save".into())
                            .on_click(cx.listener(|this, _, window, cx| this.save_show(&SaveShow, window, cx))),
                    ),
            )
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(4.))
                    .child(tab("tab-live", "Live", Icon::Bulb, View::Live, cx))
                    .child(tab("tab-patch", "Patch", Icon::Grid, View::Patch, cx))
                    .child(div().w(px(6.)))
                    .child(icon_button("tb-settings", Icon::Settings, self.settings_open, cx.listener(|this, _, window, cx| this.open_settings(&OpenSettings, window, cx)))),
            )
            .into_any_element()
    }
}
