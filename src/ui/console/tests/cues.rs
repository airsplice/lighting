//! The cue list: typing into a cue, renumbering, and editing blind.

use super::*;

#[gpui::test]
fn a_cue_is_named_and_timed_by_typing(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| c.select_cue(CueNumber::whole(2), cx));
    cx.run_until_parked();
    click(cx, "field-CueLabel", Modifiers::none());
    cx.simulate_keystrokes("backspace backspace backspace backspace backspace");
    cx.simulate_keystrokes("s h a d e space 2 enter");
    let cue = |cx: &mut VisualTestContext| view.read_with(cx, |c, cx| c.desk.read(cx).show.cues.iter().find(|q| q.number == CueNumber::whole(2)).cloned().unwrap());
    assert_eq!(cue(cx).label, "shade 2");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).engine.active()), None, "space typed a space, not GO");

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
    let numbers = view.read_with(cx, |c, cx| c.desk.read(cx).show.cues.iter().map(|q| q.number.to_string()).collect::<Vec<_>>());
    assert_eq!(numbers, ["1", "3", "9"]);
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).cue_selected), Some(CueNumber::whole(9)));
}

#[gpui::test]
fn renumbering_the_cues_asks_first(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.cues[1].number = CueNumber::parse("1.5").unwrap();
        show.cues[2].number = CueNumber::whole(8);
        c.load_show(show, cx);
        c.desk.as_mut(cx).cue_selected = Some(CueNumber::whole(8));
        cx.notify();
    });
    click(cx, "renumber", Modifiers::none());
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.cues[2].number), CueNumber::whole(8));
    click(cx, "renumber", Modifiers::none());
    cx.simulate_prompt_answer("Renumber");
    cx.run_until_parked();
    view.read_with(cx, |c, cx| {
        assert_eq!(c.desk.read(cx).show.cues.iter().map(|q| q.number.to_string()).collect::<Vec<_>>(), ["1", "2", "3"]);
        assert_eq!(c.desk.read(cx).cue_selected, Some(CueNumber::whole(3)), "the open cue follows");
    });
    // Already 1 to 3: nothing to ask.
    click(cx, "renumber", Modifiers::none());
    assert!(!cx.has_pending_prompt());
}

#[gpui::test]
fn a_cue_is_edited_blind_without_playing_it(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    cx.simulate_keystrokes("space");
    set_time(&view, cx, 10.0);
    view.update(cx, |c, cx| c.desk.as_mut(cx).push_frame());
    let stage = view.read_with(cx, |c, cx| c.desk.read(cx).output.frame().universes.clone());
    // Open cue 2 and edit it blind: the channels show its look.
    click(cx, "cue 2", Modifiers::none());
    click(cx, "blind", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).blind_cue()), Some(CueNumber::whole(2)));
    click(cx, "tile 4", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).shown_value(Param::INTENSITY)), Some(0.6), "cue 2's back light");
    // What is set goes into cue 2; nothing changes on stage.
    cx.simulate_keystrokes("3 0 enter");
    click(cx, "tile 11", Modifiers::none());
    click(cx, "swatch Red", Modifiers::none());
    view.read_with(cx, |c, cx| {
        assert_eq!(c.desk.read(cx).show.cues[1].moves[&4][&Param::INTENSITY], 0.3);
        assert_eq!(c.desk.read(cx).show.cues[1].moves[&11][&Param::RED], 1.0);
        assert!(c.desk.read(cx).engine.programmer.is_empty());
        assert!(c.doc.dirty);
        assert_eq!(c.desk.read(cx).output.frame().universes, stage, "the stage is untouched");
        assert_eq!(c.desk.read(cx).engine.active(), Some(CueNumber::whole(1)));
    });
    // Cue 3 keeps its look: it held its own values already.
    assert_eq!(view.read_with(cx, |c, cx| engine::tracked(&c.desk.read(cx).show, Some(CueNumber::whole(3)))[&(4, Param::INTENSITY)]), 0.0);
    // Another cue opened while blind is edited blind too.
    click(cx, "cue 3", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).blind_cue()), Some(CueNumber::whole(3)));
    // Record and Update say the changes are in already.
    cx.simulate_keystrokes("secondary-r");
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.cues.len()), 3);
    // Done: back to the stage.
    cx.simulate_keystrokes("secondary-b");
    assert_eq!(view.read_with(cx, |c, cx| (c.desk.read(cx).blind, c.desk.read(cx).shown_value(Param::INTENSITY))), (false, Some(0.5)), "wash 1 on stage in cue 1");
    // Blind needs a cue open.
    view.update(cx, |c, cx| {
        c.desk.as_mut(cx).cue_selected = None;
        cx.notify();
    });
    cx.simulate_keystrokes("secondary-b");
    assert!(!view.read_with(cx, |c, cx| c.desk.read(cx).blind));
}

#[gpui::test]
fn a_long_cue_list_draws_only_the_rows_in_sight(cx: &mut gpui::TestAppContext) {
    let (view, cx) = console(cx, None);
    view.update(cx, |c, cx| {
        let mut show = Show::demo();
        show.cues = (1..=2000).map(|n| Cue { number: CueNumber::whole(n), ..Cue::default() }).collect();
        c.load_show(show, cx);
        cx.notify();
    });
    cx.run_until_parked();
    assert!(cx.debug_bounds("cue 1").is_some(), "the first cues are in sight");
    assert!(cx.debug_bounds("cue 1500").is_none(), "one far down is not made");
    click(cx, "cue 3", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).cue_selected), Some(CueNumber::whole(3)));
}
