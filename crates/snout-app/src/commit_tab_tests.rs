//! The Git view's Commit tab, beside Repositories: changes checked and unversioned files
//! not; a click shows a file in Changes without touching the checks; and while the tab is in
//! front, the Commit pane commits the checked files alone.

use gpui::{Modifiers, TestAppContext, VisualTestContext};

use crate::panels::Activity;
use crate::tests::{demo_repo, open, with_repo};
use crate::workspace::Workspace;

fn draw(cx: &mut VisualTestContext) {
    cx.update(|w, _| w.refresh());
    cx.run_until_parked();
}

fn click(cx: &mut VisualTestContext, selector: &'static str) {
    let at = cx.debug_bounds(selector).unwrap_or_else(|| panic!("{selector} is drawn")).center();
    cx.simulate_click(at, Modifiers::none());
    cx.run_until_parked();
}

fn checked(ws: &gpui::Entity<Workspace>, cx: &mut VisualTestContext) -> Vec<String> {
    cx.update(|_, cx| {
        let tab = ws.read(cx).repositories.read(cx).commit.clone();
        let mut paths: Vec<String> = tab.read(cx).checked(cx).into_iter().map(|f| f.path).collect();
        paths.sort();
        paths
    })
}

fn head_files(dir: &std::path::Path) -> Vec<String> {
    let out = std::process::Command::new("git")
        .arg("-C")
        .arg(dir)
        .args(["show", "--name-only", "--format=", "HEAD"])
        .output()
        .unwrap();
    let mut files: Vec<String> = String::from_utf8_lossy(&out.stdout).lines().map(str::to_owned).collect();
    files.sort();
    files
}

#[gpui::test]
fn the_commit_tab_commits_the_checked_files_alone(cx: &mut TestAppContext) {
    let repo = demo_repo("commit-tab");
    let (model, ws, cx) = open(cx, with_repo(&repo));
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Git, w, cx)));
    draw(cx);
    assert!(cx.debug_bounds("repo-list").is_some(), "Repositories is the tab in front");
    assert!(cx.debug_bounds("commit-tab").is_none());

    click(cx, "tab-commit");
    draw(cx);
    assert!(cx.debug_bounds("repo-list").is_none(), "the Commit tab takes the box");
    for row in ["commit-row:changes", "commit-row:unversioned", "commit-row:src/main.rs", "commit-row:NOTES.md"] {
        assert!(cx.debug_bounds(row).is_some(), "{row} is listed");
    }
    assert_eq!(checked(&ws, cx), ["src/main.rs", "status.rs"], "changes start checked, unversioned files not");

    click(cx, "commit-check:status.rs");
    click(cx, "commit-check:NOTES.md");
    assert_eq!(checked(&ws, cx), ["NOTES.md", "src/main.rs"]);
    // A group's box takes all of it: unchecked, then checked again.
    click(cx, "commit-check:unversioned");
    assert_eq!(checked(&ws, cx), ["src/main.rs"]);
    click(cx, "commit-check:unversioned");
    assert_eq!(checked(&ws, cx), ["NOTES.md", "src/main.rs"]);

    // A click on a row shows it in Changes, as in Files, and leaves the checks alone.
    click(cx, "commit-row:status.rs");
    cx.update(|_, cx| {
        let m = model.read(cx);
        assert_eq!(m.selected.iter().collect::<Vec<_>>(), ["status.rs"], "the click selects the file");
        assert!(!m.is_checked(m.status.files.iter().find(|f| f.path == "status.rs").unwrap()));
    });
    assert_eq!(checked(&ws, cx), ["NOTES.md", "src/main.rs"]);

    // The Commit pane takes the checked files.
    cx.update(|_, cx| assert_eq!(model.read(cx).commit_scope().label(), "2 checked"));
    assert!(!cx.update(|_, cx| model.read(cx).can_commit()), "no message, no commit");
    cx.update(|_, cx| model.update(cx, |m, _| m.commit_msg = "Main and notes".into()));
    cx.update(|_, cx| model.update(cx, |m, cx| m.handle(crate::model::Action::Commit, cx)));
    cx.run_until_parked();
    draw(cx);

    assert_eq!(head_files(&repo), ["NOTES.md", "src/main.rs"], "the checked files alone");
    let status = std::process::Command::new("git").arg("-C").arg(&repo).args(["status", "--porcelain"]).output();
    let status = String::from_utf8_lossy(&status.unwrap().stdout).into_owned();
    assert_eq!(status.trim(), "M status.rs", "the unchecked change stays");
    cx.update(|_, cx| assert!(model.read(cx).commit_msg.is_empty(), "the message clears after the commit"));

    click(cx, "tab-repositories");
    draw(cx);
    assert!(cx.debug_bounds("repo-list").is_some(), "Repositories comes back");
    cx.update(|_, cx| assert_eq!(model.read(cx).commit_scope().label(), "1 selected", "back to the selection"));
    let _ = std::fs::remove_dir_all(repo);
}
