//! Effects: started from the programmer on the selected channels, adjusted
//! with their typed rate, size and spread, stopped, cleared and recorded.

use super::*;

/// The window a tick on, at time `t`: the output has the levels then.
fn at(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, t: f64) {
    set_time(view, cx, t);
    view.update(cx, |c, cx| c.tick(cx));
    cx.run_until_parked();
}

/// The front dimmers' levels (channels 1 to 3, at 101 to 103) at time `t`.
fn fronts(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, t: f64) -> [u8; 3] {
    at(view, cx, t);
    [101, 102, 103].map(|address| dmx(view, cx, address))
}

fn effect(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, drives: Drives) -> Option<(Effect, bool)> {
    view.read_with(cx, |c, cx| c.desk.read(cx).selected_effects().into_iter().find(|(run, _)| run.drives() == drives).map(|(run, by_hand)| ((*run.effect).clone(), by_hand)))
}

/// Whether `channel`'s tile is marked as running an effect. (What the test
/// window says was drawn stays said after it is gone, so a mark going is
/// asked of what the tiles draw from.)
fn marked(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, channel: u32) -> bool {
    view.read_with(cx, |c, cx| c.desk.read(cx).effects_shown().keys().any(|(c, _)| *c == channel))
}

#[gpui::test]
fn a_preset_runs_on_the_selection_and_its_knobs_are_typed(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 1", Modifiers::none());
    click(cx, "tile 2", Modifiers::shift());
    click(cx, "tile 3", Modifiers::shift());
    cx.simulate_keystrokes("5 0 enter");
    assert_eq!(fronts(&view, cx, 0.0), [128, 128, 128]);
    assert!(cx.debug_bounds("fx 1").is_none() && cx.debug_bounds("field-EffectRate(Intensity)").is_none(), "nothing running yet");
    // A chase: one dimmer up at a time, a third of a second each.
    click(cx, "effect Chase", Modifiers::none());
    assert_eq!((fronts(&view, cx, 0.1), fronts(&view, cx, 0.4), fronts(&view, cx, 0.7)), ([255, 0, 0], [0, 255, 0], [0, 0, 255]));
    assert!(cx.debug_bounds("fx 1").is_some() && cx.debug_bounds("fx 3").is_some() && cx.debug_bounds("fx 4").is_none(), "marked on the tiles it runs on");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.set_by_hand()), 6, "three levels and an effect on three channels, by hand");
    // Rate: half as fast, from where it is (dimmer 3 has just come up, and
    // stays up twice as long).
    click(cx, "field-EffectRate(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("0 . 5 enter");
    assert_eq!(effect(&view, cx, Drives::Intensity).map(|(e, by_hand)| (e.preset, e.rate, by_hand)), Some((Preset::Chase, 0.5, true)));
    assert_eq!((fronts(&view, cx, 1.2), fronts(&view, cx, 1.5)), ([0, 0, 255], [255, 0, 0]));
    // Or as the seconds a cycle takes.
    click(cx, "field-EffectRate(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("4 s enter");
    assert_eq!(effect(&view, cx, Drives::Intensity).map(|(e, _)| e.rate), Some(0.25));
    assert_eq!(view.read_with(cx, |c, cx| c.field_text(Field::EffectRate(Drives::Intensity), cx)), "0.25");
    // What is not a rate is refused, and the field marked.
    click(cx, "field-EffectRate(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("9 9 enter");
    assert_eq!((effect(&view, cx, Drives::Intensity).map(|(e, _)| e.rate), view.read_with(cx, |c, _| c.invalid)), (Some(0.25), Some(Field::EffectRate(Drives::Intensity))));
    // Size: 20% either side of the 50% they are at.
    click(cx, "field-EffectSize(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("2 0 enter");
    let levels = fronts(&view, cx, 1.5);
    assert!((178..=179).contains(&levels[0]) && (76..=77).contains(&levels[1]) && levels[1] == levels[2], "{levels:?}");
    // Spread: none, so they all go up and down together.
    click(cx, "field-EffectSpread(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("0 enter");
    let levels = fronts(&view, cx, 1.5);
    assert!(levels[0] == levels[1] && levels[1] == levels[2], "{levels:?}");
    assert_eq!(effect(&view, cx, Drives::Intensity).map(|(e, _)| (e.size, e.spread, e.channels)), Some((0.2, 0.0, vec![1, 2, 3])));
    // Stop: the levels they were given are left.
    click(cx, "effects stop", Modifiers::none());
    assert_eq!((fronts(&view, cx, 1.6), fronts(&view, cx, 2.9)), ([128, 128, 128], [128, 128, 128]));
    assert!(!marked(&view, cx, 1) && effect(&view, cx, Drives::Intensity).is_none());
    // Clicking a running preset again stops it too, and Clear clears one
    // with everything else set by hand.
    click(cx, "effect Pulse", Modifiers::none());
    assert!(effect(&view, cx, Drives::Intensity).is_some());
    click(cx, "effect Pulse", Modifiers::none());
    assert!(effect(&view, cx, Drives::Intensity).is_none());
    click(cx, "effect Wave", Modifiers::none());
    cx.simulate_keystrokes("secondary-backspace");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.set_by_hand()), 0);
    assert_eq!((fronts(&view, cx, 3.0), fronts(&view, cx, 3.5)), ([0, 0, 0], [0, 0, 0]));
}

#[gpui::test]
fn presets_are_offered_for_what_the_selection_has(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    let offered = |cx: &mut VisualTestContext| ["effect Pulse", "effect Chase", "effect Rainbow", "effect Circle", "effect Pan sweep"].map(|preset| cx.debug_bounds(preset).is_some());
    // A dimmer: intensity alone.
    click(cx, "tile 1", Modifiers::none());
    assert_eq!(offered(cx), [true, true, false, false, false]);
    // A wash mixes color, and a moving head has pan and tilt as well.
    click(cx, "tile 11", Modifiers::none());
    assert_eq!(offered(cx), [true, true, true, false, false]);
    click(cx, "tile 21", Modifiers::none());
    assert_eq!(offered(cx), [true, true, true, true, true]);
    // With a dimmer and a wash selected a rainbow is offered, and runs on
    // the wash alone.
    click(cx, "tile 11", Modifiers::none());
    click(cx, "tile 1", Modifiers::shift());
    cx.simulate_keystrokes("f");
    click(cx, "effect Rainbow", Modifiers::none());
    assert_eq!(effect(&view, cx, Drives::Color).map(|(e, _)| e.channels), Some(vec![11]));
    assert!(cx.debug_bounds("fx 11").is_some() && marked(&view, cx, 11) && !marked(&view, cx, 1));
    // Wash 1 is red, green, blue and white from 121: red first, green a
    // third of its ten seconds on, and white out of the way.
    at(&view, cx, 0.0);
    assert_eq!([121, 122, 123, 124].map(|address| dmx(&view, cx, address)), [255, 0, 0, 0]);
    at(&view, cx, 10.0 / 3.0);
    let color = [121, 122, 123, 124].map(|address| dmx(&view, cx, address));
    assert!(color[0] < 3 && color[1] > 252 && color[2] < 3 && color[3] == 0, "{color:?}");
    // The typed color is still the fixture's own, which the rainbow runs over.
    assert_eq!(view.read_with(cx, |c, cx| c.field_text(Field::Hex, cx)), "#FFFFFF");
    // A circle moves a head's pan and tilt around where they are.
    click(cx, "tile 21", Modifiers::none());
    click(cx, "effect Circle", Modifiers::none());
    let start = view.read_with(cx, |c, cx| c.desk.read(cx).now());
    at(&view, cx, start + 1.0);
    // A quarter of its four seconds on: pan 10% up from the middle, tilt on it.
    assert_eq!((dmx(&view, cx, 141), dmx(&view, cx, 143)), (0x99, 0x80));
}

#[gpui::test]
fn a_recorded_effect_is_the_cues_and_plays_with_it(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("space");
    at(&view, cx, 10.0);
    // Cue 1 has the front dimmers at 70%. A wave on them, recorded as cue 1.5.
    click(cx, "tile 1", Modifiers::none());
    click(cx, "tile 2", Modifiers::shift());
    click(cx, "tile 3", Modifiers::shift());
    click(cx, "effect Wave", Modifiers::none());
    click(cx, "field-EffectSize(Intensity)", Modifiers::none());
    cx.simulate_keystrokes("2 0 enter");
    let before = fronts(&view, cx, 10.4);
    assert!(before[0] != before[1] && before[1] != before[2], "a wave across them: {before:?}");
    cx.simulate_keystrokes("secondary-r");
    view.read_with(cx, |c, cx| {
        let desk = c.desk.read(cx);
        assert_eq!(desk.engine.active().map(|n| n.to_string()), Some("1.5".into()));
        assert_eq!(desk.engine.set_by_hand(), 0, "the cue's now");
        let cue = desk.show.cues.iter().find(|q| Some(q.number) == desk.engine.active()).unwrap();
        assert_eq!(cue.effects.iter().map(|s| (s.effect.preset, s.effect.size, s.effect.channels.clone(), s.only.clone())).collect::<Vec<_>>(), [(Preset::Wave, 0.2, vec![1, 2, 3], vec![])]);
        let next = desk.show.cues.iter().find(|q| q.number == CueNumber::whole(2)).unwrap();
        assert_eq!(next.release[&Drives::Intensity].iter().copied().collect::<Vec<_>>(), [1, 2, 3], "cue only: cue 2 is as it was");
    });
    assert_eq!(fronts(&view, cx, 10.4), before, "the stage did not change");
    assert!(cx.debug_bounds("cue effects").is_some(), "the open cue says what it starts");
    assert!(cx.debug_bounds("fx 2").is_some());
    // It keeps moving with nothing else going on.
    let later = fronts(&view, cx, 11.0);
    assert_ne!(later, before);
    // GO: cue 2 stops it over its five seconds; the dimmers settle at 20%.
    cx.simulate_keystrokes("space");
    let (during, after) = (fronts(&view, cx, 12.0), fronts(&view, cx, 17.0));
    assert!(during[0] != during[1], "still running as it goes out: {during:?}");
    assert_eq!((after, fronts(&view, cx, 17.6)), ([51, 51, 51], [51, 51, 51]));
    assert!(!marked(&view, cx, 2));
    // BACK: it runs again.
    cx.simulate_keystrokes("shift-space");
    let (one, two) = (fronts(&view, cx, 19.2), fronts(&view, cx, 19.7));
    assert!(one != two && one[0] != one[1], "{one:?} then {two:?}");
    assert!(marked(&view, cx, 2));
}

#[gpui::test]
fn the_window_follows_a_running_effect_at_a_third_of_the_output_rate(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    click(cx, "tile 1", Modifiers::none());
    let redraws = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = redraws.clone();
    cx.update(|_, cx| cx.observe(&view, move |_, _| counted.set(counted.get() + 1)).detach());
    // Nine ticks, a 40th of a second apart; how often the window was told to redraw.
    let ticks = |cx: &mut VisualTestContext, from: f64| {
        redraws.set(0);
        for i in 1..=9 {
            // The time is set without saying the desk changed, which would
            // be a redraw of the test's own making.
            view.update(cx, |c, cx| {
                c.desk.update(cx, |d, _| d.fake_now = Some(from + i as f64 * 0.025));
                c.tick(cx);
            });
            cx.run_until_parked();
        }
        redraws.get()
    };
    // The first tick after anything settles it.
    ticks(cx, 0.0);
    assert_eq!(ticks(cx, 0.5), 0, "nothing moving: the window is left alone");
    click(cx, "effect Pulse", Modifiers::none());
    ticks(cx, 1.0);
    assert_eq!(ticks(cx, 2.0), 3, "an effect alone: every third tick");
    // The output has every one of them all the same.
    cx.simulate_keystrokes("5 0 enter");
    let levels: Vec<u8> = (1..=9).map(|i| fronts(&view, cx, 4.6 + i as f64 * 0.025)[0]).collect();
    assert!(levels.windows(2).all(|w| w[0] != w[1]), "{levels:?}");
}
