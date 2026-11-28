//! The working show, saving, and opening.

use super::*;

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
    let (_, kept) = Document::open(Some(store.clone()));
    assert_eq!(kept.cues[0].label, "Warm opex");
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
    assert_eq!(view.read_with(cx, |c, _| (c.doc.file.clone(), c.doc.name())), (Some(saved.clone()), "Hamlet".into()));
    assert_eq!(Show::load(&saved).unwrap(), Show::demo());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn the_title_bar_saves_and_shows_unsaved_changes(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-save-{}", std::process::id()));
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| c.save_to(&dir.join("Tempest"), cx));
    cx.run_until_parked();
    assert!(!view.read_with(cx, |c, _| c.doc.dirty), "saved");
    // A change marks the show unsaved; the Save button writes the file.
    view.update(cx, |c, cx| {
        c.select_cue(CueNumber::whole(1), cx);
        c.start_editing(Field::CueLabel, cx);
    });
    cx.simulate_keystrokes("backspace x enter");
    assert!(view.read_with(cx, |c, _| c.doc.dirty), "the title bar marks it unsaved");
    click(cx, "save", Modifiers::none());
    assert_eq!(Show::load(&dir.join("Tempest.airsplice")).unwrap().cues[0].label, "Warm opex");
    assert!(!view.read_with(cx, |c, _| c.doc.dirty));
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
    assert_eq!(view.read_with(cx, |c, _| c.doc.file.clone()), Some(dir.join("Lear.airsplice")));
    // Answered: Save As asks again.
    cx.simulate_keystrokes("secondary-shift-s");
    assert!(cx.did_prompt_for_new_path());
    cx.simulate_new_path_selection(|_| None);
    cx.run_until_parked();
    std::fs::remove_dir_all(&dir).unwrap();
}
