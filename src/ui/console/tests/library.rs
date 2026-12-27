//! The fixture library, the fixture editor, and fixtures that are not
//! simple dimmers and LEDs: many-channel library types, OSC and MIDI.

use airsplice_fixture::{Address, Attribute, Destination, Protocol as Speaks};

use super::*;

/// Click an element whose selector is made at run time.
fn click_at(cx: &mut VisualTestContext, selector: String) {
    click(cx, Box::leak(selector.into_boxed_str()), Modifiers::none());
}

#[gpui::test]
fn a_library_fixture_is_patched_and_dimmed_with_the_shared_intensity(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    cx.simulate_keystrokes("secondary-2");
    click(cx, "field-AddSearch", Modifiers::none());
    cx.simulate_input("dimmer pack");
    click(cx, "library ofl/generic/4-channel-dimmer-pack", Modifiers::none());
    // Its modes: 1, 2 or 4 channels; the 4-channel one.
    click(cx, "add-mode-2", Modifiers::none());
    view.update(cx, |c, cx| c.add_fixtures(cx));
    let (key, mode, at) = view.read_with(cx, |c, _| {
        let f = &c.desk.show.patch[0];
        (f.type_key.clone(), f.mode.clone(), f.at.clone())
    });
    assert_eq!((key.as_str(), mode.as_str(), at), ("ofl/generic/4-channel-dimmer-pack", "4-channel", Destination::Dmx { universe: 1, address: 1 }));
    assert_eq!(view.read_with(cx, |c, _| c.desk.show.types.len()), 1, "its type is kept with the show");
    // One Intensity stands for its four dimmers.
    view.update(cx, |c, cx| {
        c.desk.selected = [1].into();
        cx.notify();
    });
    assert_eq!(view.read_with(cx, |c, _| c.desk.selected_params()), vec![Param::INTENSITY]);
    cx.simulate_keystrokes("secondary-1");
    cx.simulate_keystrokes("f");
    view.update(cx, |c, _| c.desk.push_frame());
    assert_eq!((1..=4).map(|a| dmx(&view, cx, a)).collect::<Vec<_>>(), [255; 4]);
    // Recorded into a cue under its controls' own names.
    cx.simulate_keystrokes("secondary-r");
    let moves = view.read_with(cx, |c, _| c.desk.show.cues[0].moves[&1].keys().map(|p| p.name()).collect::<Vec<_>>());
    assert_eq!(moves, ["Dimmer 1", "Dimmer 2", "Dimmer 3", "Dimmer 4"]);
}

#[gpui::test]
fn named_ranges_are_buttons_and_colors_reach_every_pixel(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::default();
        // A mover whose gobo wheel has named slots, and a bar of RGB pixels.
        let strobe = c.library.get("ofl/american-dj/auto-spot-150").expect("in the library");
        let bar = FixtureTypeBuilder::bar(3);
        show.add_fixtures(&strobe, &strobe.modes[0].name.clone(), 1, 1, Destination::Dmx { universe: 1, address: 1 }).unwrap();
        show.add_fixtures(&bar, "9 channels", 1, 2, Destination::Dmx { universe: 1, address: 20 }).unwrap();
        c.load_show(show);
        c.desk.selected = [1].into();
        cx.notify();
    });
    cx.run_until_parked();
    let ranged = view.read_with(cx, |c, _| c.desk.selected_params().into_iter().filter(|p| !c.desk.info(*p).ranges.is_empty()).collect::<Vec<_>>());
    assert!(!ranged.is_empty(), "the gobo wheel has named ranges");
    let range = view.read_with(cx, |c, _| c.desk.info(ranged[0]).ranges[1].clone());
    click_at(cx, format!("range {}", range.label));
    assert!(view.read_with(cx, |c, _| c.desk.shown_value(ranged[0]).is_some_and(|v| range.contains(v))), "the button sets a level inside its range");
    // The bar: the picker colors all three pixels.
    view.update(cx, |c, cx| {
        c.desk.selected = [2].into();
        c.set_rgb([1.0, 0.0, 0.5], cx);
        c.set_param(Param::INTENSITY, 1.0, cx);
    });
    assert_eq!((20..29).map(|a| dmx(&view, cx, a)).collect::<Vec<_>>(), [255, 0, 128, 255, 0, 128, 255, 0, 128]);
}

#[gpui::test]
fn a_fixture_type_made_in_the_editor_sends_osc(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-editor-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    let (view, cx) = console(cx, Some(dir.join("working.airsplice")));
    cx.simulate_keystrokes("secondary-2");
    click(cx, "library-new", Modifiers::none());
    assert!(cx.debug_bounds("fixture-editor").is_some());
    // The model's field is ready for typing.
    cx.simulate_input("Hazer");
    cx.simulate_keystrokes("enter");
    click(cx, "editor-protocol-OSC", Modifiers::none());
    click(cx, "editor-add-control", Modifiers::none());
    // The second control: what it does.
    click(cx, "control-1-attribute", Modifiers::none());
    click(cx, "attribute-Red", Modifiers::none());
    let t = view.read_with(cx, |c, _| c.editor.clone().unwrap().t);
    assert_eq!((t.model.as_str(), t.modes[0].protocol, t.modes[0].controls[1].attribute), ("Hazer", Speaks::Osc, Attribute::Red));
    assert_eq!(t.problem(), None);
    click(cx, "editor-save", Modifiers::none());
    view.read_with(cx, |c, _| c.library.flush());
    assert!(dir.join("fixtures").read_dir().unwrap().count() == 1, "kept beside the working show");
    // Chosen, ready to add over OSC.
    assert_eq!(view.read_with(cx, |c, _| c.add.t.as_ref().map(|t| t.key.clone())), Some(t.key.clone()));
    view.update(cx, |c, cx| c.add_fixtures(cx));
    let (at, sent) = view.read_with(cx, |c, _| {
        let mut e = Engine::new();
        e.programmer.insert((1, Param::named("Control 2")), 0.5);
        (c.desk.show.patch[0].at.clone(), e.render(&c.desk.show, 0.0).osc)
    });
    assert_eq!(at, Destination::Osc { host: "127.0.0.1".into(), port: 9000 });
    assert!(sent.contains(&("127.0.0.1".into(), 9000, "/control/2".into(), 0.5)), "{sent:?}");

    // Renamed in the editor, the cues keep its values.
    view.update(cx, |c, cx| {
        c.desk.selected = [1].into();
        c.set_param(Param::named("Control 2"), 0.25, cx);
    });
    cx.simulate_keystrokes("secondary-r");
    click(cx, "patch-type 1", Modifiers::none());
    view.update(cx, |c, cx| c.start_editing(Field::Editor(EditorField::ControlName(1)), cx));
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace backspace backspace backspace");
    cx.simulate_input("Haze");
    cx.simulate_keystrokes("enter");
    click(cx, "editor-save", Modifiers::none());
    let moves = view.read_with(cx, |c, _| c.desk.show.cues[0].moves[&1].clone());
    assert_eq!(moves.get(&Param::named("Haze")), Some(&0.25), "{moves:?}");
    // A problem stops a save and says why.
    click(cx, "patch-type 1", Modifiers::none());
    view.update(cx, |c, cx| c.edit(cx, |e| e.t.modes[0].controls[1].name = e.t.modes[0].controls[0].name.clone()));
    click(cx, "editor-save", Modifiers::none());
    let notice = view.read_with(cx, |c, _| c.desk.notice.clone()).unwrap();
    assert!(notice.1 && notice.0.contains("two controls are called"), "{notice:?}");
    click(cx, "editor-cancel", Modifiers::none());
    assert!(view.read_with(cx, |c, _| c.editor.is_none()));
    let _ = std::fs::remove_dir_all(dir);
}

#[gpui::test]
fn editing_a_patched_library_type_moves_its_fixtures_onto_the_copy(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("secondary-2");
    click(cx, "patch-type 11", Modifiers::none());
    cx.simulate_input("Wash");
    cx.simulate_keystrokes("enter");
    click(cx, "editor-save", Modifiers::none());
    let (keys, types) = view.read_with(cx, |c, _| (c.desk.show.patch.iter().filter(|f| (11..=14).contains(&f.channel)).map(|f| f.type_key.clone()).collect::<Vec<_>>(), c.desk.show.types.len()));
    assert!(keys.iter().all(|k| k.starts_with("own/") && *k == keys[0]), "all four washes: {keys:?}");
    assert_eq!(types, 3, "the built-in RGBW it replaced is gone from the show");
    // Their cues are untouched: same control names.
    assert_eq!(view.read_with(cx, |c, _| c.desk.show.cues[0].moves[&11][&Param::RED]), 1.0);
}

#[gpui::test]
fn removing_a_control_from_a_patched_type_leaves_cue_values_where_they_are(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("secondary-2");
    let before = view.read_with(cx, |c, _| c.desk.show.cues.iter().map(|q| q.moves.get(&11).cloned()).collect::<Vec<_>>());
    assert!(before.iter().flatten().any(|m| m.len() > 1), "the washes have several values in a cue: {before:?}");
    click(cx, "patch-type 11", Modifiers::none());
    let first = view.read_with(cx, |c, _| c.editor.as_ref().unwrap().t.modes[0].controls[0].name.clone());
    view.update(cx, |c, cx| c.editor_remove_control(0, cx));
    click(cx, "editor-save", Modifiers::none());
    let (after, controls) = view.read_with(cx, |c, _| {
        let f = c.desk.show.patch.iter().find(|f| f.channel == 11).unwrap();
        let names: Vec<String> = c.desk.show.types.iter().find(|t| t.key == f.type_key).unwrap().mode(&f.mode).unwrap().controls.iter().map(|c| c.name.clone()).collect();
        (c.desk.show.cues.iter().map(|q| q.moves.get(&11).cloned()).collect::<Vec<_>>(), names)
    });
    assert!(!controls.contains(&first), "{first} is gone from the type: {controls:?}");
    assert_eq!(after, before, "no value moved to another control");
}

#[test]
fn midi_and_color_filter_fixtures() {
    use airsplice_fixture::{Control, FixtureType, Midi, Mode};
    let midi = FixtureType {
        key: "own/midi".into(),
        manufacturer: String::new(),
        model: "Pads".into(),
        modes: vec![Mode {
            name: "MIDI".into(),
            protocol: Speaks::Midi,
            controls: vec![Control { name: "Level".into(), attribute: Attribute::Intensity, address: Address::Midi(Midi::Cc(7)), default: 0, ranges: vec![], other: Default::default() }],
            other: Default::default(),
        }],
        other: Default::default(),
    };
    let cmy = FixtureType {
        key: "own/cmy".into(),
        manufacturer: String::new(),
        model: "CMY".into(),
        modes: vec![Mode {
            name: "4".into(),
            protocol: Speaks::Dmx,
            controls: vec![
                Control::dmx("Dimmer", Attribute::Intensity, vec![1]),
                Control::dmx("Cyan", Attribute::Cyan, vec![2]),
                Control::dmx("Magenta", Attribute::Magenta, vec![3]),
                Control::dmx("Yellow", Attribute::Yellow, vec![4]),
            ],
            other: Default::default(),
        }],
        other: Default::default(),
    };
    let mut show = Show::default();
    show.add_fixtures(&midi, "MIDI", 1, 1, Destination::Midi { port: "IAC".into(), channel: 3 }).unwrap();
    show.add_fixtures(&cmy, "4", 1, 2, Destination::Dmx { universe: 1, address: 1 }).unwrap();
    let mut e = Engine::new();
    e.programmer.insert((1, Param::named("Level")), 1.0);
    let out = e.render(&show, 0.0);
    assert_eq!(out.midi, vec![("IAC".to_string(), vec![0xb2, 7, 127])]);
    e.grand_master = 0.5;
    assert_eq!(e.render(&show, 0.0).midi[0].1[2], 64, "the grand master scales a MIDI fixture's intensity too");
    assert_eq!(&out.universes[&1][..4], &[0, 0, 0, 0], "CMY filters open with nothing set");
}

/// Fixture types the tests make.
struct FixtureTypeBuilder;

impl FixtureTypeBuilder {
    /// A bar of `n` RGB pixels, no dimmer.
    fn bar(n: u16) -> airsplice_fixture::FixtureType {
        use airsplice_fixture::{Control, FixtureType, Mode};
        let controls = (0..n)
            .flat_map(|i| {
                [("Red", Attribute::Red), ("Green", Attribute::Green), ("Blue", Attribute::Blue)]
                    .into_iter()
                    .enumerate()
                    .map(move |(j, (c, a))| Control::dmx(&format!("{c} {}", i + 1), a, vec![i * 3 + j as u16 + 1]))
            })
            .collect();
        FixtureType { key: "own/bar".into(), manufacturer: String::new(), model: "Bar".into(), modes: vec![Mode { name: format!("{} channels", n * 3), protocol: Speaks::Dmx, controls, other: Default::default() }], other: Default::default() }
    }
}
