use gpui::{Modifiers, VisualTestContext, px};

use super::*;
use crate::show::Cue;

fn console(cx: &mut gpui::TestAppContext, store: Option<PathBuf>) -> (gpui::Entity<Console>, &mut VisualTestContext) {
    cx.update(bind_keys);
    let (view, cx) = cx.add_window_view(|window, cx| {
        let mut c = Console::new(store, Output::silent(), window, cx);
        c.fake_now = Some(0.0);
        c
    });
    // A test window's first frame takes no clicks; a real one is drawn
    // again as soon as the pointer moves over it.
    view.update(cx, |_, cx| cx.notify());
    cx.run_until_parked();
    (view, cx)
}

fn with_demo(view: &gpui::Entity<Console>, cx: &mut VisualTestContext) {
    view.update(cx, |c, cx| {
        c.load_show(Show::demo());
        cx.notify();
    });
    cx.run_until_parked();
}

fn set_time(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, t: f64) {
    view.update(cx, |c, _| c.fake_now = Some(t));
}

fn click(cx: &mut VisualTestContext, selector: &'static str, modifiers: Modifiers) {
    cx.run_until_parked();
    let bounds = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not on screen"));
    // The pointer arrives before it clicks, as a hand's does: a click with
    // no hover first is not one GPUI acts on.
    cx.simulate_mouse_move(bounds.center(), None, modifiers);
    cx.simulate_click(bounds.center(), modifiers);
    cx.run_until_parked();
}

/// Universe 1's level at `address`, as the DMX thread would send it.
fn dmx(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, address: usize) -> u8 {
    view.read_with(cx, |c, _| c.output.frame().universes.get(&1).map_or(0, |u| u[address - 1]))
}

#[gpui::test]
fn go_and_back_run_the_cues_from_the_keyboard_and_the_go_button(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("space");
    assert_eq!(view.read_with(cx, |c, _| c.engine.active()), Some(CueNumber::whole(1)));
    // Cue 1 fades front 1 (address 101) to 70% over 3 s.
    set_time(&view, cx, 1.5);
    view.update(cx, |c, _| c.push_frame());
    assert_eq!(dmx(&view, cx, 101), 89, "35%, halfway through the fade");
    set_time(&view, cx, 10.0);
    view.update(cx, |c, _| c.push_frame());
    assert_eq!(dmx(&view, cx, 101), 179);
    assert_eq!(dmx(&view, cx, 1), 0, "nothing at airsplice-player's default address");
    // Its OSC had nowhere to go (no socket in tests): the status bar says so.
    let notice = view.read_with(cx, |c, _| c.notice.clone()).unwrap();
    assert!(notice.1 && notice.0.contains("Cue 1") && notice.0.contains("no network socket"), "{notice:?}");

    click(cx, "go", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.engine.active()), Some(CueNumber::whole(2)), "the GO button");
    cx.simulate_keystrokes("shift-space");
    assert_eq!(view.read_with(cx, |c, _| c.engine.active()), Some(CueNumber::whole(1)), "BACK");
    // Double-clicking a cue goes to it.
    cx.run_until_parked();
    click(cx, "cue 3", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.cue_selected), Some(CueNumber::whole(3)), "one click selects");
    view.update(cx, |c, cx| c.go_to(CueNumber::whole(3), cx));
    assert_eq!(view.read_with(cx, |c, _| c.engine.active()), Some(CueNumber::whole(3)));
    cx.simulate_keystrokes("space");
    assert_eq!(view.read_with(cx, |c, _| c.notice.clone().map(|n| n.0)), Some("End of the cue list".into()));
}

#[gpui::test]
fn set_levels_by_hand_and_record_them_as_a_cue(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("space space space");
    set_time(&view, cx, 30.0);
    // Select a wash by clicking its tile, add a second with shift.
    click(cx, "tile 11", Modifiers::none());
    click(cx, "tile 12", Modifiers::shift());
    assert_eq!(view.read_with(cx, |c, _| c.selected.iter().copied().collect::<Vec<_>>()), [11, 12]);
    cx.simulate_keystrokes("f");
    click(cx, "swatch Blue", Modifiers::none());
    let manual = view.read_with(cx, |c, _| c.engine.programmer.len());
    assert_eq!(manual, 2 * 5, "intensity and four colors on two washes");
    // Wash 1 is RGBW at address 121; full blue.
    assert_eq!((dmx(&view, cx, 121), dmx(&view, cx, 123), dmx(&view, cx, 124)), (0, 255, 0));
    cx.simulate_keystrokes("secondary-r");
    view.read_with(cx, |c, _| {
        assert_eq!(c.engine.active(), Some(CueNumber::whole(4)), "after cue 3, the active one");
        assert!(c.engine.programmer.is_empty());
        assert_eq!(c.show.cues.last().unwrap().moves[&11][&Param::Blue], 1.0);
        assert_eq!(c.cue_selected, Some(CueNumber::whole(4)), "the new cue is ready to name");
    });
    assert_eq!(dmx(&view, cx, 123), 255, "the stage did not change");
    // Escape deselects; Full then does nothing.
    cx.simulate_keystrokes("escape f");
    assert!(view.read_with(cx, |c, _| c.selected.is_empty() && c.engine.programmer.is_empty()));
    // Update adds to the active cue.
    click(cx, "tile 1", Modifiers::none());
    cx.simulate_keystrokes("o secondary-u");
    assert_eq!(view.read_with(cx, |c, _| c.show.cues.last().unwrap().moves[&1][&Param::Intensity]), 0.0);
}

#[gpui::test]
fn a_cue_is_named_and_timed_by_typing(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| c.select_cue(CueNumber::whole(2), cx));
    cx.run_until_parked();
    click(cx, "field-CueLabel", Modifiers::none());
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
    cx.simulate_keystrokes("s h a d e space 2 enter");
    let cue = |cx: &mut VisualTestContext| view.read_with(cx, |c, _| c.show.cues.iter().find(|q| q.number == CueNumber::whole(2)).cloned().unwrap());
    assert_eq!(cue(cx).label, "shade 2");
    assert_eq!(view.read_with(cx, |c, _| c.engine.active()), None, "space typed a space, not GO");

    view.update(cx, |c, cx| c.start_editing(Field::CueFade, cx));
    cx.simulate_keystrokes("backspace 1 . 5 tab");
    assert_eq!(cue(cx).fade, 1.5);
    view.update(cx, |c, cx| c.start_editing(Field::CueFollow, cx));
    cx.simulate_keystrokes("2 enter");
    assert_eq!(cue(cx).follow, Some(2.0));
    // A time that is not one is refused, and the field marked.
    view.update(cx, |c, cx| c.start_editing(Field::CueFade, cx));
    cx.simulate_keystrokes("x enter");
    assert_eq!((cue(cx).fade, view.read_with(cx, |c, _| c.invalid)), (1.5, Some(Field::CueFade)));
    // Escape leaves a field as it was.
    view.update(cx, |c, cx| c.start_editing(Field::CueLabel, cx));
    cx.simulate_keystrokes("z z escape");
    assert_eq!(cue(cx).label, "shade 2");
    // Triggers are checked as they are typed.
    view.update(cx, |c, cx| c.start_editing(Field::CueMsc, cx));
    cx.simulate_keystrokes("g o space 2 enter");
    assert_eq!(cue(cx).msc, "go 2");
    view.update(cx, |c, cx| c.start_editing(Field::CueOsc, cx));
    for _ in 0..20 {
        cx.simulate_keystrokes("backspace");
    }
    cx.simulate_keystrokes("c l i p enter");
    assert_eq!(cue(cx).osc, "/airsplice/clip/2", "not an OSC address");
    // Renumbering keeps the list in order.
    view.update(cx, |c, cx| c.start_editing(Field::CueNumber, cx));
    cx.simulate_keystrokes("backspace 9 enter");
    let numbers = view.read_with(cx, |c, _| c.show.cues.iter().map(|q| q.number.to_string()).collect::<Vec<_>>());
    assert_eq!(numbers, ["1", "3", "9"]);
    assert_eq!(view.read_with(cx, |c, _| c.cue_selected), Some(CueNumber::whole(9)));
}

#[gpui::test]
fn a_follow_fires_the_next_cue_and_its_triggers(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.cues[0].follow = Some(1.0);
        show.cues[1].osc.clear();
        show.cues[1].msc = "GO 2".into();
        c.load_show(show);
        cx.notify();
    });
    cx.simulate_keystrokes("space");
    set_time(&view, cx, 1.0);
    view.update(cx, |c, cx| c.tick(cx));
    assert_eq!(view.read_with(cx, |c, _| c.engine.active()), Some(CueNumber::whole(2)));
    let notice = view.read_with(cx, |c, _| c.notice.clone()).unwrap();
    assert!(notice.0.starts_with("Cue 2:"), "MSC was attempted: {notice:?}");
}

#[gpui::test]
fn fixtures_are_patched_from_the_form(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    // Empty: the welcome offers to patch.
    click(cx, "welcome-patch-button", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.view), View::Patch);
    view.update(cx, |c, cx| c.set_add_kind(FixtureKind::Rgbw, cx));
    view.update(cx, |c, cx| c.start_editing(Field::AddCount, cx));
    cx.simulate_keystrokes("backspace 4 tab");
    view.update(cx, |c, cx| c.start_editing(Field::AddChannel, cx));
    cx.simulate_keystrokes("backspace 1 1 enter");
    view.update(cx, |c, cx| c.add_fixtures(cx));
    view.read_with(cx, |c, _| {
        let at: Vec<_> = c.show.patch.iter().map(|f| (f.channel, f.address)).collect();
        assert_eq!(at, [(11, 1), (12, 5), (13, 9), (14, 13)]);
        assert_eq!((c.add.channel, c.add.address), (15, 17), "the form moves on");
    });
    // A clash is shown, not refused.
    view.update(cx, |c, cx| c.start_editing(Field::FixtureAddress(14), cx));
    cx.simulate_keystrokes("backspace backspace 1 0 enter");
    assert_eq!(view.read_with(cx, |c, _| c.show.conflicts()), [13, 14]);
    // Beyond the universe is refused.
    view.update(cx, |c, cx| c.start_editing(Field::FixtureAddress(14), cx));
    cx.simulate_keystrokes("backspace backspace 5 1 2 enter");
    assert_eq!(view.read_with(cx, |c, _| (c.show.fixture(14).unwrap().address, c.invalid)), (10, Some(Field::FixtureAddress(14))));
    view.update(cx, |c, cx| c.remove_fixture(14, cx));
    assert!(view.read_with(cx, |c, _| c.show.conflicts().is_empty()));
    // The DMX goes out for what is patched.
    assert_eq!(view.read_with(cx, |c, _| c.output.frame().universes.keys().copied().collect::<Vec<_>>()), [1]);
}

#[gpui::test]
fn settings_choose_where_the_output_goes(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("secondary-,");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings").is_some());
    view.update(cx, |c, cx| c.set_protocol(Protocol::Sacn, cx));
    assert_eq!(view.read_with(cx, |c, _| c.output.frame().protocol), Some(Protocol::Sacn));
    view.update(cx, |c, cx| c.start_editing(Field::DmxHost, cx));
    cx.simulate_keystrokes("d e s k enter");
    assert_eq!(view.read_with(cx, |c, _| (c.show.output.dmx_host.clone(), c.invalid)), (String::new(), Some(Field::DmxHost)));
    view.update(cx, |c, cx| c.start_editing(Field::DmxHost, cx));
    cx.simulate_keystrokes("1 0 . 0 . 0 . 9 enter");
    assert_eq!(view.read_with(cx, |c, _| c.output.frame().host), "10.0.0.9");
    view.update(cx, |c, cx| c.start_editing(Field::MscDevice, cx));
    cx.simulate_keystrokes("backspace backspace backspace 1 1 5 enter");
    assert_eq!(view.read_with(cx, |c, _| c.show.output.msc_device), 127, "115 is a group, not a device");
    view.update(cx, |c, cx| c.start_editing(Field::OscPort, cx));
    cx.simulate_keystrokes("backspace backspace backspace backspace 9 0 0 0 enter");
    assert_eq!(view.read_with(cx, |c, _| c.show.output.osc_port), 9000);
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |c, _| c.settings_open));
}

#[gpui::test]
fn master_and_blackout_scale_intensity_only(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| {
        c.selected = [1, 21].into();
        c.set_param(Param::Intensity, 1.0, cx);
        c.set_param(Param::Pan, 1.0, cx);
        c.set_master(0.5, cx);
    });
    // Spot 1 is at 141: pan, pan fine, tilt, tilt fine, intensity.
    assert_eq!((dmx(&view, cx, 101), dmx(&view, cx, 141), dmx(&view, cx, 145)), (128, 255, 128));
    click(cx, "blackout", Modifiers::none());
    assert_eq!((dmx(&view, cx, 101), dmx(&view, cx, 141), dmx(&view, cx, 145)), (0, 255, 0));
}

#[gpui::test]
fn the_working_show_is_kept_between_launches(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-working-{}", std::process::id()));
    let store = dir.join("working.json");
    let _ = std::fs::remove_dir_all(&dir);
    let (view, cx) = console(cx, Some(store.clone()));
    // Nothing to lose: the demo opens without asking.
    click(cx, "welcome-demo-button", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.show.cues.len()), 3);
    view.update(cx, |c, cx| {
        c.select_cue(CueNumber::whole(1), cx);
        c.start_editing(Field::CueLabel, cx);
    });
    cx.simulate_keystrokes("backspace x enter");
    let kept: Working = serde_json::from_slice(&std::fs::read(&store).unwrap()).unwrap();
    assert_eq!(kept.show.cues[0].label, "Warm opex");
    // Replacing a show with something in it asks first.
    cx.simulate_keystrokes("secondary-n");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, _| c.show.cues.len()), 3);
    cx.simulate_keystrokes("secondary-n");
    cx.simulate_prompt_answer("Replace");
    cx.run_until_parked();
    assert!(view.read_with(cx, |c, _| c.show.patch.is_empty()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn a_show_saved_to_a_file_names_the_window(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-file-{}", std::process::id()));
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| c.save_to(&dir.join("Hamlet"), cx));
    let saved = dir.join("Hamlet.airsplice");
    assert_eq!(view.read_with(cx, |c, _| (c.file.clone(), c.show_name())), (Some(saved.clone()), "Hamlet".into()));
    assert_eq!(Show::load(&saved).unwrap(), Show::demo());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn every_view_draws(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    assert!(cx.debug_bounds("welcome-demo-button").is_some(), "the welcome on an empty show");
    with_demo(&view, cx);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.add_fixtures(FixtureKind::Player, 1, 101, 2, 1).unwrap();
        show.cues.push(Cue { number: CueNumber::whole(4), label: "A very long label that will not fit in the cue list at all".into(), follow: Some(2.0), ..Cue::default() });
        c.load_show(show);
        c.selected = [1, 11, 21, 101].into();
        c.cue_selected = Some(CueNumber::whole(4));
        cx.notify();
    });
    cx.simulate_keystrokes("space");
    set_time(&view, cx, 1.0);
    cx.run_until_parked();
    for selector in ["tile 101", "swatch Red", "go", "cue 4", "field-CueOsc"] {
        assert!(cx.debug_bounds(selector).is_some(), "{selector}");
    }
    cx.simulate_keystrokes("secondary-2");
    cx.run_until_parked();
    assert!(cx.debug_bounds("field-AddCount").is_some());
    cx.simulate_keystrokes("secondary-,");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings").is_some());
}

/// The programmer's value of `param` on `channel`.
fn programmed(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, channel: u32, param: Param) -> Option<f32> {
    view.read_with(cx, |c, _| c.engine.programmer.get(&(channel, param)).copied())
}

fn close(a: Option<f32>, b: f32) -> bool {
    a.is_some_and(|a| (a - b).abs() < 0.002)
}

/// Within a pixel or so of a drag's share of a pad.
fn near(a: Option<f32>, b: f32) -> bool {
    a.is_some_and(|a| (a - b).abs() < 0.006)
}

#[gpui::test]
fn values_are_typed_into_the_programmer(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 21", Modifiers::none());
    // Click the value: what is there is selected, so typing replaces it.
    click(cx, "field-Param(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("4 0 enter");
    assert_eq!(programmed(&view, cx, 21, Param::Intensity), Some(0.4));
    // A number typed with channels selected is their intensity.
    cx.simulate_keystrokes("7 5 enter");
    assert_eq!(programmed(&view, cx, 21, Param::Intensity), Some(0.75));
    assert_eq!(view.read_with(cx, |c, _| c.engine.active()), None, "digits are not GO");
    // Tab moves on to the next value; pan takes a decimal.
    click(cx, "field-Param(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("tab");
    assert_eq!(view.read_with(cx, |c, _| c.editing.as_ref().map(|e| e.field)), Some(Field::Param(Param::Pan)));
    cx.simulate_keystrokes("3 3 . 5 tab");
    assert!(close(programmed(&view, cx, 21, Param::Pan), 0.335));
    assert_eq!(view.read_with(cx, |c, _| c.editing.as_ref().map(|e| e.field)), Some(Field::Param(Param::Tilt)));
    // Out of range is refused and marked; leaving a value untouched sets nothing.
    cx.simulate_keystrokes("1 2 0 enter");
    assert_eq!(view.read_with(cx, |c, _| c.invalid), Some(Field::Param(Param::Tilt)));
    assert_eq!(programmed(&view, cx, 21, Param::Tilt), None);
    click(cx, "field-Param(Tilt)", Modifiers::none());
    cx.simulate_keystrokes("enter");
    assert_eq!(programmed(&view, cx, 21, Param::Tilt), None, "Enter on what was there sets nothing");
    // Escape cancels typing.
    click(cx, "field-Param(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("1 escape");
    assert_eq!(programmed(&view, cx, 21, Param::Intensity), Some(0.75));
}

#[gpui::test]
fn the_player_control_channel_has_a_button_per_mode(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.add_fixtures(FixtureKind::Player, 1, 30, 1, 1).unwrap();
        c.load_show(show);
        c.selected = [30].into();
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("slider-Control").is_none(), "buttons, not a slider");
    click(cx, "range Loop", Modifiers::none());
    assert_eq!(dmx(&view, cx, 2), 69, "the middle of Loop, 50 to 89");
    click(cx, "range Stop", Modifiers::none());
    assert_eq!(dmx(&view, cx, 2), 189);
    // Clip is a level: typed.
    click(cx, "field-Param(Clip)", Modifiers::none());
    cx.simulate_keystrokes("9 enter");
    assert_eq!(dmx(&view, cx, 1), 9);
}

#[gpui::test]
fn color_is_picked_by_hue_and_brightness_or_typed(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 11", Modifiers::none());
    click(cx, "color mode HSV", Modifiers::none());
    // The square's top right corner: full saturation and brightness.
    let square = cx.debug_bounds("color square").unwrap();
    let corner = gpui::point(square.right() - px(1.), square.top() + px(1.));
    cx.simulate_mouse_move(corner, None, Modifiers::none());
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    // Hue 0 is red; white takes no part in a saturated color.
    let rgbw = [Param::Red, Param::Green, Param::Blue, Param::White].map(|p| programmed(&view, cx, 11, p).unwrap_or(-1.0));
    assert!(rgbw[0] > 0.97 && rgbw[1] < 0.02 && rgbw[2] < 0.02 && rgbw[3] < 0.02, "{rgbw:?}");
    // The hue strip's middle: cyan.
    let strip = cx.debug_bounds("hue strip").unwrap();
    cx.simulate_mouse_move(strip.center(), None, Modifiers::none());
    cx.simulate_mouse_down(strip.center(), gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(strip.center(), gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    let hue = view.read_with(cx, |c, _| c.shown_hsv()[0]);
    assert!((hue - 180.0).abs() < 3.0, "{hue}");
    // Typed hex: an RGBW fixture makes the shared part with white.
    click(cx, "field-Hex", Modifiers::none());
    cx.simulate_keystrokes("# f f 8 0 4 0 enter");
    let rgbw = [Param::Red, Param::Green, Param::Blue, Param::White].map(|p| programmed(&view, cx, 11, p).unwrap());
    assert!(close(Some(rgbw[0]), 0.749) && close(Some(rgbw[1]), 0.251) && close(Some(rgbw[2]), 0.0) && close(Some(rgbw[3]), 0.251), "{rgbw:?}");
    assert_eq!(view.read_with(cx, |c, _| c.field_text(Field::Hex)), "#FF8040");
    // Typed brightness keeps the hue.
    click(cx, "field-Brightness", Modifiers::none());
    cx.simulate_keystrokes("5 0 enter");
    assert_eq!(view.read_with(cx, |c, _| c.field_text(Field::Hex)), "#804020");
    // RGB: a slider and a typed value for each emitter.
    click(cx, "color mode RGB", Modifiers::none());
    click(cx, "field-Param(White)", Modifiers::none());
    cx.simulate_keystrokes("1 0 0 enter");
    assert_eq!(programmed(&view, cx, 11, Param::White), Some(1.0));
}

#[gpui::test]
fn pan_and_tilt_are_dragged_on_a_pad(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 21", Modifiers::none());
    let pad = cx.debug_bounds("pan tilt pad").unwrap();
    // A click away from the handle jumps there: bottom left is pan 0, tilt 0.
    let corner = gpui::point(pad.left() + px(1.), pad.bottom() - px(1.));
    cx.simulate_mouse_move(corner, None, Modifiers::none());
    cx.simulate_mouse_down(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(corner, gpui::MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert!(programmed(&view, cx, 21, Param::Pan).unwrap() < 0.02 && programmed(&view, cx, 21, Param::Tilt).unwrap() < 0.02);
    view.update(cx, |c, cx| {
        c.set_param(Param::Pan, 0.5, cx);
        c.set_param(Param::Tilt, 0.5, cx);
    });
    cx.run_until_parked();
    // Grabbing the handle moves it from where it is: a quarter of the
    // width right is pan +25%; with Shift, a tenth of that.
    let (start, quarter) = (pad.center(), pad.size.width / 4.);
    cx.simulate_mouse_move(start, None, Modifiers::none());
    cx.simulate_mouse_down(start, gpui::MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(gpui::point(start.x + px(4.), start.y), Some(gpui::MouseButton::Left), Modifiers::none());
    assert!(near(programmed(&view, cx, 21, Param::Pan), 0.5 + 4.0 / f32::from(pad.size.width)), "no jump on grabbing the handle");
    cx.simulate_mouse_move(gpui::point(start.x + quarter, start.y), Some(gpui::MouseButton::Left), Modifiers::none());
    assert!(near(programmed(&view, cx, 21, Param::Pan), 0.75), "{:?}", programmed(&view, cx, 21, Param::Pan));
    cx.simulate_mouse_move(gpui::point(start.x + quarter, start.y), Some(gpui::MouseButton::Left), Modifiers::shift());
    cx.simulate_mouse_move(gpui::point(start.x + quarter * 2., start.y), Some(gpui::MouseButton::Left), Modifiers::shift());
    assert!(near(programmed(&view, cx, 21, Param::Pan), 0.775), "{:?}", programmed(&view, cx, 21, Param::Pan));
    cx.simulate_mouse_up(gpui::point(start.x + quarter * 2., start.y), gpui::MouseButton::Left, Modifiers::shift());
    assert!(view.read_with(cx, |c, _| c.drag.is_none()));
    // Up is more tilt; it is 16-bit on the wire (spot 1 at 141).
    assert!(close(programmed(&view, cx, 21, Param::Tilt), 0.5));
    let pan = (programmed(&view, cx, 21, Param::Pan).unwrap() * 65535.0).round() as u16;
    assert_eq!((dmx(&view, cx, 141), dmx(&view, cx, 142), dmx(&view, cx, 143)), ((pan >> 8) as u8, pan as u8, 0x80));
}

#[gpui::test]
fn channels_are_added_to_the_cue_open_on_the_left(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("space");
    // Open cue 2, set the RGBW washes, Update: they go into cue 2.
    click(cx, "cue 2", Modifiers::none());
    click(cx, "tile 11", Modifiers::none());
    cx.simulate_keystrokes("5 0 enter");
    click(cx, "update", Modifiers::none());
    view.read_with(cx, |c, _| {
        assert_eq!(c.show.cues[1].moves[&11][&Param::Intensity], 0.5);
        assert_eq!(c.engine.active(), Some(CueNumber::whole(1)), "cue 1 still plays");
        assert_eq!(c.engine.programmer.len(), 1, "what was set stays on stage");
        assert_eq!(c.notice.as_ref().map(|n| n.0.as_str()), Some("Updated cue 2. What you set stays on stage until you Clear."));
    });
    // With no cue open, Update adds to the active one.
    view.update(cx, |c, cx| {
        c.cue_selected = None;
        cx.notify();
    });
    cx.simulate_keystrokes("secondary-backspace");
    click(cx, "tile 1", Modifiers::none());
    cx.simulate_keystrokes("2 0 enter secondary-u");
    assert_eq!(view.read_with(cx, |c, _| c.show.cues[0].moves[&1][&Param::Intensity]), 0.2);
}

#[gpui::test]
fn renumbering_the_cues_asks_first(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.cues[1].number = CueNumber::parse("1.5").unwrap();
        show.cues[2].number = CueNumber::whole(8);
        c.load_show(show);
        c.cue_selected = Some(CueNumber::whole(8));
        cx.notify();
    });
    click(cx, "renumber", Modifiers::none());
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, _| c.show.cues[2].number), CueNumber::whole(8));
    click(cx, "renumber", Modifiers::none());
    cx.simulate_prompt_answer("Renumber");
    cx.run_until_parked();
    view.read_with(cx, |c, _| {
        assert_eq!(c.show.cues.iter().map(|q| q.number.to_string()).collect::<Vec<_>>(), ["1", "2", "3"]);
        assert_eq!(c.cue_selected, Some(CueNumber::whole(3)), "the open cue follows");
    });
    // Already 1 to 3: nothing to ask.
    click(cx, "renumber", Modifiers::none());
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn the_title_bar_saves_and_shows_unsaved_changes(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-save-{}", std::process::id()));
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| c.save_to(&dir.join("Tempest"), cx));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |c, _| c.dirty), "saved");
    // A change marks the show unsaved; the Save button writes the file.
    view.update(cx, |c, cx| {
        c.select_cue(CueNumber::whole(1), cx);
        c.start_editing(Field::CueLabel, cx);
    });
    cx.simulate_keystrokes("backspace x enter");
    assert!(view.read_with(cx, |c, _| c.dirty), "the title bar marks it unsaved");
    click(cx, "save", Modifiers::none());
    assert_eq!(Show::load(&dir.join("Tempest.airsplice")).unwrap().cues[0].label, "Warm opex");
    assert!(!view.read_with(cx, |c, _| c.dirty));
    // Cmd-S too.
    view.update(cx, |c, cx| c.start_editing(Field::CueLabel, cx));
    cx.simulate_keystrokes("y enter secondary-s");
    assert_eq!(Show::load(&dir.join("Tempest.airsplice")).unwrap().cues[0].label, "Warm opexy");
    // Saved: opening another show does not ask.
    cx.simulate_keystrokes("secondary-n");
    assert!(!cx.has_pending_prompt());
    assert!(view.read_with(cx, |c, _| c.show.patch.is_empty()));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn record_goes_after_the_cue_open_on_the_left(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    // Nothing played: cue 2 open, Record makes 2.5, not a cue at the top.
    click(cx, "cue 2", Modifiers::none());
    click(cx, "tile 1", Modifiers::none());
    cx.simulate_keystrokes("4 0 enter secondary-r");
    view.read_with(cx, |c, _| {
        assert_eq!(c.show.cues.iter().map(|q| q.number.to_string()).collect::<Vec<_>>(), ["1", "2", "2.5", "3"]);
        assert_eq!(c.show.cues[2].moves[&1][&Param::Intensity], 0.4);
        assert_eq!(c.cue_selected.map(|n| n.to_string()), Some("2.5".into()), "the new cue is open");
        assert_eq!(c.engine.active(), None, "nothing went on stage");
    });
    assert_eq!(dmx(&view, cx, 101), 102, "what was set is still on stage");
    // With the active cue open, the new cue takes over the stage.
    cx.simulate_keystrokes("secondary-backspace space");
    click(cx, "cue 1", Modifiers::none());
    click(cx, "tile 2", Modifiers::none());
    cx.simulate_keystrokes("9 0 enter secondary-r");
    view.read_with(cx, |c, _| {
        assert_eq!(c.engine.active().map(|n| n.to_string()), Some("1.5".into()));
        assert!(c.engine.programmer.is_empty());
    });
}

#[gpui::test]
fn a_cue_is_edited_blind_without_playing_it(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("space");
    set_time(&view, cx, 10.0);
    view.update(cx, |c, _| c.push_frame());
    let stage = view.read_with(cx, |c, _| c.output.frame().universes.clone());
    // Open cue 2 and edit it blind: the channels show its look.
    click(cx, "cue 2", Modifiers::none());
    click(cx, "blind", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.blind_cue()), Some(CueNumber::whole(2)));
    click(cx, "tile 4", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.shown_value(Param::Intensity)), Some(0.6), "cue 2's back light");
    // What is set goes into cue 2; nothing changes on stage.
    cx.simulate_keystrokes("3 0 enter");
    click(cx, "tile 11", Modifiers::none());
    click(cx, "swatch Red", Modifiers::none());
    view.read_with(cx, |c, _| {
        assert_eq!(c.show.cues[1].moves[&4][&Param::Intensity], 0.3);
        assert_eq!(c.show.cues[1].moves[&11][&Param::Red], 1.0);
        assert!(c.engine.programmer.is_empty());
        assert!(c.dirty);
        assert_eq!(c.output.frame().universes, stage, "the stage is untouched");
        assert_eq!(c.engine.active(), Some(CueNumber::whole(1)));
    });
    // Cue 3 keeps its look: it held its own values already.
    assert_eq!(view.read_with(cx, |c, _| engine::tracked(&c.show, Some(CueNumber::whole(3)))[&(4, Param::Intensity)]), 0.0);
    // Another cue opened while blind is edited blind too.
    click(cx, "cue 3", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.blind_cue()), Some(CueNumber::whole(3)));
    // Record and Update say the changes are in already.
    cx.simulate_keystrokes("secondary-r");
    assert_eq!(view.read_with(cx, |c, _| c.show.cues.len()), 3);
    // Done: back to the stage.
    cx.simulate_keystrokes("secondary-b");
    assert_eq!(view.read_with(cx, |c, _| (c.blind, c.shown_value(Param::Intensity))), (false, Some(0.5)), "wash 1 on stage in cue 1");
    // Blind needs a cue open.
    view.update(cx, |c, cx| {
        c.cue_selected = None;
        cx.notify();
    });
    cx.simulate_keystrokes("secondary-b");
    assert!(!view.read_with(cx, |c, _| c.blind));
}


#[gpui::test]
fn save_opens_one_dialog_however_often_it_is_asked(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-once-{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    // Cmd-S, the menu and the button all at once on an untitled show.
    cx.simulate_keystrokes("secondary-s");
    view.update_in(cx, |c, window, cx| c.save_show(&SaveShow, window, cx));
    click(cx, "save", Modifiers::none());
    assert!(cx.did_prompt_for_new_path());
    let chosen = dir.join("Lear");
    cx.simulate_new_path_selection(move |_| Some(chosen));
    cx.run_until_parked();
    assert!(!cx.did_prompt_for_new_path(), "one dialog, not three");
    assert_eq!(view.read_with(cx, |c, _| c.file.clone()), Some(dir.join("Lear.airsplice")));
    // Answered: Save As asks again.
    cx.simulate_keystrokes("secondary-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    std::fs::remove_dir_all(&dir).unwrap();
}
