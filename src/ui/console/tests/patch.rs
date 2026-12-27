//! The patch, the output settings, and every view drawing.

use super::*;

#[gpui::test]
fn fixtures_are_patched_from_the_form(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    // Empty: the welcome offers to patch.
    click(cx, "welcome-patch-button", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.view), View::Patch);
    // Found in the library by typing.
    click(cx, "field-AddSearch", Modifiers::none());
    cx.simulate_input("rgbw");
    assert_eq!(view.read_with(cx, |c, _| c.add.found.first().map(|f| f.key.clone())).as_deref(), Some("airsplice/rgbw"));
    click(cx, "library airsplice/rgbw", Modifiers::none());
    view.update(cx, |c, cx| c.start_editing(Field::AddCount, cx));
    cx.simulate_keystrokes("backspace 4 tab");
    view.update(cx, |c, cx| c.start_editing(Field::AddChannel, cx));
    cx.simulate_keystrokes("backspace 1 1 enter");
    view.update(cx, |c, cx| c.add_fixtures(cx));
    view.read_with(cx, |c, cx| {
        let at: Vec<_> = c.desk.read(cx).show.patch.iter().map(|f| (f.channel, f.dmx().unwrap().1)).collect();
        assert_eq!(at, [(11, 1), (12, 5), (13, 9), (14, 13)]);
        assert_eq!((c.add.channel, c.add.address), (15, 17), "the form moves on");
    });
    // A clash is shown, not refused.
    view.update(cx, |c, cx| c.start_editing(Field::FixtureAddress(14), cx));
    cx.simulate_keystrokes("backspace backspace 1 0 enter");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.conflicts()), [13, 14]);
    // Beyond the universe is refused.
    view.update(cx, |c, cx| c.start_editing(Field::FixtureAddress(14), cx));
    cx.simulate_keystrokes("backspace backspace 5 1 2 enter");
    assert_eq!(view.read_with(cx, |c, cx| (c.desk.read(cx).show.fixture(14).unwrap().dmx().unwrap().1, c.invalid)), (10, Some(Field::FixtureAddress(14))));
    view.update(cx, |c, cx| c.remove_fixture(14, cx));
    assert!(view.read_with(cx, |c, cx| c.desk.read(cx).show.conflicts().is_empty()));
    // The DMX goes out for what is patched.
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).output.frame().universes.keys().copied().collect::<Vec<_>>()), [1]);
}

#[gpui::test]
fn settings_choose_where_the_output_goes(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("secondary-,");
    cx.run_until_parked();
    assert!(cx.debug_bounds("settings").is_some());
    // A tab at a time, picked on the left; it opens on DMX.
    assert!(cx.debug_bounds("field-DmxHost").is_some() && cx.debug_bounds("field-DmxInterface").is_some());
    assert_eq!(view.read_with(cx, |c, _| c.settings_tab), SettingsTab::Dmx);
    click(cx, "settings-tab-show-control", Modifiers::none());
    assert!(cx.debug_bounds("field-OscHost").is_some());
    assert_eq!(view.read_with(cx, |c, _| c.settings_tab), SettingsTab::ShowControl);
    // Closed, they open again where they were.
    click(cx, "settings-close", Modifiers::none());
    assert!(!view.read_with(cx, |c, _| c.settings_open));
    cx.simulate_keystrokes("secondary-,");
    view.read_with(cx, |c, _| assert_eq!((c.settings_open, c.settings_tab), (true, SettingsTab::ShowControl)));
    view.update(cx, |c, cx| c.set_protocol(Protocol::Sacn, cx));
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).output.frame().protocol), Some(Protocol::Sacn));
    view.update(cx, |c, cx| c.start_editing(Field::DmxHost, cx));
    cx.simulate_keystrokes("d e s k enter");
    assert_eq!(view.read_with(cx, |c, cx| (c.desk.read(cx).show.output.dmx_host.clone(), c.invalid)), (String::new(), Some(Field::DmxHost)));
    view.update(cx, |c, cx| c.start_editing(Field::DmxHost, cx));
    cx.simulate_keystrokes("1 0 . 0 . 0 . 9 enter");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).output.frame().host), "10.0.0.9");
    // The interface broadcast and multicast go out of, kept in the show.
    view.update(cx, |c, cx| c.start_editing(Field::DmxInterface, cx));
    cx.simulate_keystrokes("e n 1 enter");
    assert_eq!(view.read_with(cx, |c, cx| (c.desk.read(cx).output.frame().interface, c.desk.read(cx).show.output.dmx_interface.clone())), ("en1".into(), "en1".into()));
    view.update(cx, |c, cx| c.start_editing(Field::MscDevice, cx));
    cx.simulate_keystrokes("backspace backspace backspace 1 1 5 enter");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.output.msc_device), 127, "115 is a group, not a device");
    view.update(cx, |c, cx| c.start_editing(Field::OscPort, cx));
    cx.simulate_keystrokes("backspace backspace backspace backspace 9 0 0 0 enter");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.output.osc_port), 9000);
    cx.simulate_keystrokes("escape");
    assert!(!view.read_with(cx, |c, _| c.settings_open));
}

#[gpui::test]
fn every_view_draws(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    assert!(cx.debug_bounds("welcome-demo-button").is_some(), "the welcome on an empty show");
    with_demo(&view, cx);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        crate::show::add(&mut show, crate::show::library::PLAYER, 1, 101, 2, 1);
        show.cues.push(Cue { number: CueNumber::whole(4), label: "A very long label that will not fit in the cue list at all".into(), follow: Some(2.0), ..Cue::default() });
        c.load_show(show, cx);
        c.desk.as_mut(cx).selected = [1, 11, 21, 101].into();
        c.desk.as_mut(cx).cue_selected = Some(CueNumber::whole(4));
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

#[gpui::test]
fn the_patch_headings_fit_their_columns_on_one_line(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| {
        c.view = View::Patch;
        cx.notify();
    });
    cx.run_until_parked();
    for heading in ["CHANNEL", "TYPE", "UNIVERSE", "ADDRESS"] {
        let mut bounds = |what: &str| cx.debug_bounds(Box::leak(format!("patch-{what} {heading}").into_boxed_str())).unwrap_or_else(|| panic!("{heading} is not shown"));
        let (b, column) = (bounds("heading"), f32::from(bounds("column").size.width));
        let (w, h) = (f32::from(b.size.width), f32::from(b.size.height));
        assert!(w > 0.0 && w <= column, "{heading} is {w} wide in a column {column} wide");
        assert!(h < 20.0, "{heading} is on one line: {h} high");
    }
}

#[gpui::test]
fn the_library_scrolls_to_its_last_type(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    cx.simulate_keystrokes("secondary-2");
    let (count, last) = view.read_with(cx, |c, _| (c.add.found.len(), c.add.found.last().unwrap().key.clone()));
    assert!(count > 600, "every type, not the first 200: {count}");
    assert!(cx.debug_bounds(Box::leak(format!("library {last}").into_boxed_str())).is_none(), "only the rows in sight are made");
    view.update(cx, |c, cx| {
        c.add.scroll.scroll_to_item(count - 1, gpui::ScrollStrategy::Top);
        cx.notify();
    });
    cx.run_until_parked();
    click(cx, Box::leak(format!("library {last}").into_boxed_str()), Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.add.t.as_ref().map(|t| t.key.clone())), Some(last));
    // A search starts from its top again.
    click(cx, "field-AddSearch", Modifiers::none());
    cx.simulate_input("dimmer");
    assert!(cx.debug_bounds("library airsplice/dimmer").is_some());
}
