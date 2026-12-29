//! Drawing the console: one module per region of the window, each an
//! `impl Console` that renders from the console's state and sends what the
//! user does back to it. The root (`Render for Console`) lays them out and
//! binds the actions.

mod color_picker;
mod cues;
mod live;
mod pan_tilt;
mod patch;
mod playback;
mod programmer;
mod settings;
mod status_bar;
mod timeline;
mod title_bar;

use gpui::{
    AnyElement, ClickEvent, Context, FontWeight, Hsla, KeyContext, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Render, Rgba, Stateful,
    Window, div, linear_color_stop, linear_gradient, prelude::*, px, relative, rgb,
};

use crate::ui::color;
use crate::ui::console::*;
use crate::ui::icons::Icon;
use crate::ui::theme::Theme;
use crate::ui::widgets::*;
use crate::engine::Source;
use crate::show::{Drives, MscFormat, Param, Protocol};

const CUE_PANEL_WIDTH: f32 = 320.;
const PROGRAMMER_WIDTH: f32 = 272.;

/// The colors for where a value comes from.
fn source_color(source: Source) -> Hsla {
    match source {
        Source::Manual => Theme::error(),
        Source::Up => Theme::accent(),
        Source::Down => Theme::success(),
        Source::Tracked => rgb(0xc678dd).into(),
        Source::Home => Theme::text_muted(),
    }
}

/// Color swatches: label, red, green, blue, white.
const SWATCHES: [(&str, [f32; 4]); 9] = [
    ("White", [1.0, 1.0, 1.0, 1.0]),
    ("Red", [1.0, 0.0, 0.0, 0.0]),
    ("Amber", [1.0, 0.5, 0.0, 0.0]),
    ("Yellow", [1.0, 0.9, 0.0, 0.0]),
    ("Green", [0.0, 1.0, 0.0, 0.0]),
    ("Cyan", [0.0, 1.0, 1.0, 0.0]),
    ("Blue", [0.0, 0.0, 1.0, 0.0]),
    ("Magenta", [1.0, 0.0, 1.0, 0.0]),
    ("Lavender", [0.6, 0.4, 1.0, 0.0]),
];

fn color_of(rgbw: [f32; 4]) -> Hsla {
    let w = rgbw[3] * 0.6;
    Rgba { r: (rgbw[0] + w).min(1.0), g: (rgbw[1] + w).min(1.0), b: (rgbw[2] + w).min(1.0), a: 1.0 }.into()
}

/// Channels as a desk writes them: "1 thru 3 + 7".
pub fn channel_list(channels: impl IntoIterator<Item = u32>) -> String {
    let mut runs: Vec<(u32, u32)> = Vec::new();
    for c in channels {
        match runs.last_mut() {
            Some((_, end)) if *end + 1 == c => *end = c,
            _ => runs.push((c, c)),
        }
    }
    runs.iter().map(|(a, b)| if a == b { a.to_string() } else { format!("{a} thru {b}") }).collect::<Vec<_>>().join(" + ")
}

impl Console {
    fn field_el(&self, field: Field, placeholder: &str, cx: &Context<Self>) -> impl IntoElement {
        let (text, editing) = self.field_shown(field, cx);
        crate::ui::widgets::field(field.id(), &text, placeholder, editing, self.invalid == Some(field)).debug_selector(move || field.id().to_string()).on_mouse_down(
            MouseButton::Left,
            cx.listener(move |this, _, _, cx| {
                cx.stop_propagation();
                this.start_editing(field, cx);
            }),
        )
    }
}

fn secs(s: f64) -> String {
    let t = format!("{s:.2}");
    format!("{}s", t.trim_end_matches('0').trim_end_matches('.'))
}

impl Render for Console {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut context = KeyContext::new_with_defaults();
        context.add(CONSOLE_CONTEXT);
        if self.editing.is_some() {
            context.add("editing");
        }
        let center = match self.view {
            View::Live => self.render_live(window, cx),
            View::Patch => self.render_patch(cx),
        };
        // The timeline is across the window under the cue list, the
        // channels and the programmer, over playback: as wide as there is,
        // since its ruler is a whole cycle.
        let timeline = self.render_timeline(cx).filter(|_| self.view == View::Live && !self.desk.read(cx).show.patch.is_empty());
        let picker = timeline.as_ref().and_then(|_| self.render_point_picker(window, cx));
        let settings = self.render_settings(window, cx);
        div()
            .id("root")
            .key_context(context)
            .track_focus(&self.focus)
            .relative()
            .size_full()
            .flex()
            .flex_col()
            .bg(Theme::editor_bg())
            .text_color(Theme::text())
            .on_key_down(cx.listener(Self::editing_key))
            .on_action(cx.listener(Self::go))
            .on_action(cx.listener(Self::back))
            .on_action(cx.listener(Self::release))
            .on_action(cx.listener(Self::record))
            .on_action(cx.listener(Self::update))
            .on_action(cx.listener(Self::clear_programmer))
            .on_action(cx.listener(Self::select_all))
            .on_action(cx.listener(Self::escape))
            .on_action(cx.listener(Self::full))
            .on_action(cx.listener(Self::out))
            .on_action(cx.listener(Self::open_settings))
            .on_action(cx.listener(Self::new_show))
            .on_action(cx.listener(Self::open_show))
            .on_action(cx.listener(Self::save_show))
            .on_action(cx.listener(Self::save_show_as))
            .on_action(cx.listener(Self::open_demo))
            .on_action(cx.listener(Self::renumber_cues))
            .on_action(cx.listener(Self::toggle_blind))
            .on_action(cx.listener(|this, _: &ShowLive, _, cx| this.show_view(View::Live, cx)))
            .on_action(cx.listener(|this, _: &ShowPatch, _, cx| this.show_view(View::Patch, cx)))
            .on_mouse_down(MouseButton::Left, cx.listener(|this, _, window, cx| {
                this.commit_editing(cx);
                window.focus(&this.focus);
            }))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if e.pressed_button == Some(MouseButton::Left) {
                    this.timeline_move(e.position, e.modifiers.shift, cx);
                    this.update_drag(e.position, e.modifiers.shift, cx);
                } else if this.pointer.drag.is_some() {
                    this.end_drag(cx);
                } else if this.timeline.grab.is_some() {
                    this.timeline_up(cx);
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, e: &MouseUpEvent, _, cx| {
                if this.pointer.drag.is_some() {
                    this.update_drag(e.position, e.modifiers.shift, cx);
                    this.end_drag(cx);
                }
                if this.timeline.grab.is_some() {
                    this.timeline_move(e.position, e.modifiers.shift, cx);
                    this.timeline_up(cx);
                }
            }))
            .child(self.render_title_bar(cx))
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.render_cues(cx))
                    .child(center)
                    .when(self.view == View::Live && !self.desk.read(cx).show.patch.is_empty(), |el| el.child(self.render_programmer(cx))),
            )
            .children(timeline)
            .child(self.render_playback(cx))
            .child(self.render_status_bar(cx))
            .children(picker)
            .children(settings)
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn channel_lists_read_as_a_desk_writes_them() {
        assert_eq!(super::channel_list([1, 2, 3, 7, 9, 10]), "1 thru 3 + 7 + 9 thru 10");
        assert_eq!(super::channel_list([5]), "5");
    }
}
