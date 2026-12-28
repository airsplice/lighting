//! The working show, saving, and opening.

use std::time::Duration;

use super::*;

#[gpui::test]
fn the_working_show_is_kept_between_launches(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-working-{}", std::process::id()));
    let store = dir.join("working.json");
    let _ = std::fs::remove_dir_all(&dir);
    let (view, cx) = console(cx, Some(store.clone()));
    // Nothing to lose: the demo opens without asking.
    click(cx, "welcome-demo-button", Modifiers::none());
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.cues.len()), 3);
    view.update(cx, |c, cx| {
        c.select_cue(CueNumber::whole(1), cx);
        c.start_editing(Field::CueLabel, cx);
    });
    cx.simulate_keystrokes("backspace x enter");
    // Written on a thread of its own: wait for it before reading the file.
    view.read_with(cx, |c, _| c.doc.flush());
    let (_, kept) = Document::open(Some(store.clone()));
    assert_eq!(kept.cues[0].label, "Warm opex");
    // Replacing a show with something in it asks first.
    cx.simulate_keystrokes("secondary-n");
    assert!(cx.has_pending_prompt());
    cx.simulate_prompt_answer("Cancel");
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).show.cues.len()), 3);
    cx.simulate_keystrokes("secondary-n");
    cx.simulate_prompt_answer("Replace");
    cx.run_until_parked();
    assert!(view.read_with(cx, |c, cx| c.desk.read(cx).show.patch.is_empty()));
    // The writers of the console's own files are done with the folder.
    view.read_with(cx, |c, _| {
        c.doc.flush();
        c.remote.flush();
        c.remembered.flush();
    });
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn a_show_saved_to_a_file_names_the_window(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-file-{}", std::process::id()));
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    view.update(cx, |c, cx| c.save_to(&dir.join("Hamlet"), cx));
    cx.run_until_parked();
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
    assert!(view.read_with(cx, |c, cx| c.desk.read(cx).show.patch.is_empty()));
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

/// Hold the lock another tool takes while it saves `path`.
fn another_tool_saving(path: &Path) -> airsplice_file::Lock {
    std::fs::create_dir_all(path.parent().unwrap()).unwrap();
    airsplice_file::Lock::take_within(path, Duration::from_secs(1)).unwrap()
}

#[gpui::test]
fn a_save_waiting_on_another_tool_fails_in_time_and_the_window_stays_alive(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-busy-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("Busy.airsplice");
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    let held = another_tool_saving(&path);
    view.update(cx, |c, cx| c.save_to(&path, cx));
    cx.run_until_parked();
    // Waiting: the window answers, nothing is reported or marked saved.
    view.update(cx, |c, cx| {
        c.select_cue(CueNumber::whole(2), cx);
    });
    assert_eq!(view.read_with(cx, |c, cx| c.desk.read(cx).cue_selected), Some(CueNumber::whole(2)), "the window still answers");
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, cx| (c.doc.dirty, c.desk.read(cx).notice.clone())), (true, None), "still waiting after 3 s");
    // Past the limit: the normal error notice, and still unsaved.
    cx.executor().advance_clock(Duration::from_secs(3));
    cx.run_until_parked();
    let (dirty, file, notice) = view.read_with(cx, |c, cx| (c.doc.dirty, c.doc.file.clone(), c.desk.read(cx).notice.clone()));
    assert!(dirty && file.is_none());
    let (text, is_error) = notice.expect("a notice");
    assert!(is_error && text.starts_with("Not saved: Busy.airsplice: another Airsplice tool is saving this show"), "{text}");
    assert!(!path.exists());
    // Once the other tool is done, saving works.
    drop(held);
    view.update(cx, |c, cx| c.save_to(&path, cx));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, _| (c.doc.dirty, c.doc.file.clone())), (false, Some(path.clone())));
    assert_eq!(Show::load(&path).unwrap(), Show::demo());
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn a_change_made_while_a_save_is_waiting_stays_unsaved(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-edit-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let path = dir.join("Edit.airsplice");
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    let held = another_tool_saving(&path);
    view.update(cx, |c, cx| c.save_to(&path, cx));
    cx.run_until_parked();
    view.update(cx, |c, cx| {
        c.select_cue(CueNumber::whole(1), cx);
        c.start_editing(Field::CueLabel, cx);
    });
    cx.simulate_keystrokes("backspace x enter");
    drop(held);
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!(view.read_with(cx, |c, _| (c.doc.file.clone(), c.doc.dirty)), (Some(path.clone()), true), "saved as it was, so the change is still unsaved");
    assert_eq!(Show::load(&path).unwrap(), Show::demo(), "the file has the show as it was when Save was asked for");
    // Saving again writes the change.
    view.update(cx, |c, cx| c.save_to(&path, cx));
    cx.run_until_parked();
    assert_eq!(Show::load(&path).unwrap().cues[0].label, "Warm opex");
    assert!(!view.read_with(cx, |c, _| c.doc.dirty));
    std::fs::remove_dir_all(&dir).unwrap();
}

#[gpui::test]
fn saves_asked_in_quick_succession_all_happen_in_order(cx: &mut gpui::TestAppContext) {
    let dir = std::env::temp_dir().join(format!("airsplice-lighting-queue-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    let (first, second) = (dir.join("One.airsplice"), dir.join("Two.airsplice"));
    let (view, cx) = console(cx, None);
    with_demo(&view, cx);
    let held = another_tool_saving(&first);
    view.update(cx, |c, cx| {
        c.save_to(&first, cx);
        c.save_to(&second, cx);
    });
    cx.run_until_parked();
    assert!(!second.exists(), "the second waits for the first");
    drop(held);
    cx.executor().advance_clock(Duration::from_millis(100));
    cx.run_until_parked();
    assert_eq!((Show::load(&first).unwrap(), Show::load(&second).unwrap()), (Show::demo(), Show::demo()));
    assert_eq!(view.read_with(cx, |c, _| (c.doc.file.clone(), c.doc.dirty)), (Some(second), false), "the last one asked for is the file");
    std::fs::remove_dir_all(&dir).unwrap();
}
