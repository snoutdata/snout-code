//! Conflicts in the Git view: a merge that clashes stops with its conflicts in the working
//! tree, the bar over Files says so, and the conflict solver resolves them a clash at a time
//! (or a side whole) until the merge can be committed.

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use crate::model::Action;
use crate::panels::Activity;
use crate::tests::{act, git, open, scratch_dir, with_repo};

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn")).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

/// A repository on `main` whose branch `side` changed two files on the lines `main` did.
fn clashing_repo(name: &str) -> std::path::PathBuf {
    let dir = scratch_dir(name);
    git(&dir, &["init", "-q", "-b", "main"]);
    for (k, v) in [("user.name", "Demo"), ("user.email", "demo@example.com"), ("commit.gpgsign", "false")] {
        git(&dir, &["config", k, v]);
    }
    let write = |f: &str, text: &str| std::fs::write(dir.join(f), text).unwrap();
    write("a.txt", "one\ntwo\nthree\n");
    write("b.txt", "red\ngreen\nblue\n");
    git(&dir, &["add", "-A"]);
    git(&dir, &["commit", "-qm", "base"]);
    git(&dir, &["checkout", "-qb", "side"]);
    write("a.txt", "one\nTWO from side\nthree\n");
    write("b.txt", "red\nGREEN from side\nblue\n");
    git(&dir, &["commit", "-qam", "side"]);
    git(&dir, &["checkout", "-q", "main"]);
    write("a.txt", "one\ntwo from main\nthree\n");
    write("b.txt", "red\ngreen from main\nblue\n");
    git(&dir, &["commit", "-qam", "main"]);
    dir
}

#[gpui::test]
fn a_merge_that_clashes_is_resolved_in_the_solver_and_committed(cx: &mut TestAppContext) {
    let repo = clashing_repo("conflict-solver");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Git, w, cx)));
    cx.run_until_parked();
    assert!(cx.debug_bounds("conflict-bar").is_none(), "nothing under way, no bar");

    act(&model, cx, Action::Merge("side".into()));
    draw(cx);
    cx.update(|_, cx| {
        let m = model.read(cx);
        assert!(matches!(m.operation, Some(snout_core::Operation::Merge { .. })), "{:?}", m.operation);
        assert_eq!(m.status.files.iter().filter(|f| f.conflicted).count(), 2);
        assert!(m.dialog.is_none(), "a merge stopped on conflicts is no error");
    });
    assert!(cx.debug_bounds("conflict-bar").is_some(), "the bar says what is under way");
    assert!(cx.debug_bounds("conflict-abort").is_some());

    let windows = cx.windows().len();
    click(cx, "conflict-resolve");
    assert_eq!(cx.windows().len(), windows + 1, "the solver opens in a window of its own");
    let git_view = cx.update(|_, cx| ws.read(cx).git.clone());
    let handle =
        cx.update(|_, cx| git_view.read(cx).conflict_window.as_ref().and_then(|w| w.handle)).expect("its window");
    let mut dcx = VisualTestContext::from_window(handle, cx);
    let dcx = &mut dcx;
    draw(dcx);
    assert!(dcx.debug_bounds("git-conflict-window").is_some());
    let shown = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| git_view.read(cx).conflict_window.as_ref().and_then(|w| w.path.clone()))
    };
    assert_eq!(shown(dcx).as_deref(), Some("a.txt"), "the first conflicted file");

    // Both sides, yours first, then save: the file is resolved and the next one shows.
    click(dcx, "conflict-both-yours-0");
    click(dcx, "conflict-save");
    cx.run_until_parked();
    draw(dcx);
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "one\ntwo from main\nTWO from side\nthree\n");
    assert_eq!(shown(dcx).as_deref(), Some("b.txt"), "on to the next file");

    // All incoming, saved: nothing is left to resolve, and the merge can be committed.
    click(dcx, "conflict-all-incoming");
    click(dcx, "conflict-save");
    cx.run_until_parked();
    draw(dcx);
    assert_eq!(std::fs::read_to_string(repo.join("b.txt")).unwrap(), "red\nGREEN from side\nblue\n");
    assert_eq!(shown(dcx), None);
    click(dcx, "conflict-window-continue");
    cx.run_until_parked();
    draw(cx);
    cx.update(|_, cx| {
        let m = model.read(cx);
        assert_eq!(m.operation, None, "the merge is committed");
        assert!(m.status.files.is_empty());
    });
    assert!(cx.debug_bounds("conflict-bar").is_none(), "the bar goes with it");
    let parents = std::process::Command::new("git")
        .arg("-C")
        .arg(&repo)
        .args(["rev-list", "--parents", "-1", "HEAD"])
        .output()
        .unwrap();
    assert_eq!(String::from_utf8_lossy(&parents.stdout).split_whitespace().count(), 3, "a merge commit");
    let _ = std::fs::remove_dir_all(repo);
}

#[gpui::test]
fn the_bar_aborts_a_merge_and_asks_the_agent_with_the_files(cx: &mut TestAppContext) {
    let repo = clashing_repo("conflict-abort");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Git, w, cx)));
    act(&model, cx, Action::Merge("side".into()));
    draw(cx);
    let prompt = cx.update(|_, cx| {
        let m = model.read(cx);
        let files: Vec<String> = m.status.files.iter().filter(|f| f.conflicted).map(|f| f.path.clone()).collect();
        crate::model::resolve_prompt(&repo, m.operation.as_ref(), &files)
    });
    assert!(prompt.contains("a merge of side") && prompt.contains("a.txt, b.txt"), "{prompt}");
    assert!(prompt.contains("Do not commit"), "{prompt}");
    assert!(!prompt.contains('\n'), "one line");

    click(cx, "conflict-abort");
    draw(cx);
    cx.update(|_, cx| {
        let m = model.read(cx);
        assert_eq!(m.operation, None);
        assert!(m.status.files.is_empty(), "the files are as they were");
    });
    assert!(cx.debug_bounds("conflict-bar").is_none());
    assert_eq!(std::fs::read_to_string(repo.join("a.txt")).unwrap(), "one\ntwo from main\nthree\n");
    let _ = std::fs::remove_dir_all(repo);
}
