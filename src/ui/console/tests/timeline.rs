//! The timeline: a custom preset made from the programmer, its tracks and
//! points added, dragged, typed and deleted, previewed on the selection,
//! recorded into a cue and played, renamed, reverted, copied and deleted.

use gpui::{MouseButton, Pixels, Point};

use super::*;
use crate::show::custom::Value;
use crate::show::{Curve, Custom, Track};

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

/// The front dimmers selected, at 50%.
fn select_fronts(cx: &mut VisualTestContext) {
    click(cx, "tile 1", Modifiers::none());
    click(cx, "tile 2", Modifiers::shift());
    click(cx, "tile 3", Modifiers::shift());
    cx.simulate_keystrokes("5 0 enter");
}

/// Where on what was drawn as `selector` the time `x` (0 to 1) and the
/// value `v` (-1 to 1, up) are.
fn spot(cx: &mut VisualTestContext, selector: &'static str, x: f32, v: f32) -> Point<Pixels> {
    cx.run_until_parked();
    let b = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is not on screen"));
    gpui::point(b.origin.x + b.size.width * x, b.origin.y + b.size.height * ((1.0 - v) * 0.5))
}

/// Press at `from`, move to each of `to` with the button down, let go at
/// the last.
fn drag(cx: &mut VisualTestContext, from: Point<Pixels>, to: &[Point<Pixels>], modifiers: Modifiers) {
    cx.simulate_mouse_move(from, None, modifiers);
    cx.simulate_mouse_down(from, MouseButton::Left, modifiers);
    cx.run_until_parked();
    for p in to {
        cx.simulate_mouse_move(*p, Some(MouseButton::Left), modifiers);
        cx.run_until_parked();
    }
    cx.simulate_mouse_up(*to.last().unwrap_or(&from), MouseButton::Left, modifiers);
    cx.run_until_parked();
}

/// The points of `track` of the preset open in the timeline: where, the
/// value, and the curve.
fn points(view: &gpui::Entity<Console>, cx: &mut VisualTestContext, track: Track) -> Vec<(f32, f32, Curve)> {
    view.read_with(cx, |c, cx| c.timeline_preset(cx).unwrap().tracks[&track].iter().map(|p| (p.at, p.value.level(), p.curve)).collect())
}

/// A sine on intensity, a cycle a second, 20% either way, in the show as
/// the preset "Breathe". Its id.
fn breathe(view: &gpui::Entity<Console>, cx: &mut VisualTestContext) -> u32 {
    let id = view.update(cx, |c, cx| {
        let tracks = Custom::from_builtin(Preset::Pulse, 1).unwrap();
        let id = c.desk.as_mut(cx).add_preset(Custom { rate: 1.0, size: 0.2, tracks, ..Custom::new(0, "Breathe") });
        cx.notify();
        id
    });
    cx.run_until_parked();
    id
}

#[gpui::test]
fn a_preset_is_made_from_the_programmer_and_drawn_on_the_timeline(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    select_fronts(cx);
    assert!(cx.debug_bounds("timeline-ruler").is_none(), "no timeline until a preset is opened");
    click(cx, "effect new", Modifiers::none());
    view.read_with(cx, |c, cx| {
        let presets = &c.desk.read(cx).show.presets;
        assert_eq!(presets.iter().map(|p| (p.id, p.name.as_str(), p.tracks.len())).collect::<Vec<_>>(), [(1, "Preset", 0)]);
        assert!(c.timeline.preset == Some(1) && c.doc.dirty, "open in the timeline, and the show changed");
    });
    assert!(cx.debug_bounds("timeline-ruler").is_some() && cx.debug_bounds("effect Preset").is_some() && cx.debug_bounds("edit Preset").is_some());
    // A track, and a click on its row: a point there, at what the curve
    // is there (nothing yet), kept to a sixteenth of the cycle.
    click(cx, "timeline-add-Intensity", Modifiers::none());
    let here = spot(cx, "timeline-row-Intensity", 0.26, 0.4);
    drag(cx, here, &[], Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity), [(0.25, 0.0, Curve::Smooth)]);
    assert_eq!(view.read_with(cx, |c, _| c.timeline.selected), Some((Track::Intensity, 0)));
    // Dragged up: its value. A press on a row and a drag is a point made
    // and moved in one go: this one from the top (where the curve now is)
    // to the bottom.
    let (from, to) = (spot(cx, "timeline-row-Intensity", 0.25, 0.0), spot(cx, "timeline-row-Intensity", 0.25, 1.0));
    drag(cx, from, &[to], Modifiers::none());
    let (from, to) = (spot(cx, "timeline-row-Intensity", 0.74, 1.0), spot(cx, "timeline-row-Intensity", 0.74, -1.0));
    drag(cx, from, &[to], Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity), [(0.25, 1.0, Curve::Smooth), (0.75, -1.0, Curve::Smooth)]);
    // Sideways is its time, to a sixteenth, and its value goes to a
    // twentieth; with Shift both go by small steps.
    let (from, to) = (spot(cx, "timeline-row-Intensity", 0.75, -1.0), spot(cx, "timeline-row-Intensity", 0.83, -0.87));
    drag(cx, from, &[to], Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity)[1], (0.8125, -0.85, Curve::Smooth));
    let (from, to) = (spot(cx, "timeline-row-Intensity", 0.8125, -0.85), spot(cx, "timeline-row-Intensity", 0.8325, -0.73));
    drag(cx, from, &[to], Modifiers::shift());
    let fine = points(&view, cx, Track::Intensity)[1];
    assert!(near(Some(fine.0), 0.83) && near(Some(fine.1), -0.73) && fine.0 != 0.8125, "{fine:?}");
    // It cannot pass the point before it, however far it is dragged.
    let (from, to) = (spot(cx, "timeline-row-Intensity", fine.0, fine.1), spot(cx, "timeline-row-Intensity", 0.05, -1.0));
    drag(cx, from, &[to], Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity)[1], (0.25, -1.0, Curve::Smooth));
    // Its numbers are typed: where it is, and its value.
    click(cx, "field-PointAt", Modifiers::none());
    cx.simulate_keystrokes("0 . 7 5 enter");
    click(cx, "field-PointValue", Modifiers::none());
    cx.simulate_keystrokes("- 0 . 5 enter");
    assert_eq!(points(&view, cx, Track::Intensity)[1], (0.75, -0.5, Curve::Smooth));
    // Before its neighbour is refused, and the field marked.
    click(cx, "field-PointAt", Modifiers::none());
    cx.simulate_keystrokes("0 . 1 enter");
    assert_eq!((points(&view, cx, Track::Intensity)[1].0, view.read_with(cx, |c, _| c.invalid)), (0.75, Some(Field::PointAt)));
    // How it gets to the next.
    click(cx, "curve Step", Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity)[1].2, Curve::Step);
    // A third, and Delete takes the selected one off; so does its button.
    let here = spot(cx, "timeline-row-Intensity", 0.5, 0.0);
    drag(cx, here, &[], Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity).len(), 3);
    assert_eq!(view.read_with(cx, |c, _| c.timeline.selected), Some((Track::Intensity, 1)));
    cx.simulate_keystrokes("backspace");
    assert_eq!(points(&view, cx, Track::Intensity), [(0.25, 1.0, Curve::Smooth), (0.75, -0.5, Curve::Step)]);
    let last = spot(cx, "timeline-row-Intensity", 0.75, -0.5);
    drag(cx, last, &[], Modifiers::none());
    assert_eq!((points(&view, cx, Track::Intensity).len(), view.read_with(cx, |c, _| c.timeline.selected)), (2, Some((Track::Intensity, 1))), "a press on a point selects it, and adds none");
    click(cx, "timeline-point-remove", Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity), [(0.25, 1.0, Curve::Smooth)]);
    // A color track: its point is a color, typed as hex, moved in time alone.
    click(cx, "timeline-add-Color", Modifiers::none());
    let here = spot(cx, "timeline-row-Color", 0.5, 0.0);
    drag(cx, here, &[], Modifiers::none());
    click(cx, "field-PointColor", Modifiers::none());
    cx.simulate_keystrokes("f f 8 0 0 0 enter");
    let (from, to) = (spot(cx, "timeline-row-Color", 0.5, 0.0), spot(cx, "timeline-row-Color", 0.62, 0.9));
    drag(cx, from, &[to], Modifiers::none());
    view.read_with(cx, |c, cx| {
        let color = &c.timeline_preset(cx).unwrap().tracks[&Track::Color];
        assert_eq!(color.iter().map(|p| (p.at, color::to_hex(p.value.parts()))).collect::<Vec<_>>(), [(0.625, "#FF8000".to_string())]);
        assert!(matches!(color[0].value, Value::Color(_)));
    });
    // A track is taken off with its points, and can be added again.
    click(cx, "timeline-remove-Color", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.timeline_preset(cx).unwrap().tracks.keys().copied().collect::<Vec<_>>()), [Track::Intensity]);
    // The preset's own fields: its name, and what it starts with.
    click(cx, "field-PresetName", Modifiers::none());
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace backspace l i f t enter");
    click(cx, "field-PresetRate", Modifiers::none());
    cx.simulate_keystrokes("4 s enter");
    click(cx, "field-PresetSize", Modifiers::none());
    cx.simulate_keystrokes("3 0 enter");
    view.read_with(cx, |c, cx| {
        let preset = c.timeline_preset(cx).unwrap();
        assert_eq!((preset.name.as_str(), preset.rate, preset.size, preset.spread), ("lift", 0.25, 0.3, 0.0));
    });
    // A name another preset has, built-in or not, is refused.
    click(cx, "field-PresetName", Modifiers::none());
    cx.simulate_keystrokes("backspace backspace backspace backspace w a v e enter");
    assert_eq!(view.read_with(cx, |c, cx| (c.timeline_preset(cx).unwrap().name.clone(), c.invalid)), ("lift".to_string(), Some(Field::PresetName)));
    // Folded to its heading and open again, and its top edge dragged.
    click(cx, "timeline-toggle", Modifiers::none());
    assert!(view.read_with(cx, |c, _| c.timeline.folded));
    click(cx, "timeline-toggle", Modifiers::none());
    let edge = cx.debug_bounds("timeline-edge").unwrap().center();
    drag(cx, edge, &[edge + gpui::point(px(0.), px(-60.))], Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.timeline.height), crate::ui::console::timeline::HEIGHT + 60.0);
    // Closed, it is still in the show, and opens again from the programmer.
    click(cx, "timeline-close", Modifiers::none());
    assert!(view.read_with(cx, |c, cx| c.timeline.preset.is_none() && c.desk.read(cx).show.presets.len() == 1));
    click(cx, "edit lift", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.timeline.preset), Some(1));
}

#[gpui::test]
fn a_custom_preset_runs_from_its_button_and_the_timeline_previews_it(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    let id = breathe(&view, cx);
    select_fronts(cx);
    assert_eq!(fronts(&view, cx, 0.0), [128, 128, 128]);
    // Its button starts it on the selection, at the rate and size it has.
    click(cx, "effect Breathe", Modifiers::none());
    let (top, bottom) = (fronts(&view, cx, 0.25), fronts(&view, cx, 0.75));
    assert!((178..=179).contains(&top[0]) && (76..=77).contains(&bottom[0]) && top[0] == top[2], "{top:?} and {bottom:?}");
    view.read_with(cx, |c, cx| {
        let running = c.desk.read(cx).selected_effects();
        assert_eq!(running.iter().map(|(run, by_hand)| (run.effect.preset, run.effect.rate, run.effect.size, run.effect.channels.clone(), *by_hand)).collect::<Vec<_>>(), [(Preset::Custom(id, Drives::Intensity), 1.0, 0.2, vec![1, 2, 3], true)]);
    });
    assert!(cx.debug_bounds("fx 2").is_some() && cx.debug_bounds("field-EffectRate(Intensity)").is_some(), "marked and tuned as any effect is");
    // And again stops it.
    click(cx, "effect Breathe", Modifiers::none());
    assert_eq!((fronts(&view, cx, 1.25), view.read_with(cx, |c, cx| c.desk.read(cx).engine.effects.len())), ([128, 128, 128], 0));
    // Play in the timeline runs it on the selection, from the start of
    // its cycle, and the playhead keeps step.
    click(cx, "edit Breathe", Modifiers::none());
    set_time(&view, cx, 10.0);
    click(cx, "timeline-play", Modifiers::none());
    let top = fronts(&view, cx, 10.25);
    assert!((178..=179).contains(&top[1]), "{top:?}");
    assert!(view.read_with(cx, |c, cx| c.preview_running(cx) && near(c.playhead(cx), 0.25)));
    // Drawn while it plays, it changes on stage at once: the top half as high.
    let (from, to) = (spot(cx, "timeline-row-Intensity", 0.25, 1.0), spot(cx, "timeline-row-Intensity", 0.25, 0.5));
    drag(cx, from, &[to], Modifiers::none());
    let top = fronts(&view, cx, 11.25);
    assert!((153..=154).contains(&top[1]), "{top:?}");
    click(cx, "timeline-revert", Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity)[0], (0.25, 1.0, Curve::Smooth), "Revert: as it was when it was opened");
    // Stop takes it off.
    click(cx, "timeline-play", Modifiers::none());
    assert_eq!(fronts(&view, cx, 11.25), [128, 128, 128]);
    assert!(view.read_with(cx, |c, cx| !c.preview_running(cx) && c.playhead(cx).is_none() && c.desk.read(cx).engine.effects.is_empty()));
    // A press on the ruler holds it at that moment of the cycle, for as
    // long as it is looked at.
    let quarter = spot(cx, "timeline-ruler", 0.25, 0.0);
    drag(cx, quarter, &[], Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| (c.timeline.clock, c.playhead(cx))), (Clock::Held(0.25), Some(0.25)));
    let (one, two) = (fronts(&view, cx, 12.0), fronts(&view, cx, 12.6));
    assert!(one == two && (178..=179).contains(&one[0]), "{one:?} then {two:?}");
    // Dragged along, it follows; Play runs on from where it was put.
    let three_quarters = spot(cx, "timeline-ruler", 0.75, 0.0);
    drag(cx, quarter, &[three_quarters], Modifiers::none());
    let held = fronts(&view, cx, 13.0);
    assert!((76..=77).contains(&held[0]), "{held:?}");
    set_time(&view, cx, 20.0);
    click(cx, "timeline-play", Modifiers::none());
    let (bottom, top) = (fronts(&view, cx, 20.0), fronts(&view, cx, 20.5));
    assert!((76..=77).contains(&bottom[0]) && (178..=179).contains(&top[0]), "{bottom:?} then {top:?}");
    // Scrubbed while it runs, it runs on when the ruler is let go.
    drag(cx, quarter, &[], Modifiers::none());
    assert!(view.read_with(cx, |c, cx| c.preview_running(cx)));
    click(cx, "timeline-play", Modifiers::none());
    assert!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.effects.is_empty()));
    // With nothing selected that can run it, Play says so.
    cx.simulate_keystrokes("escape");
    click(cx, "timeline-play", Modifiers::none());
    assert!(view.read_with(cx, |c, cx| !c.preview_running(cx) && c.desk.read(cx).notice.as_ref().is_some_and(|(text, _)| text.starts_with("Select fixtures"))));
}

#[gpui::test]
fn a_recorded_custom_preset_is_the_cues_by_its_id(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    let id = breathe(&view, cx);
    cx.simulate_keystrokes("space");
    at(&view, cx, 10.0);
    // Cue 1 has the front dimmers at 70%. The preset on them, recorded as cue 1.5.
    click(cx, "tile 1", Modifiers::none());
    click(cx, "tile 2", Modifiers::shift());
    click(cx, "tile 3", Modifiers::shift());
    click(cx, "effect Breathe", Modifiers::none());
    cx.simulate_keystrokes("secondary-r");
    view.read_with(cx, |c, cx| {
        let desk = c.desk.read(cx);
        assert_eq!((desk.engine.active().map(|n| n.to_string()), desk.engine.set_by_hand()), (Some("1.5".into()), 0));
        let cue = desk.show.cues.iter().find(|q| Some(q.number) == desk.engine.active()).unwrap();
        assert_eq!(cue.effects.iter().map(|s| (s.effect.preset, s.effect.channels.clone())).collect::<Vec<_>>(), [(Preset::Custom(id, Drives::Intensity), vec![1, 2, 3])]);
    });
    assert!(cx.debug_bounds("cue effects").is_some());
    // The cue runs it: 20% either side of the 70% they are at.
    let (top, bottom) = (fronts(&view, cx, 10.25), fronts(&view, cx, 10.75));
    assert!(top[0] >= 229 && (127..=128).contains(&bottom[0]), "{top:?} and {bottom:?}");
    // Play and Stop in the timeline: the preview goes over the cue's, and
    // only the preview comes off.
    click(cx, "edit Breathe", Modifiers::none());
    click(cx, "timeline-play", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.effects.len()), 3);
    click(cx, "timeline-play", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.effects.len()), 0);
    let (top, bottom) = (fronts(&view, cx, 11.25), fronts(&view, cx, 11.75));
    assert!(top[0] >= 229 && (127..=128).contains(&bottom[0]), "the cue's runs on: {top:?} and {bottom:?}");
    // Renamed, the cue still runs it, and says its new name.
    click(cx, "field-PresetName", Modifiers::none());
    cx.simulate_keystrokes("space 2 enter");
    view.read_with(cx, |c, cx| {
        let show = &c.desk.read(cx).show;
        assert_eq!((show.presets[0].name.as_str(), show.preset_label(show.cues[1].effects[0].effect.preset)), ("Breathe 2", "Breathe 2".to_string()));
    });
    let top = fronts(&view, cx, 12.25);
    assert!(top[0] >= 229, "{top:?}");
    // GO: cue 2 stops it over its five seconds. BACK: it runs again.
    cx.simulate_keystrokes("space");
    assert_eq!((fronts(&view, cx, 20.0), fronts(&view, cx, 20.25)), ([51, 51, 51], [51, 51, 51]));
    cx.simulate_keystrokes("shift-space");
    let (one, two) = (fronts(&view, cx, 22.5), fronts(&view, cx, 23.0));
    assert!(one[0] > two[0] + 60, "{one:?} then {two:?}");
    // Deleting it asks first, since a cue starts it; then it is out of
    // the show and the cue, and the stage is still.
    click(cx, "timeline-delete", Modifiers::none());
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.presets.len()), 1);
    click(cx, "timeline-delete", Modifiers::none());
    cx.simulate_prompt_answer("Delete");
    cx.run_until_parked();
    view.read_with(cx, |c, cx| {
        let show = &c.desk.read(cx).show;
        assert!(show.presets.is_empty() && show.cues[1].effects.is_empty() && c.timeline.preset.is_none());
    });
    assert_eq!(fronts(&view, cx, 30.25), fronts(&view, cx, 30.75));
}

#[gpui::test]
fn a_built_in_preset_is_copied_into_a_custom_one_that_does_the_same(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    select_fronts(cx);
    let times = [0.05, 0.2, 0.4, 0.55, 0.7, 0.95, 1.3, 1.85];
    for (built_in, copy, copy_button) in [("effect Chase", "effect Chase copy", "copy Chase"), ("effect Wave", "effect Wave copy", "copy Wave"), ("effect Pulse", "effect Pulse copy", "copy Pulse")] {
        set_time(&view, cx, 0.0);
        click(cx, built_in, Modifiers::none());
        let was = times.map(|t| fronts(&view, cx, t));
        // The copy is drawn from the one running, with its rate, size and
        // spread, and opens in the timeline.
        click(cx, copy_button, Modifiers::none());
        assert!(view.read_with(cx, |c, cx| c.timeline_preset(cx).is_some_and(|p| copy.ends_with(&p.name))), "{copy} is open");
        click(cx, "effects stop", Modifiers::none());
        set_time(&view, cx, 100.0);
        click(cx, copy, Modifiers::none());
        let now = times.map(|t| fronts(&view, cx, 100.0 + t));
        for (a, b) in was.iter().flatten().zip(now.iter().flatten()) {
            assert!(a.abs_diff(*b) <= 1, "{built_in}: {was:?} and its copy {now:?}");
        }
        assert!(was.windows(2).any(|w| w[0] != w[1]), "it moves: {was:?}");
        click(cx, "effects stop", Modifiers::none());
    }
    // A circle: pan and tilt, on a moving head (pan at 141, tilt at 143).
    // The timeline is across the window, so the programmer is shorter
    // while it is open: closed, and then folded, to reach what is low in it.
    click(cx, "timeline-close", Modifiers::none());
    click(cx, "tile 21", Modifiers::none());
    set_time(&view, cx, 200.0);
    click(cx, "effect Circle", Modifiers::none());
    let head = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext, t: f64| {
        at(view, cx, t);
        [141, 143].map(|address| dmx(view, cx, address))
    };
    let was = [0.5, 1.0, 1.7, 2.9, 3.6].map(|t| head(&view, cx, 200.0 + t));
    click(cx, "copy Circle", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.timeline_preset(cx).unwrap().tracks.keys().copied().collect::<Vec<_>>()), [Track::Pan, Track::Tilt]);
    click(cx, "timeline-toggle", Modifiers::none());
    click(cx, "effects stop", Modifiers::none());
    set_time(&view, cx, 300.0);
    click(cx, "effect Circle copy", Modifiers::none());
    let now = [0.5, 1.0, 1.7, 2.9, 3.6].map(|t| head(&view, cx, 300.0 + t));
    for (a, b) in was.iter().flatten().zip(now.iter().flatten()) {
        assert!(a.abs_diff(*b) <= 1, "{was:?} and its copy {now:?}");
    }
    // The timeline's Duplicate copies the one open, under a name of its own.
    click(cx, "timeline-duplicate", Modifiers::none());
    click(cx, "timeline-close", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.presets.iter().map(|p| p.name.clone()).collect::<Vec<_>>()), ["Chase copy", "Wave copy", "Pulse copy", "Circle copy", "Circle copy copy"]);
    // Random and the color wheel cannot be drawn as points: no copy is offered.
    click(cx, "effects stop", Modifiers::none());
    click(cx, "tile 11", Modifiers::none());
    click(cx, "effect Rainbow", Modifiers::none());
    click(cx, "effect Flicker", Modifiers::none());
    assert!(cx.debug_bounds("copy Rainbow").is_none() && cx.debug_bounds("copy Flicker").is_none());
}

#[gpui::test]
fn a_preset_with_tracks_for_several_things_takes_each_on_a_fixture(cx: &mut gpui::TestAppContext) {
    use crate::show::custom::Point as Dot;
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    // Intensity and pan: on a moving head both, on a dimmer intensity alone.
    let id = view.update(cx, |c, cx| {
        let tracks = [(Track::Intensity, vec![Dot::level(0.0, 0.5, Curve::Smooth)]), (Track::Pan, Custom::from_builtin(Preset::PanSweep, 1).unwrap().remove(&Track::Pan).unwrap())];
        let id = c.desk.as_mut(cx).add_preset(Custom { rate: 1.0, size: 0.2, tracks: tracks.into(), ..Custom::new(0, "Nod") });
        cx.notify();
        id
    });
    click(cx, "tile 21", Modifiers::none());
    click(cx, "tile 1", Modifiers::shift());
    click(cx, "effect Nod", Modifiers::none());
    let slots = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext| view.read_with(cx, |c, cx| c.desk.read(cx).engine.effects.iter().map(|(slot, run)| (*slot, run.as_ref().map(|r| (r.effect.preset, r.effect.channels.clone())))).collect::<Vec<_>>());
    assert_eq!(
        slots(&view, cx),
        [
            ((1, Drives::Intensity), Some((Preset::Custom(id, Drives::Intensity), vec![1, 21]))),
            ((21, Drives::Intensity), Some((Preset::Custom(id, Drives::Intensity), vec![1, 21]))),
            ((21, Drives::Position), Some((Preset::Custom(id, Drives::Position), vec![21]))),
        ]
    );
    // The head's pan (at 141) is at its top a quarter of a second in: 20% up from the middle.
    at(&view, cx, 0.25);
    assert_eq!(dmx(&view, cx, 141), 0xb3);
    // Each is tuned by itself, as the effect on that thing.
    assert!(cx.debug_bounds("field-EffectRate(Intensity)").is_some() && cx.debug_bounds("field-EffectRate(Position)").is_some());
    // Its button again stops all of it.
    click(cx, "effect Nod", Modifiers::none());
    assert_eq!(slots(&view, cx), []);
}

#[gpui::test]
fn a_cue_that_starts_a_preset_the_show_does_not_have_does_nothing_and_says_so(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.cues[0].effects = vec![show::Started { effect: Effect::new(Preset::Custom(7, Drives::Intensity), vec![1, 2, 3]), only: Vec::new() }];
        c.load_show(show, cx);
        cx.notify();
    });
    cx.run_until_parked();
    let notice = view.read_with(cx, |c, cx| c.desk.read(cx).notice.clone());
    assert_eq!(notice, Some(("In cue 1: it starts custom preset 7, which is not in the show: that effect does nothing".into(), true)));
    // The cue plays, and its look is as it would be without the effect.
    cx.simulate_keystrokes("space");
    assert_eq!((fronts(&view, cx, 10.25), fronts(&view, cx, 10.75)), ([179, 179, 179], [179, 179, 179]));
}

/// The wheel turned at `at`, by `delta`, with `modifiers` held.
fn wheel(cx: &mut VisualTestContext, at: Point<Pixels>, delta: gpui::ScrollDelta, modifiers: Modifiers) {
    cx.simulate_mouse_move(at, None, modifiers);
    cx.simulate_event(gpui::ScrollWheelEvent { position: at, delta, modifiers, touch_phase: gpui::TouchPhase::Moved });
    cx.run_until_parked();
}

#[gpui::test]
fn the_timeline_zooms_into_the_cycle_and_moves_along_it(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    breathe(&view, cx);
    select_fronts(cx);
    click(cx, "edit Breathe", Modifiers::none());
    let view_of = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext| view.read_with(cx, |c, _| (c.timeline.zoom, c.timeline.scroll));
    let centre = |cx: &mut VisualTestContext, selector: &'static str| {
        cx.run_until_parked();
        f32::from(cx.debug_bounds(selector).unwrap().center().x)
    };
    let row = cx.debug_bounds("timeline-row-Intensity").unwrap();
    let (left, wide) = (f32::from(row.origin.x), f32::from(row.size.width));
    let names = cx.debug_bounds("timeline-name-Intensity").unwrap();
    // The whole cycle fits: the points are a quarter and three quarters along.
    assert_eq!(view_of(&view, cx), (1.0, 0.0));
    assert!((centre(cx, "timeline-point-Intensity-0") - (left + wide * 0.25)).abs() < 1.0 && (centre(cx, "timeline-point-Intensity-1") - (left + wide * 0.75)).abs() < 1.0);
    // The wheel with Control zooms about the pointer: the point under it stays put.
    let first = spot(cx, "timeline-row-Intensity", 0.25, 1.0);
    wheel(cx, first, gpui::ScrollDelta::Lines(gpui::point(0., 4.)), Modifiers::control());
    let (zoom, scroll) = view_of(&view, cx);
    assert!(zoom > 2.7 && zoom < 2.8 && scroll > 0.15, "{zoom} from {scroll}");
    assert!((centre(cx, "timeline-point-Intensity-0") - f32::from(first.x)).abs() < 1.0);
    assert_eq!(cx.debug_bounds("timeline-name-Intensity").unwrap(), names, "the names stay where they are");
    // Fit: the whole cycle again. The buttons double and halve it about the middle.
    click(cx, "timeline-fit", Modifiers::none());
    assert_eq!(view_of(&view, cx), (1.0, 0.0));
    click(cx, "timeline-zoom-in", Modifiers::none());
    click(cx, "timeline-zoom-in", Modifiers::none());
    assert_eq!(view_of(&view, cx), (4.0, 0.375));
    // A sideways scroll moves along the cycle: the row's width is a quarter of it.
    let middle = spot(cx, "timeline-row-Intensity", 0.5, 0.0);
    wheel(cx, middle, gpui::ScrollDelta::Pixels(gpui::point(px(-wide), px(0.))), Modifiers::none());
    assert_eq!(view_of(&view, cx), (4.0, 0.625));
    // The second point, three quarters through, is drawn in the middle,
    // and a press there takes hold of it and adds none.
    assert!((centre(cx, "timeline-point-Intensity-1") - (left + wide * 0.5)).abs() < 1.0);
    let second = spot(cx, "timeline-row-Intensity", 0.5, -1.0);
    drag(cx, second, &[], Modifiers::none());
    assert_eq!((view.read_with(cx, |c, _| c.timeline.selected), points(&view, cx, Track::Intensity).len()), (Some((Track::Intensity, 1)), 2));
    // Dragged 13% of the row's width, it moves a quarter of that through
    // the cycle, and keeps to the ruler's ticks, which are sixty-fourths now.
    let to = spot(cx, "timeline-row-Intensity", 0.63, -1.0);
    drag(cx, second, &[to], Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity)[1], (0.78125, -1.0, Curve::Smooth));
    // A click on the row adds a point at the moment drawn there, and a
    // press on the ruler holds the preview at the moment drawn there.
    let here = spot(cx, "timeline-row-Intensity", 0.9, 0.0);
    drag(cx, here, &[], Modifiers::none());
    assert_eq!(points(&view, cx, Track::Intensity)[2].0, 0.84375);
    cx.simulate_keystrokes("backspace");
    let here = spot(cx, "timeline-ruler", 0.5, 0.0);
    drag(cx, here, &[], Modifiers::none());
    assert_eq!(view.read_with(cx, |c, _| c.timeline.clock), Clock::Held(0.75));
    // Shift and the wheel moves along it too, and never past its ends.
    wheel(cx, middle, gpui::ScrollDelta::Pixels(gpui::point(px(0.), px(wide * 0.4))), Modifiers::shift());
    let (_, scroll) = view_of(&view, cx);
    assert!((scroll - 0.525).abs() < 0.001, "{scroll}");
    wheel(cx, middle, gpui::ScrollDelta::Pixels(gpui::point(px(-wide * 9.0), px(0.))), Modifiers::none());
    assert_eq!(view_of(&view, cx), (4.0, 0.75));
    // As far in as it goes, and out again; the names have not moved.
    for _ in 0..4 {
        click(cx, "timeline-zoom-in", Modifiers::none());
    }
    assert_eq!(view_of(&view, cx).0, crate::ui::console::timeline::MAX_ZOOM);
    assert_eq!(cx.debug_bounds("timeline-name-Intensity").unwrap(), names);
    click(cx, "timeline-zoom-out", Modifiers::none());
    assert_eq!(view_of(&view, cx).0, 8.0);
    // Opened again, a preset fits.
    click(cx, "timeline-close", Modifiers::none());
    click(cx, "edit Breathe", Modifiers::none());
    assert_eq!(view_of(&view, cx), (1.0, 0.0));
}

#[gpui::test]
fn a_color_points_color_is_picked(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    // Wash 1 (red, green, blue and white from 121) at full, running a new
    // preset with one color point: white, until it is given a color.
    click(cx, "tile 11", Modifiers::none());
    cx.simulate_keystrokes("f");
    click(cx, "effect new", Modifiers::none());
    click(cx, "timeline-add-Color", Modifiers::none());
    let here = spot(cx, "timeline-row-Color", 0.5, 0.0);
    drag(cx, here, &[], Modifiers::none());
    click(cx, "effect Preset", Modifiers::none());
    let wash = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext| {
        at(view, cx, 1.0);
        [121, 122, 123].map(|address| dmx(view, cx, address))
    };
    let color = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext| view.read_with(cx, |c, cx| color::to_hex(c.timeline_point(cx).unwrap().2.value.parts()));
    let edits = |view: &gpui::Entity<Console>, cx: &mut VisualTestContext| view.read_with(cx, |c, _| c.doc.edits);
    assert_eq!((wash(&view, cx), color(&view, cx)), ([255, 255, 255], "#FFFFFF".to_string()));
    // Its swatch opens the picker.
    click(cx, "point-swatch", Modifiers::none());
    assert!(view.read_with(cx, |c, _| c.timeline.picker) && cx.debug_bounds("picker-square").is_some());
    // The hue strip: a third along is green, and dragged on to two thirds,
    // blue. The stage follows, and the drag is one change to the show.
    let strip = cx.debug_bounds("picker-hue").unwrap();
    let along = |b: gpui::Bounds<Pixels>, x: f32, y: f32| gpui::point(b.origin.x + b.size.width * x, b.origin.y + b.size.height * y);
    let before = edits(&view, cx);
    cx.simulate_mouse_move(along(strip, 1.0 / 3.0, 0.5), None, Modifiers::none());
    cx.simulate_mouse_down(along(strip, 1.0 / 3.0, 0.5), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!((wash(&view, cx), edits(&view, cx)), ([0, 255, 0], before), "on stage at once, and not yet a change to keep");
    cx.simulate_mouse_move(along(strip, 0.5, 0.5), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_move(along(strip, 2.0 / 3.0, 0.5), Some(MouseButton::Left), Modifiers::none());
    cx.simulate_mouse_up(along(strip, 2.0 / 3.0, 0.5), MouseButton::Left, Modifiers::none());
    cx.run_until_parked();
    assert_eq!((wash(&view, cx), color(&view, cx), edits(&view, cx)), ([0, 0, 255], "#0000FF".to_string(), before + 1));
    // The square: half the saturation, at full brightness.
    let square = cx.debug_bounds("picker-square").unwrap();
    drag(cx, along(square, 0.9, 0.6), &[along(square, 0.5, 0.0)], Modifiers::none());
    assert_eq!((color(&view, cx), edits(&view, cx)), ("#8080FF".to_string(), before + 2));
    let now = wash(&view, cx);
    assert!((127..=128).contains(&now[0]) && now[2] == 255, "{now:?}");
    // To black and back: the hue it had is kept.
    drag(cx, along(square, 0.5, 0.0), &[along(square, 0.5, 1.0)], Modifiers::none());
    assert_eq!((color(&view, cx), view.read_with(cx, |c, cx| c.picker_hsv(cx).map(|hsv| hsv[0].round()))), ("#000000".to_string(), Some(240.0)));
    // A typed hex moves the picker to it, and stays in step with it.
    click(cx, "field-PointColor", Modifiers::none());
    cx.simulate_keystrokes("0 0 f f 0 0 enter");
    assert_eq!(view.read_with(cx, |c, cx| c.picker_hsv(cx)), Some([120.0, 1.0, 1.0]));
    assert_eq!((wash(&view, cx), view.read_with(cx, |c, cx| c.field_text(Field::PointColor, cx))), ([0, 255, 0], "#00FF00".to_string()));
    // A swatch sets it.
    click(cx, "picker swatch Amber", Modifiers::none());
    assert_eq!((color(&view, cx), wash(&view, cx)), ("#FF8000".to_string(), [255, 128, 0]));
    assert!(cx.debug_bounds("picker swatch White").is_some());
    // Escape closes it, and so does a press outside it: the color stays,
    // and neither is taken for anything else.
    cx.simulate_keystrokes("escape");
    assert!(view.read_with(cx, |c, cx| !c.timeline.picker && c.desk.read(cx).selected.contains(&11)));
    click(cx, "point-swatch", Modifiers::none());
    assert!(view.read_with(cx, |c, _| c.timeline.picker));
    click(cx, "tile 1", Modifiers::none());
    assert!(view.read_with(cx, |c, cx| !c.timeline.picker && c.desk.read(cx).selected.iter().copied().collect::<Vec<_>>() == [11]));
    assert_eq!(color(&view, cx), "#FF8000");
    // Revert still puts the preset back as it was when it was opened.
    click(cx, "timeline-revert", Modifiers::none());
    assert!(view.read_with(cx, |c, cx| c.timeline_preset(cx).unwrap().tracks.is_empty()));
}
