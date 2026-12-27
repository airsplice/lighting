//! GO, BACK, follows, the master, and recording and updating cues.

use super::*;

#[gpui::test]
fn go_and_back_run_the_cues_from_the_keyboard_and_the_go_button(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("space");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.active()), Some(CueNumber::whole(1)));
    // Cue 1 fades front 1 (address 101) to 70% over 3 s.
    set_time(&view, cx, 1.5);
    view.update(cx, |c, cx| c.desk.as_mut(cx).push_frame());
    assert_eq!(dmx(&view, cx, 101), 89, "35%, halfway through the fade");
    set_time(&view, cx, 10.0);
    view.update(cx, |c, cx| c.desk.as_mut(cx).push_frame());
    assert_eq!(dmx(&view, cx, 101), 179);
    assert_eq!(dmx(&view, cx, 1), 0, "nothing at airsplice-player's default address");
    // Its OSC went out, and the status bar says so.
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).notice.clone()), Some(("Cue 1 sent OSC /airsplice/clip/1".into(), false)));

    click(cx, "go", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.active()), Some(CueNumber::whole(2)), "the GO button");
    cx.simulate_keystrokes("shift-space");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.active()), Some(CueNumber::whole(1)), "BACK");
    // Double-clicking a cue goes to it.
    cx.run_until_parked();
    click(cx, "cue 3", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).cue_selected), Some(CueNumber::whole(3)), "one click selects");
    view.update(cx, |c, cx| c.go_to(CueNumber::whole(3), cx));
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.active()), Some(CueNumber::whole(3)));
    cx.simulate_keystrokes("space");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).notice.clone().map(|n| n.0)), Some("End of the cue list".into()));
}

#[gpui::test]
fn what_playback_did_while_the_window_was_stuck_is_taken_in_before_anything_else(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.cues[0].follow = Some(1.0);
        show.cues[1].follow = Some(1.0);
        c.load_show(show, cx);
        cx.notify();
    });
    let active = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext| view.read_with(cx, |c, cx| c.desk.read(cx).engine.active());
    cx.simulate_keystrokes("space");
    // The DMX thread's step when the follow is due, with the window not
    // ticking: the cue goes and its triggers are sent without it.
    let step = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext, at: f64| view.update(cx, |c, cx| c.desk.read(cx).playback.step(|| at, &c.desk.read(cx).output));
    // What the window's own engine would have sent had it ticked then.
    let on_the_wire = view.read_with(cx, |c, cx| {
        let mut book = c.desk.read(cx).engine.replica();
        assert_eq!(book.tick(&c.desk.read(cx).show, 1.0), Some(CueNumber::whole(2)));
        book.universes(&c.desk.read(cx).show, 1.0)
    });
    step(&view, cx, 1.0);
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).output.frame().universes), on_the_wire, "cue 2 is on the wire");
    assert_eq!(active(&view, cx), Some(CueNumber::whole(1)), "the window has not been told yet");
    // Its next tick tells it.
    set_time(&view, cx, 1.1);
    view.update(cx, |c, cx| c.tick(cx));
    assert_eq!(active(&view, cx), Some(CueNumber::whole(2)));
    let notice = view.read_with(cx, |c, cx| c.desk.read(cx).notice.clone()).unwrap();
    assert_eq!(notice.0, "Cue 2 sent OSC /airsplice/clip/2", "its OSC was sent");
    // The next follow goes too, and BACK is pressed before any tick: it is
    // back from cue 3, where the stage is, not from cue 2.
    step(&view, cx, 2.0);
    set_time(&view, cx, 2.1);
    cx.simulate_keystrokes("shift-space");
    assert_eq!(active(&view, cx), Some(CueNumber::whole(2)));
    // BACK cancelled the follow, there as here.
    step(&view, cx, 9.0);
    view.update(cx, |c, cx| c.tick(cx));
    assert_eq!(active(&view, cx), Some(CueNumber::whole(2)));
}

#[gpui::test]
fn master_and_blackout_scale_intensity_only(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| {
        c.desk.as_mut(cx).selected = [1, 21].into();
        c.set_param(Param::INTENSITY, 1.0, cx);
        c.set_param(Param::PAN, 1.0, cx);
        c.set_master(0.5, cx);
    });
    // Spot 1 is at 141: pan, pan fine, tilt, tilt fine, intensity.
    assert_eq!((dmx(&view, cx, 101), dmx(&view, cx, 141), dmx(&view, cx, 145)), (128, 255, 128));
    click(cx, "blackout", Modifiers::none());
    assert_eq!((dmx(&view, cx, 101), dmx(&view, cx, 141), dmx(&view, cx, 145)), (0, 255, 0));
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
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).selected.iter().copied().collect::<Vec<_>>()), [11, 12]);
    cx.simulate_keystrokes("f");
    click(cx, "swatch Blue", Modifiers::none());
    let manual = view.read_with(cx, |c, cx| c.desk.read(cx).engine.programmer.len());
    assert_eq!(manual, 2 * 5, "intensity and four colors on two washes");
    // Wash 1 is RGBW at address 121; full blue.
    assert_eq!((dmx(&view, cx, 121), dmx(&view, cx, 123), dmx(&view, cx, 124)), (0, 255, 0));
    cx.simulate_keystrokes("secondary-r");
    view.read_with(cx, |c, cx| {
        assert_eq!(c.desk.read(cx).engine.active(), Some(CueNumber::whole(4)), "after cue 3, the active one");
        assert!(c.desk.read(cx).engine.programmer.is_empty());
        assert_eq!(c.desk.read(cx).show.cues.last().unwrap().moves[&11][&Param::BLUE], 1.0);
        assert_eq!(c.desk.read(cx).cue_selected, Some(CueNumber::whole(4)), "the new cue is ready to name");
    });
    assert_eq!(dmx(&view, cx, 123), 255, "the stage did not change");
    // Escape deselects; Full then does nothing.
    cx.simulate_keystrokes("escape f");
    assert!(view.read_with(cx, |c, cx| c.desk.read(cx).selected.is_empty() && c.desk.read(cx).engine.programmer.is_empty()));
    // Update adds to the active cue.
    click(cx, "tile 1", Modifiers::none());
    cx.simulate_keystrokes("o secondary-u");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.cues.last().unwrap().moves[&1][&Param::INTENSITY]), 0.0);
}

#[gpui::test]
fn record_goes_after_the_cue_open_on_the_left(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    // Nothing played: cue 2 open, Record makes 2.5, not a cue at the top.
    click(cx, "cue 2", Modifiers::none());
    click(cx, "tile 1", Modifiers::none());
    cx.simulate_keystrokes("4 0 enter secondary-r");
    view.read_with(cx, |c, cx| {
        assert_eq!(c.desk.read(cx).show.cues.iter().map(|q| q.number.to_string()).collect::<Vec<_>>(), ["1", "2", "2.5", "3"]);
        assert_eq!(c.desk.read(cx).show.cues[2].moves[&1][&Param::INTENSITY], 0.4);
        assert_eq!(c.desk.read(cx).cue_selected.map(|n| n.to_string()), Some("2.5".into()), "the new cue is open");
        assert_eq!(c.desk.read(cx).engine.active(), None, "nothing went on stage");
    });
    assert_eq!(dmx(&view, cx, 101), 102, "what was set is still on stage");
    // With the active cue open, the new cue takes over the stage.
    cx.simulate_keystrokes("secondary-backspace space");
    // Once its fade is over: Record while it runs leaves it running.
    set_time(&view, cx, 1000.0);
    click(cx, "cue 1", Modifiers::none());
    click(cx, "tile 2", Modifiers::none());
    cx.simulate_keystrokes("9 0 enter secondary-r");
    view.read_with(cx, |c, cx| {
        assert_eq!(c.desk.read(cx).engine.active().map(|n| n.to_string()), Some("1.5".into()));
        assert!(c.desk.read(cx).engine.programmer.is_empty());
    });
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
    view.read_with(cx, |c, cx| {
        assert_eq!(c.desk.read(cx).show.cues[1].moves[&11][&Param::INTENSITY], 0.5);
        assert_eq!(c.desk.read(cx).engine.active(), Some(CueNumber::whole(1)), "cue 1 still plays");
        assert_eq!(c.desk.read(cx).engine.programmer.len(), 1, "what was set stays on stage");
        assert_eq!(c.desk.read(cx).notice.as_ref().map(|n| n.0.as_str()), Some("Updated cue 2. What you set stays on stage until you Clear."));
    });
    // With no cue open, Update adds to the active one.
    view.update(cx, |c, cx| {
        c.desk.as_mut(cx).cue_selected = None;
        cx.notify();
    });
    cx.simulate_keystrokes("secondary-backspace");
    click(cx, "tile 1", Modifiers::none());
    cx.simulate_keystrokes("2 0 enter secondary-u");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.cues[0].moves[&1][&Param::INTENSITY]), 0.2);
}

#[gpui::test]
fn the_stage_is_as_it_was_left_at_the_next_launch_unless_set_to_start_dark(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-stage-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let store = dir.join("working.json");
    let stage = |c: &Console, cx: &gpui::App| (c.desk.read(cx).engine.active(), c.desk.read(cx).engine.programmer.clone(), c.desk.read(cx).engine.grand_master, c.desk.read(cx).engine.blackout);
    let left = {
        let (view, cx) = console(cx, Some(store.clone()));
        view.update(cx, |c, cx| {
            c.load_show(Show::demo(), cx);
            c.changed(cx);
            c.desk.update(cx, |d, _| d.engine.go(&d.show, 0.0));
            c.desk.update(cx, |d, _| d.engine.go(&d.show, 0.0));
            c.desk.as_mut(cx).selected = [1].into();
            c.set_param(Param::INTENSITY, 0.25, cx);
            c.desk.as_mut(cx).engine.grand_master = 0.5;
            c.desk.as_mut(cx).engine.blackout = true;
            // As on quitting.
            c.keep_stage(true, cx);
            c.remembered.flush();
            assert!(c.desk.read(cx).engine.active().is_some());
            stage(c, cx)
        })
    };
    // Kept with its version; as the build before this one kept it, with
    // none, it comes back the same.
    let kept = std::fs::read_to_string(dir.join("stage.json")).unwrap();
    assert!(kept.starts_with("{\n  \"version\": 1,\n  \"remember\": true,"), "{kept}");
    {
        let (view, cx) = console(cx, Some(store.clone()));
        assert_eq!(view.read_with(cx, |c, cx| (stage(c, cx), c.desk.read(cx).notice.clone())), (left.clone(), None));
    }
    std::fs::write(dir.join("stage.json"), kept.replacen("  \"version\": 1,\n", "", 1)).unwrap();
    let (view, cx) = console(cx, Some(store.clone()));
    assert_eq!(view.read_with(cx, |c, cx| stage(c, cx)), left);
    view.read_with(cx, |c, cx| assert!(!c.desk.read(cx).engine.is_busy(0.0), "at once, with no fade"));
    // Set to start dark, in the settings.
    cx.simulate_keystrokes("secondary-,");
    click(cx, "settings-tab-startup", Modifiers::none());
    click(cx, "launch-choice", Modifiers::none());
    view.read_with(cx, |c, _| c.remembered.flush());
    assert!(!std::fs::read_to_string(dir.join("stage.json")).unwrap().contains("0.25"), "nothing of the stage is kept");
    let (view, cx) = console(cx, Some(store.clone()));
    view.read_with(cx, |c, cx| assert_eq!((stage(c, cx), c.remembered.on, c.desk.read(cx).show.cues.len() > 1), ((None, Look::new(), 1.0, false), false, true)));
    // A stage that cannot be read, or that a newer version kept, is set
    // aside whole and said so; the console starts dark, and still brings
    // the stage back next time.
    for (bad, aside) in [(r#"{"remember": true, "stage": {"grand_master": "half"#, "stage.rejected.json"), (r#"{"version": 2, "remember": true, "stage": {"blackout": true}}"#, "stage.rejected-2.json")] {
        std::fs::write(dir.join("stage.json"), bad).unwrap();
        let (view, cx) = console(cx, Some(store.clone()));
        view.read_with(cx, |c, cx| {
            assert_eq!((stage(c, cx), c.remembered.on), ((None, Look::new(), 1.0, false), true));
            let notice = c.desk.read(cx).notice.clone().expect("said nothing of a stage it did not use");
            assert!(notice.1 && notice.0.starts_with("The stage kept from last time was not opened (") && notice.0.ends_with(&format!("; it is set aside as {aside}")), "{notice:?}");
        });
        assert_eq!(std::fs::read_to_string(dir.join(aside)).unwrap(), bad);
    }
    let _ = std::fs::remove_dir_all(dir);
}

/// 2,000 dimmers over four universes, and a cue taking them all to full.
fn big_rig(view: &gpui::Entity<Console>, cx: &mut VisualTestContext) {
    view.update(cx, |c, cx| {
        let mut show = Show::default();
        for u in 0..4u16 {
            crate::show::tests::add(&mut show, "airsplice/dimmer", 500, 1 + 500 * u as u32, u + 1, 1);
        }
        let moves = (1..=2000u32).map(|ch| (ch, [(Param::INTENSITY, 1.0)].into())).collect();
        show.cues.push(Cue { number: CueNumber::whole(1), fade: 0.0, moves, ..Cue::default() });
        c.load_show(show, cx);
        cx.notify();
    });
    cx.run_until_parked();
}

#[gpui::test]
fn a_big_rig_draws_only_the_tiles_in_view_and_a_fade_0_cue_is_on_the_wire_in_one_tick(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    big_rig(&view, cx);
    let drawn = |cx: &mut VisualTestContext| (1..=2000u32).filter(|ch| cx.debug_bounds(Box::leak(format!("tile {ch}").into_boxed_str())).is_some()).collect::<Vec<_>>();
    let first = drawn(cx);
    let window = cx.update(|window, _| window.viewport_size());
    // At 96 px a tile and 82 px a row, no more than the window holds, plus a row or two of slack.
    let most = ((f32::from(window.width) / 96.).ceil() as usize + 1) * ((f32::from(window.height) / 82.).ceil() as usize + 2);
    assert!(!first.is_empty() && first.len() <= most, "{} tiles drawn, at most {most} fit", first.len());
    assert_eq!(first[0], 1);
    assert!(cx.debug_bounds("tile 2000").is_none(), "the last tile is far below");
    // One tick of the ticker's work: GO, and the levels are all in the frame.
    view.update(cx, |c, cx| c.go_next(cx));
    for u in 1..=4u16 {
        assert!(view.read_with(cx, |c, cx| c.desk.read(cx).output.frame().universes[&u][..500].iter().all(|&l| l == 255)), "universe {u}");
    }
    // Scrolling brings the far tiles in reach, and one can be clicked.
    view.update(cx, |c, cx| {
        c.live.scroll.scroll_to_item(usize::MAX >> 16, gpui::ScrollStrategy::Bottom);
        cx.notify();
    });
    cx.run_until_parked();
    let last = drawn(cx);
    // (The test window keeps the bounds of tiles drawn earlier, so only the new ones are checked.)
    assert!(last.contains(&2000), "the last tile is drawn once scrolled to");
    click(cx, "tile 2000", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).selected.iter().copied().collect::<Vec<_>>()), [2000]);
}

#[gpui::test]
fn the_window_redraws_when_the_desk_changes_and_not_while_it_is_idle(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    let redraws = std::rc::Rc::new(std::cell::Cell::new(0));
    let counted = redraws.clone();
    let _seen = cx.update(|_, app| app.observe(&view, move |_, _| counted.set(counted.get() + 1)));
    // Settle what launching and loading left to say.
    for _ in 0..3 {
        view.update(cx, |c, cx| c.tick(cx));
    }
    cx.run_until_parked();
    redraws.set(0);
    for _ in 0..5 {
        view.update(cx, |c, cx| c.tick(cx));
    }
    cx.run_until_parked();
    assert_eq!(redraws.get(), 0, "an idle desk does not redraw the window");
    // A change made on the desk alone, with no redraw asked for.
    view.update(cx, |c, cx| c.desk.as_mut(cx).set_master(0.5));
    cx.run_until_parked();
    assert!(redraws.get() > 0, "the window observes the desk");
}
