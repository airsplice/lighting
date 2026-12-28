//! Philips Hue lights: chosen from their bridge, patched, and cued.

use airsplice_fixture::Destination;
use airsplice_fixture::hue::{Color, State};

use super::*;
use crate::output::hue::{Area, Bridge, Kind, Light};

/// A console paired with a bridge that has these lights.
fn with_lights(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, lights: &[(&str, &str, Kind)]) {
    view.update(cx, |c, cx| {
        c.bridges.paired_with(Bridge { id: "b1".into(), name: "Stage".into(), host: "127.0.0.1".into(), key: "secret".into(), certificate: "00".into(), client_key: "00".into(), area: None });
        c.send_hue_bridges(cx);
        c.bridges.lights = lights.iter().map(|(id, name, kind)| ("b1".to_string(), Light { id: (*id).into(), name: (*name).into(), kind: *kind, mirek: (153, 500) })).collect();
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn hue_lights_are_picked_patched_and_lit(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    cx.simulate_keystrokes("secondary-2");
    click(cx, "field-AddSearch", Modifiers::none());
    cx.simulate_input("hue");
    click(cx, "library airsplice/hue", Modifiers::none());
    // With no bridge, the way to pair one.
    click(cx, "hue-settings", Modifiers::none());
    assert!(cx.debug_bounds("hue-pair").is_some(), "the settings, at their Hue tab");
    cx.simulate_keystrokes("escape");
    with_lights(&view, cx, &[("c", "Floor", Kind::Color), ("a", "Lamp", Kind::Ambiance), ("w", "Porch", Kind::White), ("c2", "Shelf", Kind::Color)]);
    view.update(cx, |c, cx| c.add_fixtures(cx));
    assert!(view.read_with(cx, |c, cx| c.desk.read(cx).show.patch.is_empty() && c.desk.read(cx).notice.as_ref().is_some_and(|n| n.1)), "none chosen");
    for light in ["hue b1 c", "hue b1 a", "hue b1 w"] {
        click(cx, light, Modifiers::none());
    }
    view.update(cx, |c, cx| c.add_fixtures(cx));
    let patch = view.read_with(cx, |c, cx| c.desk.read(cx).show.patch.iter().map(|f| (f.channel, f.name.clone(), f.mode.clone())).collect::<Vec<_>>());
    assert_eq!(patch, [(1, "Floor".into(), "Color".into()), (2, "Lamp".into(), "White ambiance".into()), (3, "Porch".into(), "White".into())]);
    // One patched already cannot be chosen again.
    click(cx, "hue b1 c", Modifiers::none());
    assert!(view.read_with(cx, |c, _| c.add.lights.is_empty()));
    // Lit from the programmer like any other, under the grand master.
    view.update(cx, |c, cx| {
        c.desk.as_mut(cx).selected = [1, 2, 3].into();
        c.set_rgb([1.0, 0.0, 0.0], cx);
        c.set_param(Param::INTENSITY, 1.0, cx);
        c.desk.as_mut(cx).engine.grand_master = 0.5;
    });
    let sent = view.read_with(cx, |c, cx| c.desk.read(cx).engine.render(&c.desk.read(cx).show, 0.0).hue);
    let state = |brightness, color| State { brightness, color };
    assert_eq!(sent, [
        ("b1".into(), "c".into(), state(127, Some(Color::Xy(6401, 3300)))),
        ("b1".into(), "a".into(), state(127, Some(Color::Mirek(370)))),
        ("b1".into(), "w".into(), state(127, None)),
    ]);
    view.update(cx, |c, cx| c.desk.as_mut(cx).engine.blackout = true);
    assert!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.render(&c.desk.read(cx).show, 0.0).hue.iter().all(|(_, _, s)| *s == State::default())));
    // A fixture moves on to the next light like it.
    click(cx, "hue-light 1", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.patch[0].at.clone()), Destination::Hue { bridge: "b1".into(), light: "c2".into() });
    // Its type is fixed: no editor.
    click(cx, "patch-type 1", Modifiers::none());
    assert!(view.read_with(cx, |c, _| c.editor.is_none()));
}

#[gpui::test]
fn a_show_names_its_lights_and_not_the_bridges_key(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-hue-show-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (view, cx) = console(cx, Some(dir.join("working.json")));
    with_lights(&view, cx, &[("c", "Floor", Kind::Color)]);
    let path = dir.join("show.airsplice");
    view.update(cx, |c, cx| {
        c.choose_type(crate::show::library::HUE, cx);
        c.toggle_hue_light("b1", "c", cx);
        c.add_fixtures(cx);
        c.desk.read(cx).show.save(&path).unwrap();
    });
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("at:\n      hue:\n        bridge: b1\n        light: c\n") && text.contains("hue: brightness"), "{text}");
    assert_eq!(Show::load(&path).unwrap(), view.read_with(cx, |c, cx| c.desk.read(cx).show.clone()));
    view.read_with(cx, |c, _| c.doc.flush());
    let working = std::fs::read_to_string(dir.join("working.json")).unwrap();
    assert!(!text.contains("secret") && !working.contains("secret"));
    // Forgotten, its light stays patched.
    view.update(cx, |c, cx| c.forget_hue("b1", cx));
    view.read_with(cx, |c, cx| assert_eq!((c.desk.read(cx).show.patch.len(), c.bridges.light_name("b1", "c")), (1, "Bridge not paired".into())));
    assert!(!std::fs::read_to_string(dir.join("hue.json")).unwrap().contains("secret"));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn a_bridges_address_is_typed_in_the_settings_and_is_not_the_shows(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, _| c.doc.dirty = false);
    cx.simulate_keystrokes("secondary-,");
    // On screen, or scrolled to, in the smallest window.
    cx.simulate_resize(gpui::size(px(960.), px(560.)));
    cx.run_until_parked();
    let panel = cx.debug_bounds("settings").unwrap();
    assert!(panel.bottom() <= px(560.), "{panel:?}");
    click(cx, "settings-tab-hue", Modifiers::none());
    view.update(cx, |c, cx| c.start_editing(Field::HueHost, cx));
    cx.simulate_input("bridge");
    cx.simulate_keystrokes("enter");
    assert_eq!(view.read_with(cx, |c, _| c.invalid), Some(Field::HueHost));
    view.update(cx, |c, cx| c.start_editing(Field::HueHost, cx));
    cx.simulate_input("10.0.0.5");
    cx.simulate_keystrokes("enter");
    view.read_with(cx, |c, _| assert_eq!((c.bridges.host.as_str(), c.invalid, c.doc.dirty), ("10.0.0.5", None, false)));
}

#[gpui::test]
fn how_a_bridge_is_connected_to_is_chosen_in_the_settings_and_kept_with_its_key(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-hue-area-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (view, cx) = console(cx, Some(dir.join("working.json")));
    with_lights(&view, cx, &[("c", "Floor", Kind::Color)]);
    view.update(cx, |c, cx| {
        c.bridges.areas = vec![("b1".into(), Area { id: "area-1".into(), name: "Stage".into(), channels: vec![(0, "c".into())] })];
        c.doc.dirty = false;
        cx.notify();
    });
    cx.simulate_keystrokes("secondary-,");
    let kept = || std::fs::read_to_string(dir.join("hue.json")).unwrap();
    assert!(kept().contains("\"area\": null"), "the ordinary way, until chosen otherwise");
    click(cx, "settings-tab-hue", Modifiers::none());
    click(cx, "hue-way b1 1", Modifiers::none());
    view.read_with(cx, |c, _| assert_eq!((c.bridges.paired[0].area.as_deref(), c.doc.dirty), (Some("area-1"), false), "this computer's, not the show's"));
    assert!(kept().contains("\"area\": \"area-1\""));
    click(cx, "hue-way b1 0", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.bridges.paired[0].area.clone()), None);
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn pairing_says_a_bad_address_and_pairs_with_the_bridge_at_a_good_one(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        c.bridges.host = "not an address".into();
        c.pair_hue(cx);
        assert!(c.bridges.status.as_ref().is_some_and(|s| s.1), "said why");
        // The stand-in devices pair at once with the bridge at the host typed.
        c.bridges.host = "127.0.0.1".into();
        c.pair_hue(cx);
        c.tick(cx);
        assert_eq!(c.bridges.paired.iter().map(|b| b.host.as_str()).collect::<Vec<_>>(), ["127.0.0.1"]);
        assert_eq!(c.bridges.status, Some(("Paired with Stand-in bridge".into(), false)));
    });
}
