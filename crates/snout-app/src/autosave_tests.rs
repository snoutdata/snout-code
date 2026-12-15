//! Headless tests of autosave: a tab saves when the user leaves it for another tab, or
//! leaves the window, unless something waits for the user first.

use std::path::Path;

use gpui::{Entity, TestAppContext, VisualTestContext};

use crate::code_tests::editor_for;
use crate::editor::EditorPanel;
use crate::model::{Action, Model};
use crate::panels::Activity;
use crate::quit_tests::click;
use crate::settings::{AutoSave, Settings};
use crate::tests::{act, demo_repo, open, with_repo};
use crate::workspace::Workspace;

const TEXT: &str = "class Q {}\n";

/// `name` in `repo`, open in a tab, with "x" typed at its start and not saved.
fn changed_tab(
    name: &str,
    model: &Entity<Model>,
    ws: &Entity<Workspace>,
    repo: &Path,
    cx: &mut VisualTestContext,
) -> Entity<EditorPanel> {
    std::fs::write(repo.join(name), TEXT).unwrap();
    act(model, cx, Action::OpenFile(repo.join(name), Some((0, 0))));
    let editor = editor_for(ws, &repo.join(name), cx);
    cx.update(|w, cx| editor.update(cx, |e, cx| e.state.update(cx, |s, cx| s.insert("x", w, cx))));
    cx.run_until_parked();
    assert!(cx.update(|_, cx| editor.read(cx).dirty), "{name} has unsaved changes");
    editor
}

fn on_disk(repo: &Path, name: &str) -> String {
    std::fs::read_to_string(repo.join(name)).unwrap()
}

/// The window goes to the back (a test window starts out of front, so it comes forward first).
fn leave_window(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.activate_window());
    cx.run_until_parked();
    cx.deactivate_window();
    cx.run_until_parked();
}

fn dirty(editor: &Entity<EditorPanel>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| editor.read(cx).dirty)
}

#[gpui::test]
fn switching_tabs_saves_the_tab_left_and_not_the_one_in_front(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-tab");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let a = changed_tab("A.java", &model, &ws, &repo, cx);
    let b = changed_tab("B.java", &model, &ws, &repo, cx);
    assert_eq!(on_disk(&repo, "A.java"), format!("x{TEXT}"), "leaving A for B saved A");
    assert!(!dirty(&a, cx));
    assert_eq!(on_disk(&repo, "B.java"), TEXT, "B is in front, not saved");
    assert!(dirty(&b, cx));
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn leaving_the_window_saves_every_tab(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-window");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    // Off while the tabs are made, so only leaving the window saves.
    cx.update(|_, cx| model.update(cx, |m, _| m.settings.auto_save = AutoSave::Off));
    let a = changed_tab("A.java", &model, &ws, &repo, cx);
    let b = changed_tab("B.java", &model, &ws, &repo, cx);
    assert_eq!(on_disk(&repo, "A.java"), TEXT);
    cx.update(|_, cx| model.update(cx, |m, _| m.settings.auto_save = AutoSave::OnFocusChange));
    leave_window(cx);
    assert_eq!(on_disk(&repo, "A.java"), format!("x{TEXT}"));
    assert_eq!(on_disk(&repo, "B.java"), format!("x{TEXT}"));
    assert!(!dirty(&a, cx) && !dirty(&b, cx));
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn off_saves_nothing_on_its_own(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-off");
    let (model, ws, cx) = open(cx, Settings { auto_save: AutoSave::Off, ..with_repo(&repo) });
    let a = changed_tab("A.java", &model, &ws, &repo, cx);
    let _b = changed_tab("B.java", &model, &ws, &repo, cx);
    leave_window(cx);
    assert_eq!(on_disk(&repo, "A.java"), TEXT);
    assert_eq!(on_disk(&repo, "B.java"), TEXT);
    assert!(dirty(&a, cx));
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_file_changed_on_disk_is_not_written_over(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-disk");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let a = changed_tab("A.java", &model, &ws, &repo, cx);
    // Another program changes A behind the tab's back.
    std::fs::write(repo.join("A.java"), "class Elsewhere {}\n").unwrap();
    let _b = changed_tab("B.java", &model, &ws, &repo, cx);
    leave_window(cx);
    assert_eq!(on_disk(&repo, "A.java"), "class Elsewhere {}\n", "the other change stays");
    assert!(dirty(&a, cx), "the tab keeps its own changes, unsaved");
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn closing_a_tab_without_saving_does_not_autosave_it(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-dont-save");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    std::fs::write(repo.join("A.java"), TEXT).unwrap();
    act(&model, cx, Action::OpenFile(repo.join("A.java"), Some((0, 0))));
    let b = changed_tab("B.java", &model, &ws, &repo, cx);
    let id = b.entity_id().as_u64();
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.close_editor(id, w, cx)));
    cx.run_until_parked();
    click(cx, "save-discard");
    cx.run_until_parked();
    leave_window(cx);
    assert_eq!(on_disk(&repo, "B.java"), TEXT, "Don't Save is kept");
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn what_waits_for_the_user_is_not_autosaved(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-waits");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let a = changed_tab("A.java", &model, &ws, &repo, cx);
    // Each case alone, the others cleared.
    let may = |cx: &mut VisualTestContext, f: fn(&mut EditorPanel)| {
        cx.update(|_, cx| {
            a.update(cx, |e, _| {
                (e.conflict, e.deleted, e.untitled, e.claude_hold) = (false, false, None, None);
                (e.claude_base, e.claude_hunks) = (None, Default::default());
                f(e);
                e.may_autosave()
            })
        })
    };
    assert!(may(cx, |_| {}), "a changed file autosaves");
    assert!(!may(cx, |e| e.conflict = true), "a conflict with the disk waits");
    assert!(!may(cx, |e| e.deleted = true), "a file deleted on disk is not made again");
    assert!(!may(cx, |e| e.untitled = Some(1)), "Untitled asks where to save");
    assert!(!may(cx, |e| e.claude_hold = Some(std::time::Instant::now())), "an agent is writing");
    assert!(
        !may(cx, |e| {
            e.claude_base = Some(std::sync::Arc::new(String::new()));
            e.claude_hunks = std::sync::Arc::new(crate::claude_ide::review::hunks("", "x"));
        }),
        "an agent's changes wait for review"
    );
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn file_auto_save_turns_it_off_and_on(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-menu");
    let (model, _ws, cx) = open(cx, with_repo(&repo));
    let mode = |cx: &mut VisualTestContext| cx.update(|_, cx| model.read(cx).settings.auto_save);
    assert_eq!(mode(cx), AutoSave::OnFocusChange, "on by default");
    cx.dispatch_action(crate::menus::ToggleAutoSave);
    cx.run_until_parked();
    assert_eq!(mode(cx), AutoSave::Off);
    cx.dispatch_action(crate::menus::ToggleAutoSave);
    cx.run_until_parked();
    assert_eq!(mode(cx), AutoSave::OnFocusChange);
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn opening_the_git_view_saves_every_tab(cx: &mut TestAppContext) {
    let repo = demo_repo("autosave-git-view");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let _a = changed_tab("A.java", &model, &ws, &repo, cx);
    let b = changed_tab("B.java", &model, &ws, &repo, cx);
    assert!(dirty(&b, cx), "B is in front, not saved yet");
    // A file Git knows, changed only in its tab.
    act(&model, cx, Action::OpenFile(repo.join("README.md"), Some((0, 0))));
    let readme = editor_for(&ws, &repo.join("README.md"), cx);
    cx.update(|w, cx| readme.update(cx, |e, cx| e.state.update(cx, |s, cx| s.insert("x", w, cx))));
    cx.run_until_parked();
    let listed = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| model.read(cx).status.files.iter().any(|f| f.path == "README.md"))
    };
    assert!(!listed(cx), "not changed on disk yet");
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Git, w, cx)));
    cx.run_until_parked();
    assert_eq!(on_disk(&repo, "B.java"), format!("x{TEXT}"), "a commit there sees what was typed");
    assert!(!dirty(&b, cx));
    assert!(listed(cx), "Changes lists it once it is written");
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn a_run_starts_once_the_tabs_are_saved(cx: &mut TestAppContext) {
    use crate::lang_tests::pump_until;
    use crate::run::process::ProcessLaunch;
    use crate::run::{Launch, Place};
    if cfg!(windows) {
        return;
    }
    cx.executor().allow_parking();
    let repo = demo_repo("autosave-run");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    let a = changed_tab("A.java", &model, &ws, &repo, cx);
    let runs = cx.update(|_, cx| crate::run::runs(cx)).expect("the runs");
    let launch = Launch::Process(ProcessLaunch {
        title: "Cat".into(),
        program: "/bin/sh".into(),
        args: vec!["-c".into(), "cat A.java".into()],
        cwd: repo.clone(),
        env: Vec::new(),
        place: Place::Build,
        report: false,
        debug_node: None,
        attach: None,
    });
    let id = cx.update(|_, cx| runs.update(cx, |r, cx| r.start(launch, cx))).expect("a session");
    let ended = pump_until(cx, 20, |cx| cx.update(|_, cx| runs.read(cx).session(id).is_some_and(|s| !s.running())));
    assert!(ended, "the process ends");
    let text = cx.update(|_, cx| runs.read(cx).session(id).unwrap().console_text());
    assert!(text.contains("xclass Q"), "the run read the file as typed: {text}");
    assert!(!dirty(&a, cx));
    let _ = std::fs::remove_dir_all(repo);
}
