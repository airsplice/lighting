//! The console driven through its window on GPUI's test platform:
//! clicks, keys and drags, as a user makes them. Shared helpers here; the
//! tests by area in the modules.

mod cues;
mod effects;
mod files;
mod frame_timing;
mod hue;
mod library;
mod patch;
mod playback;
mod programmer;
mod remote;
mod timeline;

pub(super) use gpui::{Modifiers, VisualTestContext, px};

pub(super) use super::*;
pub(super) use crate::engine::{self, Look};
pub(super) use crate::show::Cue;

pub(super) fn console(cx: &mut gpui::TestAppContext, store: Option<PathBuf>) -> (gpui::Entity<Console>, &mut VisualTestContext) {
    cx.update(bind_keys);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut c = Console::new(store, Output::manual(), window, cx);
        c.desk.as_mut(cx).fake_now = Some(0.0);
        // As a console a moment after launch has it.
        c.library.wait_for_ofl();
        c.search_library("");
        c
    });
    // A test window's first frame takes no clicks; a real one is drawn
    // again as soon as the pointer moves over it.
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    (view, cx)
}

pub(super) fn with_demo(view: &gpui::Entity<Console>, cx: &mut VisualTestContext) {
    view.update(cx, |c, cx| {
        c.load_show(Show::demo(), cx);
        cx.notify();
    });
    cx.run_until_parked();
}

pub(super) fn set_time(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, t: f64) {
    view.update(cx, |c, cx| c.desk.as_mut(cx).fake_now = Some(t));
}

pub(super) fn click(cx: &mut VisualTestContext, selector: &'static str, modifiers: Modifiers) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not on screen"));
    // The pointer arrives before it clicks, as a hand's does: a click with
    // no hover first is not one GPUI acts on.
    cx.simulate_mouse_move(bounds.center(), None, modifiers);
    cx.simulate_click(bounds.center(), modifiers);
    cx.run_until_parked();
}

/// Universe 1's level at `address`, as it goes out: in the Art-Net
/// packets the output puts on the network at its next send.
pub(super) fn dmx(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, address: usize) -> u8 {
    view.read_with(cx, |c, cx| {
        c.desk.read(cx).output.send_now();
        crate::desk::tests::artnet(&c.desk.read(cx).output.take_sent(), 1).map_or(0, |slots| slots[address - 1])
    })
}

/// The programmer's value of `param` on `channel`.
pub(super) fn programmed(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, channel: u32, param: Param) -> Option<f32> {
    view.read_with(cx, |c, cx| c.desk.read(cx).engine.programmer.get(&(channel, param)).copied())
}

pub(super) fn close(a: Option<f32>, b: f32) -> bool {
    a.is_some_and(|a| (a - b).abs() < 0.002)
}

/// Within a pixel or so of a drag's share of a pad.
pub(super) fn near(a: Option<f32>, b: f32) -> bool {
    a.is_some_and(|a| (a - b).abs() < 0.006)
}
