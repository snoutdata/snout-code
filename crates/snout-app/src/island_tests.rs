//! The islands of the main window and the panes of the Git view stand one gap apart.

use gpui::{Bounds, Pixels, TestAppContext, VisualTestContext, px};

use crate::look::PANE_GAP;
use crate::panels::Activity;
use crate::tests::{demo_repo, open, with_repo};
use crate::workspace::Tool;

fn bounds(cx: &mut VisualTestContext, name: &str) -> Bounds<Pixels> {
    let selector: &'static str = Box::leak(name.to_owned().into_boxed_str());
    cx.debug_bounds(selector).unwrap_or_else(|| panic!("{name} is drawn"))
}

/// An island's frame keeps a band of the window's frame round what shows of it.
fn shown(b: Bounds<Pixels>) -> Bounds<Pixels> {
    b.dilate(px(-PANE_GAP))
}

fn across(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    f32::from(b.left() - a.right())
}

fn down(a: Bounds<Pixels>, b: Bounds<Pixels>) -> f32 {
    f32::from(b.top() - a.bottom())
}

#[gpui::test]
fn every_gap_between_islands_and_panes_is_one_size(cx: &mut TestAppContext) {
    let gap = 2. * PANE_GAP;
    let repo = demo_repo("islands");
    let (_model, ws, cx) = open(cx, with_repo(&repo));
    cx.simulate_resize(gpui::size(px(1600.), px(1000.)));
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Project, w, cx)));
    cx.update(|w, cx| {
        ws.update(cx, |ws, cx| {
            ws.show_tool(Tool::ClaudeChanges, w, cx);
            ws.show_tool(Tool::Terminal, w, cx);
        })
    });
    cx.run_until_parked();
    let [side, editor, changes, terminal] =
        ["island-Side", "island-editor", "island-Claude Changes", "island-Terminal"].map(|n| shown(bounds(cx, n)));
    let main = [
        ("the title bar to the islands", f32::from(side.top()) - crate::workspace::TITLE_H),
        ("Project to the editor", across(side, editor)),
        ("the editor to Agent Changes", across(editor, changes)),
        ("the editor to the Terminal", down(editor, terminal)),
    ];

    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Git, w, cx)));
    cx.run_until_parked();
    let [projects, branches, files, commit, changes, journal] =
        ["projects", "branches", "files", "commit", "changes", "journal"].map(|n| bounds(cx, &format!("git-pane-{n}")));
    let git = [
        ("Repositories to Files", across(projects, files)),
        ("Repositories to Branches", down(projects, branches)),
        ("Files to Commit", across(files, commit)),
        ("Files to Changes", down(files, changes)),
        ("Changes to the Journal", down(changes, journal)),
    ];

    for (what, at) in main.into_iter().chain(git) {
        assert!((at - gap).abs() < 0.5, "{what}: {at} apart, not {gap}");
    }
}
