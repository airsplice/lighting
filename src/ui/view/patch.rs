//! Patch: the Add fixtures form and the patch table.

use super::*;

impl Console {
    pub(super) fn render_patch(&self, cx: &mut Context<Self>) -> AnyElement {
        let conflicts = self.show.conflicts();
        let kinds = FixtureKind::ALL.iter().map(|&k| pill(gpui::SharedString::from(format!("kind-{k:?}")), k.label(), self.add.kind == k).on_click(cx.listener(move |this, _, _, cx| this.set_add_kind(k, cx)))).collect::<Vec<_>>();
        let labeled = |label: &str, field: Field, width: f32, cx: &mut Context<Self>| {
            div().w(px(width)).flex().flex_col().gap(px(2.)).child(div().text_xs().text_color(Theme::text_muted()).child(label.to_string())).child(self.field_el(field, "", cx))
        };
        let footprint = self.add.kind.footprint();
        let header = |text: &str, width: Option<f32>| {
            let el = div().text_xs().text_color(Theme::text_placeholder()).child(text.to_string());
            match width {
                Some(w) => el.w(px(w)).flex_none(),
                None => el.flex_1().min_w_0(),
            }
        };
        let rows = self.show.patch.iter().map(|f| {
            let channel = f.channel;
            let conflict = conflicts.contains(&channel);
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
                .child(mono(channel.to_string()).w(px(48.)).flex_none())
                .child(div().flex_1().min_w_0().child(self.field_el(Field::FixtureName(channel), "No name", cx)))
                .child(one_line(div().text_color(Theme::text_muted())).w(px(150.)).flex_none().child(f.kind.label()))
                .child(div().w(px(64.)).flex_none().child(self.field_el(Field::FixtureUniverse(channel), "", cx)))
                .child(div().w(px(64.)).flex_none().child(self.field_el(Field::FixtureAddress(channel), "", cx)))
                .child(
                    div()
                        .w(px(84.))
                        .flex_none()
                        .flex()
                        .items_center()
                        .gap(px(4.))
                        .text_xs()
                        .text_color(if conflict { Theme::error() } else { Theme::text_placeholder() })
                        .when(conflict, |el| el.child(icon(Icon::Warning, px(12.), Theme::error())))
                        .child(if conflict { "Overlaps".to_string() } else { format!("to {}", f.last_address()) }),
                )
                .child(icon_button(("unpatch", channel as usize), Icon::Close, false, cx.listener(move |this, _, _, cx| this.remove_fixture(channel, cx))))
        }).collect::<Vec<_>>();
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
                    .child(div().flex().flex_wrap().gap(px(6.)).children(kinds))
                    .child(
                        div()
                            .flex()
                            .items_end()
                            .gap(px(10.))
                            .child(labeled("How many", Field::AddCount, 72., cx))
                            .child(labeled("From channel", Field::AddChannel, 96., cx))
                            .child(labeled("Universe", Field::AddUniverse, 72., cx))
                            .child(labeled("Address", Field::AddAddress, 72., cx))
                            .child(button("patch-add", "Add", Some(Icon::Plus), Tone::Primary, true).on_click(cx.listener(|this, _, _, cx| this.add_fixtures(cx)))),
                    )
                    .child(div().text_xs().text_color(Theme::text_placeholder()).child(format!(
                        "{} uses {footprint} DMX channel{} each. Fixtures are numbered and addressed one after another.",
                        self.add.kind.label(),
                        if footprint == 1 { "" } else { "s" }
                    )))
                    .children(self.add.kind.note().map(|n| div().text_xs().text_color(Theme::warning()).child(n))),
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
                            .child(header("CHANNEL", Some(48.)))
                            .child(header("NAME", None))
                            .child(header("TYPE", Some(150.)))
                            .child(header("UNIVERSE", Some(64.)))
                            .child(header("ADDRESS", Some(64.)))
                            .child(header("", Some(84.)))
                            .child(div().w(px(24.)).flex_none()),
                    )
                    .when(self.show.patch.is_empty(), |el| el.child(div().px(px(8.)).py(px(8.)).text_sm().text_color(Theme::text_placeholder()).child("Nothing patched yet.")))
                    .children(rows),
            )
            .into_any_element()
    }
}
