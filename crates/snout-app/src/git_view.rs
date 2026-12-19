//! The Git view: when Git is picked in the activity bar, everything right of the bar is the
//! egui app's window, pane for pane: the toolbar; the repositories and branches on the
//! left; the changed files, the commit box, the diff and the Journal in the middle (or the
//! commit picked in the Journal); the agent's console on the right; the status bar.
//! Same palette, typefaces, sizes, drawings and proportions.

use std::collections::HashSet;
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AnyView, App, AppContext as _, BorderStyle, Bounds, ClickEvent, Context, Div, Entity, FocusHandle,
    Hsla, InteractiveElement as _, IntoElement, MouseButton, MouseDownEvent, MouseMoveEvent, ParentElement as _,
    PathBuilder, Pixels, Point, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, canvas,
    div, point, px, quad, uniform_list,
};
use gpui_component::input::{InputEvent, InputState, Textarea, TextareaState};
use gpui_component::menu::{ContextMenuExt as _, DropdownMenu as _, PopupMenuItem};
use gpui_component::spinner::Spinner;
use gpui_component::tooltip::Tooltip;
use gpui_component::{Sizable as _, scroll::ScrollableElement as _};
use snout_core::art::Glyph;
use snout_core::diff_layout::{DiffLayout, SbsLine, UniLine};
use snout_core::graph::GraphRow;
use snout_core::{
    Branch, BranchKind, CheckoutTarget, DiffBase, FileEntry, PullMode, RowKind, Tag, on_disk, stage_paths,
    unstage_paths,
};

use crate::art::{drawing, glyph};
use crate::components::{
    Column, RowState, TableColumns, file_label, path_text, scrolled, state_pill, state_pills, table, table_header,
    table_row, tight_state_pills,
};
use crate::look::{self, BODY, MONO, MONO_SIZE, Trigger, pane, separator, title, weak};
use crate::model::{Action, Model, ModelEvent, SortColumn, StartPoint};
use crate::settings::ThemeChoice;
use crate::theme::{Palette, mix, palette};
use crate::ui::{change_pill, state_pills as file_pills};

mod conflicts;
mod diff_window;
pub use conflicts::{ConflictWindow, ConflictWindowView, SolverLine, solver_lines};
pub use diff_window::{DiffWindow, DiffWindowView, NextChange, PreviousChange, change_starts};

/// A pane edge the pointer can drag.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Split {
    Left,
    Branches,
    Commit,
    Changes,
    Journal,
    Console,
    Details,
    CommitChanges,
}

impl Split {
    /// Whether the edge moves along x, and whether moving right or down grows the pane.
    fn axis(self) -> (bool, bool) {
        match self {
            Self::Left => (true, true),
            Self::Commit | Self::Console | Self::Details => (true, false),
            Self::Branches | Self::Changes | Self::Journal | Self::CommitChanges => (false, false),
        }
    }

    fn min(self) -> f32 {
        match self {
            Self::Console => 360.,
            Self::Left => 180.,
            _ => 80.,
        }
    }
}

/// The widths of the view's columns in a window of its size, whatever was dragged. A left
/// of 0 leaves the left column out.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Fitted {
    left: f32,
    console: f32,
    commit: f32,
    middle: f32,
}

/// Fit the left column, the console and the commit box to `width`: the panes in the middle
/// get about 640 points, from the console first and then from the left column, each down
/// to what it still needs. Where that leaves the middle too little to work in, the left
/// column steps aside while the console is open (the project menu still switches projects).
/// The commit box takes at most 45 % of the middle, and leaves the Files table its room.
/// What the user dragged stays, for when the window grows.
fn fit_columns(width: f32, left: f32, console: f32, commit: f32, console_open: bool) -> Fitted {
    const MIDDLE: f32 = 640.;
    const MIDDLE_LEAST: f32 = 400.;
    const LEFT_LEAST: f32 = 210.;
    const CONSOLE_LEAST: f32 = 320.;
    const COMMIT_LEAST: f32 = 220.;
    const FILES_LEAST: f32 = 240.;
    let console = console.min((width - left - MIDDLE).max(CONSOLE_LEAST));
    let taken = if console_open { console } else { 0. };
    let left = left.min((width - taken - MIDDLE).max(LEFT_LEAST));
    let left = if console_open && width - left - taken < MIDDLE_LEAST { 0. } else { left };
    let middle = width - left - taken;
    let commit = commit.min((middle * 0.45).max(COMMIT_LEAST)).min((middle - FILES_LEAST).max(middle * 0.4));
    Fitted { left, console, commit, middle }
}

/// The heights of the view's rows in a window of its size, whatever was dragged.
#[derive(Clone, Copy, Debug, PartialEq)]
struct FittedRows {
    branches: f32,
    changes: f32,
    journal: f32,
    commit_changes: f32,
}

/// Fit the rows to `body`, the height under the toolbar: the Files table and the commit box
/// always get their room, from Changes first and then from the Journal, and the repositories
/// keep half the left column.
fn fit_rows(body: f32, branches: f32, changes: f32, journal: f32, commit_changes: f32) -> FittedRows {
    const TOP_LEAST: f32 = 210.;
    const CHANGES_LEAST: f32 = 100.;
    const JOURNAL_LEAST: f32 = 70.;
    const COMMIT_TOP_LEAST: f32 = 200.;
    let changes = changes.min((body - journal - TOP_LEAST).max(CHANGES_LEAST));
    let journal = journal.min((body - changes - TOP_LEAST).max(JOURNAL_LEAST));
    let commit_changes = commit_changes.min((body - journal - COMMIT_TOP_LEAST).max(CHANGES_LEAST));
    FittedRows { branches: branches.min(body * 0.5), changes, journal, commit_changes }
}

/// A pane shorter than this says what it has to say without its drawing.
const ART_LEAST_H: f32 = 190.;

/// What the title bar, the toolbar, the status bar and the gaps take from the window's height.
const CHROME_H: f32 = 110.;

/// What a pane's frame and the gaps round it take from the width of a table inside it.
const PANE_FRAME: f32 = 14.;
/// Below this, the middle's diff controls drop their words for their icons.
const DIFF_WORDS_W: f32 = 760.;

/// Pane sizes, as the egui app's panels start out (frames and margins included).
struct Sizes {
    left: f32,
    branches: f32,
    commit: f32,
    changes: f32,
    journal: f32,
    console: f32,
    details: f32,
    commit_changes: f32,
}

impl Default for Sizes {
    fn default() -> Self {
        Self {
            left: 260.,
            branches: 360.,
            commit: 380.,
            changes: 340.,
            journal: 190.,
            console: 680.,
            details: 420.,
            commit_changes: 380.,
        }
    }
}

impl Sizes {
    fn get(&mut self, s: Split) -> &mut f32 {
        match s {
            Split::Left => &mut self.left,
            Split::Branches => &mut self.branches,
            Split::Commit => &mut self.commit,
            Split::Changes => &mut self.changes,
            Split::Journal => &mut self.journal,
            Split::Console => &mut self.console,
            Split::Details => &mut self.details,
            Split::CommitChanges => &mut self.commit_changes,
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum BottomTab {
    Journal,
    Output,
}

pub struct GitView {
    model: Entity<Model>,
    projects: AnyView,
    console: Option<AnyView>,
    filter: Entity<InputState>,
    journal_filter: Entity<InputState>,
    message: Entity<TextareaState>,
    /// Branch sections folded or unfolded against their default.
    toggled: HashSet<String>,
    /// The branch row under the pointer, which shows a trash can.
    hovered: Option<String>,
    bottom: BottomTab,
    sizes: Sizes,
    /// The edge being dragged, where the drag started and the size then.
    dragging: Option<(Split, f32, f32)>,
    /// The commit box is too narrow for the checkbox and the button side by side.
    narrow_commit: bool,
    /// The width of the middle column, for what fits beside the Journal's tabs.
    middle_w: f32,
    /// The columns as laid out by the last frame: a drag starts from what shows.
    fitted: Option<Fitted>,
    rows: Option<FittedRows>,
    /// The window's width less the stripes, for the toolbar's words.
    width: f32,
    /// The tables' columns, as sized by hand.
    file_columns: Entity<TableColumns>,
    commit_columns: Entity<TableColumns>,
    journal_columns: Entity<TableColumns>,
    /// The tables' keyboard focus: a click on a row gives it to its table, whose selection
    /// then shows in the accent.
    files_focus: FocusHandle,
    commit_focus: FocusHandle,
    journal_focus: FocusHandle,
    /// Which of them has it, as of this frame: files, commit files, Journal.
    focused: (bool, bool, bool),
    /// The files' and the commit's files' scroll, for their scrollbars.
    files_scroll: gpui::UniformListScrollHandle,
    commit_files_scroll: gpui::UniformListScrollHandle,
    /// The Journal's scroll, and the commit last brought into sight (from an editor's
    /// annotations, say).
    journal_scroll: gpui::UniformListScrollHandle,
    journal_shown: Option<String>,
    /// The diffs' scroll (the working tree's, the commit's), their focus for ⌘C, and what is
    /// selected in one, with whether the mouse is still selecting.
    diff_scroll: gpui::UniformListScrollHandle,
    commit_diff_scroll: gpui::UniformListScrollHandle,
    diff_focus: FocusHandle,
    diff_sel: Option<DiffSel>,
    diff_selecting: bool,
    /// Where the mouse is while it selects in a diff, and the scrolling it does at an edge.
    diff_drag_at: Point<Pixels>,
    diff_autoscroll: Option<gpui::Task<()>>,
    /// A file's diff in a window of its own (a double click in Files), its scroll and the
    /// focus its ⌘C needs.
    pub diff_window: Option<DiffWindow>,
    /// The conflict solver, in a window of its own.
    pub conflict_window: Option<ConflictWindow>,
    window_diff_scroll: gpui::UniformListScrollHandle,
    window_diff_focus: FocusHandle,
}

fn file_columns(state_w: f32) -> Vec<Column> {
    vec![
        Column::new(ts!("dialogs-name"), Some(260.)).min(80.),
        Column::new(ts!("git-state"), Some(state_w)).min(92.),
        Column::new(ts!("git-relative-directory"), None).min(60.).drop_below(430.),
    ]
}
const DIFF_ROW: f32 = 17.;
const LANE_W: f32 = 12.;
/// Width of a Hack digit at the diff's size.
const CHAR_W: f32 = 7.8;

impl GitView {
    pub fn new(
        model: Entity<Model>,
        projects: AnyView,
        console: Option<AnyView>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let filter = cx.new(|cx| InputState::new(window, cx).placeholder(ts!("git-file-filter")));
        let journal_filter = cx.new(|cx| InputState::new(window, cx).placeholder(ts!("git-message-author-sha-or-ref")));
        let message = cx.new(|cx| TextareaState::new(window, cx).placeholder(ts!("git-commit-message")));
        cx.subscribe(&filter, |this, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                this.model.update(cx, |m, cx| {
                    m.filter = text;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.subscribe(&journal_filter, |this, input, e: &InputEvent, cx| {
            if matches!(e, InputEvent::Change) {
                let text = input.read(cx).value().to_string();
                this.model.update(cx, |m, cx| {
                    m.journal_filter = text;
                    cx.notify();
                });
            }
        })
        .detach();
        cx.subscribe(&message, |this, input, e: &InputEvent, cx| match e {
            InputEvent::Change => {
                let text = input.read(cx).value().to_string();
                this.model.update(cx, |m, cx| {
                    m.commit_msg = text;
                    cx.notify();
                });
            }
            // ⌘↩ commits.
            InputEvent::PressEnter { secondary: true, .. } => {
                this.model.update(cx, |m, cx| m.handle(Action::Commit, cx))
            }
            _ => {}
        })
        .detach();
        cx.subscribe_in(&model, window, |this, model, e: &ModelEvent, window, cx| {
            if let ModelEvent::ResolveConflicts(path) = e {
                this.open_conflict_window(path.clone(), window, cx);
            }
            if *e == ModelEvent::Message {
                let text = model.read(cx).commit_msg.clone();
                this.message.update(cx, |s, cx| s.set_value(text, window, cx));
            }
        })
        .detach();
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        // The toolbar's button names the console's agent.
        cx.observe_global::<crate::agents::ConsoleAgentNow>(|_, cx| cx.notify()).detach();
        let text = model.read(cx).commit_msg.clone();
        message.update(cx, |s, cx| s.set_value(text, window, cx));
        Self {
            model,
            projects,
            console,
            filter,
            journal_filter,
            message,
            toggled: HashSet::new(),
            hovered: None,
            bottom: BottomTab::Journal,
            sizes: Sizes::default(),
            dragging: None,
            narrow_commit: false,
            middle_w: 1000.,
            fitted: None,
            rows: None,
            width: 1400.,
            file_columns: TableColumns::new(file_columns(170.), cx),
            commit_columns: TableColumns::new(file_columns(130.), cx),
            journal_columns: TableColumns::new(
                vec![
                    Column::new("", Some(14.)),
                    Column::new(ts!("git-message"), None).min(300.),
                    Column::new(ts!("git-author"), Some(160.)).min(70.).drop_below(500.),
                    Column::new(ts!("git-date"), Some(130.)).min(124.),
                    Column::new("SHA", Some(80.)).min(60.).drop_below(440.),
                ],
                cx,
            ),
            files_focus: cx.focus_handle(),
            commit_focus: cx.focus_handle(),
            journal_focus: cx.focus_handle(),
            focused: (false, false, false),
            files_scroll: gpui::UniformListScrollHandle::new(),
            commit_files_scroll: gpui::UniformListScrollHandle::new(),
            journal_scroll: gpui::UniformListScrollHandle::new(),
            journal_shown: None,
            diff_scroll: gpui::UniformListScrollHandle::new(),
            commit_diff_scroll: gpui::UniformListScrollHandle::new(),
            diff_focus: cx.focus_handle(),
            diff_sel: None,
            diff_selecting: false,
            diff_window: None,
            conflict_window: None,
            window_diff_scroll: gpui::UniformListScrollHandle::new(),
            window_diff_focus: cx.focus_handle(),
            diff_drag_at: Point::default(),
            diff_autoscroll: None,
        }
    }

    /// The commit box's width as dragged (before the 45 % cap).
    pub fn commit_width(&self) -> f32 {
        self.sizes.commit
    }

    /// How wide the commit's details are: never more than half the middle.
    fn details_width(&self) -> f32 {
        self.sizes.details.min((self.middle_w * 0.5).max(200.))
    }

    /// The Files table's column widths, as sized by hand.
    pub fn file_column_widths(&self, cx: &App) -> Vec<Option<f32>> {
        self.file_columns.read(cx).widths()
    }

    /// Whether the bottom pane shows Output rather than the Journal.
    pub fn shows_output(&self) -> bool {
        self.bottom == BottomTab::Output
    }

    fn send(&mut self, action: Action, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.handle(action, cx));
    }

    fn on_click(&self, action: Action) -> impl Fn(&ClickEvent, &mut Window, &mut App) + 'static {
        let model = self.model.clone();
        move |_, _, cx| {
            let a = action.clone();
            model.update(cx, |m, cx| m.handle(a, cx));
        }
    }

    // ----- Resizing --------------------------------------------------------------------

    /// The strip between two panes that drags `split`.
    fn handle(&self, split: Split, cx: &mut Context<Self>) -> Div {
        let (horizontal, _) = split.axis();
        let grip = div()
            .id(SharedString::from(format!("split-{split:?}")))
            .debug_selector(move || format!("split-{split:?}"))
            .absolute()
            .when(horizontal, |d| d.top_0().bottom_0().left(px(-3.)).w(px(6.)).cursor_col_resize())
            .when(!horizontal, |d| d.left_0().right_0().top(px(-3.)).h(px(6.)).cursor_row_resize())
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    let at = if horizontal { e.position.x } else { e.position.y };
                    let size = match (split, this.fitted, this.rows) {
                        (Split::Left, Some(f), _) => f.left,
                        (Split::Console, Some(f), _) => f.console,
                        (Split::Commit, Some(f), _) => f.commit,
                        (Split::Details, ..) => this.details_width(),
                        (Split::Branches, _, Some(r)) => r.branches,
                        (Split::Changes, _, Some(r)) => r.changes,
                        (Split::Journal, _, Some(r)) => r.journal,
                        (Split::CommitChanges, _, Some(r)) => r.commit_changes,
                        _ => *this.sizes.get(split),
                    };
                    this.dragging = Some((split, f32::from(at), size));
                    cx.stop_propagation();
                }),
            );
        // No room of its own: the grip overhangs the gap between the panes.
        div()
            .flex_none()
            .relative()
            .when(horizontal, |d| d.w(px(0.)).h_full())
            .when(!horizontal, |d| d.h(px(0.)).w_full())
            .child(grip)
    }

    fn drag_to(&mut self, pos: Point<Pixels>, cx: &mut Context<Self>) {
        let Some((split, from, size)) = self.dragging else { return };
        let (horizontal, grows) = split.axis();
        let at = f32::from(if horizontal { pos.x } else { pos.y });
        let delta = if grows { at - from } else { from - at };
        *self.sizes.get(split) = (size + delta).max(split.min());
        cx.notify();
    }

    // ----- Toolbar and status bar -------------------------------------------------------

    fn toolbar(&self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let m = self.model.read(cx);
        let has_repo = m.repo.is_some();
        let net = has_repo && m.job.is_none();
        let entries = m.selected_entries();
        let in_tree = m.commit_view.is_none();
        let push = match m.status.branch.ahead {
            0 => ts!("cmd-push").to_owned(),
            n => t!("git-push", n = n.to_string()),
        };
        let agent = crate::agents::console_agent(cx);
        let console: SharedString = if m.settings.console_open {
            t!("git-hide", short = (agent.short).to_string()).into()
        } else {
            agent.short.clone()
        };
        let console_tip = t!("git-console-in-this-repository-j", agent = (agent.name).to_string());
        // Words while they fit; then the first buttons, GitHub and the agent keep theirs;
        // then icons alone. A word gone moves to the button's tooltip.
        let words = |s: &str| s.chars().count() as f32 * 7.5;
        // The widths below hold the English words: other languages' may take more room.
        let translated = [
            ts!("find-open"),
            ts!("cmd-stage"),
            ts!("cmd-unstage"),
            ts!("dialogs-discard"),
            ts!("dialogs-delete"),
            ts!("cmd-refresh"),
            ts!("cmd-check-out"),
            ts!("git-new-branch"),
        ]
        .concat();
        let translated =
            (words(&translated) - words("OpenStageUnstageDiscardDeleteRefreshCheck Out…New Branch")).max(0.);
        let longer = words(&console) + words(&push) - words("Push") + translated;
        let (all_words, main_words) = (self.width >= 1222. + longer, self.width >= 820. + longer);
        let theme = m.settings.theme;
        let has_github = m.github_url.is_some();
        let github_tip = m.github_url.clone().unwrap_or_else(|| ts!("git-no-github-remote").into());
        let model = self.model.clone();
        let tool = |id: &'static str, g: Glyph, label: String, enabled: bool, tip: &'static str, action: Action| {
            let word = all_words || (main_words && matches!(id, "tb-open" | "tb-pull" | "tb-fetch" | "tb-push"));
            let tip = match (word, tip.is_empty()) {
                (true, _) => tip.to_owned(),
                (false, true) => label.trim_end_matches('…').to_owned(),
                (false, false) => format!("{}: {tip}", label.trim_end_matches('…')),
            };
            let b = look::glyph_button(id, g, if word { label } else { String::new() }, enabled, &p);
            let b = if tip.is_empty() {
                b
            } else {
                b.tooltip(move |w, cx| Tooltip::new(crate::keymap::shown(&tip)).build(w, cx))
            };
            b.when(enabled, |b| b.on_click(self.on_click(action)))
        };
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .py(px(6.))
            .bg(p.frame())
            .child(tool(
                "tb-open",
                Glyph::Open,
                ts!("find-open").into(),
                true,
                ts!("git-open-local-repository-o"),
                Action::PickFolder,
            ))
            .child(look::vseparator(&p))
            .child(tool(
                "tb-pull",
                Glyph::Pull,
                ts!("cmd-pull").into(),
                net,
                "git pull",
                Action::Pull(PullMode::Default),
            ))
            .child(tool(
                "tb-fetch",
                Glyph::Fetch,
                ts!("cmd-fetch").into(),
                net,
                "git fetch --all --prune",
                Action::Fetch,
            ))
            .child(tool(
                "tb-push",
                Glyph::Push,
                push,
                net,
                ts!("git-git-push-sets-upstream-on-first-push"),
                Action::Push,
            ))
            .child(look::vseparator(&p))
            .child(tool(
                "tb-stage",
                Glyph::Stage,
                ts!("cmd-stage").into(),
                in_tree && entries.iter().any(FileEntry::has_unstaged),
                "",
                Action::Stage(stage_paths(&entries)),
            ))
            .child(tool(
                "tb-unstage",
                Glyph::Unstage,
                ts!("cmd-unstage").into(),
                in_tree && entries.iter().any(FileEntry::has_staged),
                "",
                Action::Unstage(unstage_paths(&entries)),
            ))
            .child(tool(
                "tb-discard",
                Glyph::Discard,
                ts!("dialogs-discard").into(),
                in_tree && !entries.is_empty(),
                "",
                Action::AskDiscard(entries.clone()),
            ))
            .child(tool(
                "tb-trash",
                Glyph::Trash,
                ts!("dialogs-delete").into(),
                in_tree && entries.iter().any(on_disk),
                ts!("git-move-to-the-trash"),
                Action::AskDeleteFiles(entries.clone()),
            ))
            .child(look::vseparator(&p))
            .child(tool("tb-refresh", Glyph::Refresh, ts!("cmd-refresh").into(), has_repo, "F5 / ⌘R", Action::Refresh))
            .child(tool(
                "tb-checkout",
                Glyph::Switch,
                ts!("cmd-check-out").into(),
                has_repo,
                ts!("git-branch-tag-or-commit-o"),
                Action::ShowCheckout,
            ))
            .child(tool(
                "tb-branch",
                Glyph::Branch,
                ts!("git-new-branch").into(),
                has_repo,
                "",
                Action::ShowNewBranch(None),
            ))
            .child(div().flex_1())
            .child(Trigger(look::glyph_button("tb-theme", Glyph::Theme, "", true, &p)).dropdown_menu(
                move |mut menu, _, _| {
                    for choice in ThemeChoice::ALL {
                        let model = model.clone();
                        menu = menu.item(PopupMenuItem::new(choice.label()).checked(theme == choice).on_click(
                            move |_, _, cx| model.update(cx, |m, cx| m.handle(Action::SetTheme(choice), cx)),
                        ));
                    }
                    menu
                },
            ))
            .child(
                look::glyph_button("tb-github", Glyph::Web, if main_words { "GitHub" } else { "" }, has_github, &p)
                    .tooltip(move |w, cx| Tooltip::new(github_tip.clone()).build(w, cx))
                    .when(has_github, |b| b.on_click(self.on_click(Action::OpenGithub))),
            )
            .child(
                look::glyph_button("tb-claude", Glyph::Spark, if main_words { console } else { "".into() }, true, &p)
                    .tooltip(move |w, cx| Tooltip::new(crate::keymap::shown(&console_tip)).build(w, cx))
                    .on_click(self.on_click(Action::ToggleConsole)),
            )
            .into_any_element()
    }

    // ----- Left column -------------------------------------------------------------------

    fn is_open(&self, key: &str, default: bool) -> bool {
        default != self.toggled.contains(key)
    }

    /// egui's collapsing header: a triangle and the title; a click folds or unfolds.
    fn section(&self, key: &str, text: String, default: bool, cx: &mut Context<Self>) -> (bool, AnyElement) {
        let open = self.is_open(key, default);
        let p = palette(cx);
        let k = key.to_owned();
        let header = div()
            .id(SharedString::from(format!("section-{key}")))
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .h(px(crate::components::TREE_ROW_H))
            .mt(px(4.))
            .pl(px(2.))
            .cursor_pointer()
            .child(look::chevron(open, p.fg_dim))
            .child(crate::components::section_title(text, &p))
            .on_click(cx.listener(move |this, _, _, cx| {
                if !this.toggled.remove(&k) {
                    this.toggled.insert(k.clone());
                }
                cx.notify();
            }));
        (open, header.into_any_element())
    }

    fn branches(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let m = self.model.read(cx);
        let has_repo = m.repo.is_some();
        let idle = m.job.is_none();
        let detached = (m.status.branch.head.is_none() && has_repo).then(|| m.head_label());
        let branches = m.branches.clone();
        let tags = m.tags.clone();
        let mut rows: Vec<AnyElement> = Vec::new();
        if !has_repo {
            rows.push(weak(ts!("git-no-repository-open"), &p).into_any_element());
        }
        if let Some(label) = detached {
            rows.push(
                crate::components::tree_row("detached-head", RowState::default(), &p)
                    .pl(px(20.))
                    .child(crate::components::icon(crate::components::IconName::GitCommitHorizontal, 14., p.branch()))
                    .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(format!("HEAD ({label})")))
                    .into_any_element(),
            );
        }
        if has_repo {
            let (open, header) = self.section("local", ts!("git-local-branches").into(), true, cx);
            rows.push(header);
            if open {
                for b in branches.iter().filter(|b| b.kind == BranchKind::Local) {
                    rows.push(self.branch_row(b, &p, cx));
                }
            }
            let mut remotes: Vec<String> = branches.iter().filter_map(|b| b.remote.clone()).collect();
            remotes.dedup();
            for remote in remotes {
                let (open, header) = self.section(&format!("remote:{remote}"), remote.clone(), false, cx);
                rows.push(header);
                if open {
                    for b in branches.iter().filter(|b| b.remote.as_deref() == Some(remote.as_str())) {
                        rows.push(self.branch_row(b, &p, cx));
                    }
                }
            }
            if !tags.is_empty() {
                let (open, header) = self.section("tags", t!("git-tags", count = (tags.len()).to_string()), false, cx);
                rows.push(header);
                if open {
                    for t in &tags {
                        rows.push(self.tag_row(t, &p, cx));
                    }
                }
            }
        }
        let button = |id: &'static str, g: Glyph, tip: &'static str, enabled: bool, action: Action| {
            look::icon_button(id, g, tip, enabled, &p).when(enabled, |b| b.on_click(self.on_click(action)))
        };
        pane(&p)
            .debug_selector(|| "git-pane-branches".into())
            .flex_1()
            .min_h_0()
            .child(
                div()
                    .flex_none()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .child(title(ts!("git-branches")))
                    .child(div().flex_1())
                    .child(button("br-checkout", Glyph::Switch, ts!("git-check-out-o"), has_repo, Action::ShowCheckout))
                    .child(button(
                        "br-new",
                        Glyph::Branch,
                        ts!("dialogs-new-branch"),
                        has_repo,
                        Action::ShowNewBranch(None),
                    ))
                    .child(button("br-fetch", Glyph::Fetch, ts!("cmd-fetch"), has_repo && idle, Action::Fetch)),
            )
            .child(separator(&p))
            .child(div().id("branch-list").flex_1().min_h_0().flex().flex_col().overflow_y_scrollbar().children(rows))
            .into_any_element()
    }

    fn branch_row(&mut self, b: &Branch, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        // In a narrow column the branch's bold name says it is the current one.
        let room_for_head = self.fitted.is_none_or(|f| f.left >= 240.);
        let label = match b.kind {
            BranchKind::Local => b.name.clone(),
            BranchKind::Remote => b.local_name().to_owned(),
        };
        let upstream_note = match &b.upstream {
            Some(u) if b.upstream_gone => t!("git-upstream-gone", upstream = u.to_string()),
            Some(u) => format!(" → {u}"),
            None => String::new(),
        };
        let tip: SharedString = t!(
            "git-double-click-to-check-out",
            b = (b.name).to_string(),
            u = upstream_note,
            target = (b.target).to_string(),
            subject = (b.subject).to_string()
        )
        .into();
        let key = format!("{:?}:{}", b.kind, b.name);
        let hovered = self.hovered.as_deref() == Some(key.as_str());
        let delete_label = match b.kind {
            BranchKind::Local => ts!("git-delete").to_owned(),
            BranchKind::Remote => t!("git-delete-from", remote = (b.remote.as_deref().unwrap_or("remote")).to_string()),
        };
        let checkout_label = match b.kind {
            BranchKind::Local => ts!("dialogs-check-out-3").to_owned(),
            BranchKind::Remote => t!("git-check-out-as-local", local_name = (b.local_name()).to_string()),
        };
        let (b1, b2, b3) = (b.clone(), b.clone(), b.clone());
        let model = self.model.clone();
        let hover_key = key.clone();
        let trash_tip =
            if b.kind == BranchKind::Local { ts!("git-delete-branch") } else { ts!("git-delete-from-the-remote") };
        let head_ink = if b.is_head { p.fg } else { mix(p.fg, 0.8, p.fg_dim) };
        let (ahead, behind, gone) = (b.ahead, b.behind, b.upstream_gone);
        // Where a local branch pushes and pulls: just the remote when the names match. A
        // deleted upstream stays shown, struck out beside a cloud-off, so the broken link
        // is plain: the branch is local only now.
        let tracks = b.upstream.as_ref().filter(|_| b.kind == BranchKind::Local).map(|u| match u.split_once('/') {
            Some((remote, name)) if name == b.name => remote.to_owned(),
            _ => u.clone(),
        });
        let current = self.model.read(cx).status.branch.head.clone().unwrap_or_else(|| "HEAD".into());
        let can_fast_forward = tracks.is_some() && !gone && behind > 0 && ahead == 0;
        crate::components::tree_row(SharedString::from(format!("branch-{key}")), RowState::default(), p)
            .pl(px(20.))
            .on_hover(cx.listener(move |this, on: &bool, _, cx| {
                this.hovered = on.then(|| hover_key.clone());
                cx.notify();
            }))
            .child(crate::components::icon(
                if b.kind == BranchKind::Local {
                    crate::components::IconName::GitBranch
                } else {
                    crate::components::IconName::Cloud
                },
                14.,
                if b.is_head { p.branch() } else { p.fg_dim },
            ))
            .child(
                div()
                    .id("label")
                    .h_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .gap(px(6.))
                    .cursor_pointer()
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .child(
                        div()
                            .min_w_0()
                            .overflow_hidden()
                            .text_ellipsis()
                            .text_color(head_ink)
                            .when(b.is_head, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(label),
                    )
                    .when_some(tracks, |d, to| {
                        d.child(
                            div()
                                .flex_none()
                                .flex()
                                .items_center()
                                .gap(px(3.))
                                .debug_selector(|| if gone { "branch-upstream-gone" } else { "branch-upstream" }.into())
                                .child(crate::components::icon(
                                    if gone {
                                        crate::components::IconName::CloudOff
                                    } else {
                                        crate::components::IconName::Cloud
                                    },
                                    11.,
                                    if gone { p.warn } else { p.fg_dim },
                                ))
                                .child(crate::components::dim(to, p).when(gone, |d| d.line_through())),
                        )
                    })
                    .when(ahead > 0, |d| d.child(crate::components::dim(format!("↑{ahead}"), p)))
                    .when(behind > 0, |d| d.child(crate::components::dim(format!("↓{behind}"), p)))
                    .when(b.is_head && room_for_head, |d| {
                        d.child(crate::components::badge("HEAD", crate::components::Tone::Git, p))
                    })
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        if e.click_count() == 2 && !b1.is_head {
                            this.send(Action::RequestCheckout((&b1).into()), cx);
                        }
                    }))
                    .context_menu(move |menu, _, _| {
                        let b = b2.clone();
                        let send = |a: Action| {
                            let model = model.clone();
                            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                let a = a.clone();
                                model.update(cx, |m, cx| m.handle(a, cx))
                            }
                        };
                        use crate::components::{IconName as I, menu_icon};
                        let item = |label: String, icon: I, enabled: bool, a: Action| {
                            PopupMenuItem::new(label).icon(menu_icon(icon)).disabled(!enabled).on_click(send(a))
                        };
                        let local = b.kind == BranchKind::Local;
                        let here = StartPoint { label: b.name.clone(), rev: b.name.clone() };
                        let head = current.clone();
                        let mut menu = menu
                            .item(item(
                                checkout_label.clone(),
                                I::ArrowRightLeft,
                                !b.is_head,
                                Action::RequestCheckout((&b).into()),
                            ))
                            .item(item(
                                ts!("git-create-branch-from-here").into(),
                                I::GitBranch,
                                true,
                                Action::ShowNewBranch(Some(here.clone())),
                            ))
                            .separator()
                            .item(item(
                                t!("git-merge-into", head = head.clone()),
                                I::GitMerge,
                                !b.is_head,
                                Action::Merge(b.name.clone()),
                            ))
                            .item(item(
                                t!("git-rebase-onto-here", head = head.clone()),
                                I::GitCompare,
                                !b.is_head,
                                Action::Rebase(b.name.clone()),
                            ));
                        if local {
                            menu = menu
                                .item(item(
                                    ts!("git-fast-forward-to-upstream").into(),
                                    I::ArrowDownToLine,
                                    can_fast_forward,
                                    Action::FastForward(b.name.clone()),
                                ))
                                .separator()
                                .item(item(
                                    ts!("cmd-push").into(),
                                    I::ArrowUp,
                                    true,
                                    Action::PushBranch(b.name.clone()),
                                ))
                                .item(item(
                                    ts!("git-push-to").into(),
                                    I::Send,
                                    true,
                                    Action::ShowPushTo(b.name.clone()),
                                ));
                        }
                        menu = menu
                            .separator()
                            .item(item(
                                t!("git-reset-to-here", head = head.clone()),
                                I::RotateCcw,
                                !b.is_head,
                                Action::AskReset(here.clone()),
                            ))
                            .when(local, |m| {
                                m.item(item(
                                    ts!("git-rename").into(),
                                    I::Pencil,
                                    true,
                                    Action::ShowRenameBranch(b.name.clone()),
                                ))
                            })
                            .item(item(delete_label.clone(), I::Trash, !b.is_head, Action::AskDeleteBranch(b.clone())));
                        if local {
                            menu = menu
                                .separator()
                                .item(item(
                                    ts!("git-set-tracked-branch").into(),
                                    I::Link,
                                    true,
                                    Action::ShowSetUpstream(b.name.clone()),
                                ))
                                .item(item(
                                    ts!("git-stop-tracking").into(),
                                    I::Unlink,
                                    b.upstream.is_some(),
                                    Action::UnsetUpstream(b.name.clone()),
                                ));
                        }
                        menu.separator()
                            .item(item(
                                ts!("git-show-last-commit").into(),
                                I::GitCommitHorizontal,
                                true,
                                Action::ShowCommit(b.full_ref.clone()),
                            ))
                            .item(item(ts!("git-copy-name").into(), I::Copy, true, Action::Copy(b.name.clone())))
                    }),
            )
            .child(div().flex_1())
            .when(hovered && !b.is_head, |d| {
                d.child(
                    look::icon_button("trash", Glyph::Trash, trash_tip, true, p).on_click(
                        cx.listener(move |this, _, _, cx| this.send(Action::AskDeleteBranch(b3.clone()), cx)),
                    ),
                )
            })
            .into_any_element()
    }

    fn tag_row(&mut self, t: &Tag, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let tip: SharedString = t!(
            "git-double-click-to-check-out-detached",
            target = (t.target).to_string(),
            subject = (t.subject).to_string(),
            date = (t.date).to_string()
        )
        .into();
        let target = CheckoutTarget::Tag(t.name.clone());
        let (t1, name) = (target.clone(), t.name.clone());
        let model = self.model.clone();
        crate::components::tree_row(SharedString::from(format!("tag-row-{}", t.name)), RowState::default(), p)
            .pl(px(20.))
            .child(crate::components::icon(crate::components::IconName::Tag, 14., p.fg_dim))
            .child(
                div()
                    .id(SharedString::from(format!("tag-{}", t.name)))
                    .h_full()
                    .min_w_0()
                    .flex()
                    .items_center()
                    .cursor_pointer()
                    .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                    .child(t.name.clone())
                    .on_click(cx.listener(move |this, e: &ClickEvent, _, cx| {
                        if e.click_count() == 2 {
                            this.send(Action::RequestCheckout(t1.clone()), cx);
                        }
                    }))
                    .context_menu(move |menu, _, _| {
                        let send = |a: Action| {
                            let model = model.clone();
                            move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                let a = a.clone();
                                model.update(cx, |m, cx| m.handle(a, cx))
                            }
                        };
                        let start = StartPoint {
                            label: t!("git-tag", name = name.to_string()),
                            rev: format!("refs/tags/{name}"),
                        };
                        menu.item(
                            PopupMenuItem::new(ts!("git-check-out-detached"))
                                .icon(crate::components::menu_icon(crate::components::IconName::ArrowRightLeft))
                                .on_click(send(Action::RequestCheckout(target.clone()))),
                        )
                        .item(
                            PopupMenuItem::new(ts!("git-create-branch-from-tag"))
                                .icon(crate::components::menu_icon(crate::components::IconName::GitBranch))
                                .on_click(send(Action::ShowNewBranch(Some(start)))),
                        )
                        .separator()
                        .item(
                            PopupMenuItem::new(ts!("git-copy-name"))
                                .icon(crate::components::menu_icon(crate::components::IconName::Copy))
                                .on_click(send(Action::Copy(name.clone()))),
                        )
                    }),
            )
            .into_any_element()
    }

    // ----- Working tree ------------------------------------------------------------------

    fn files(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let m = self.model.read(cx);
        let summary = t!(
            "git-changed-staged",
            count = ((m.status.files.len()) as u64),
            staged_count = ((m.status.staged_count()) as u64)
        );
        let files_w = self.fitted.map_or(f32::MAX, |f| f.middle - f.commit);
        let dir = m.dir_filter.clone();
        let clean = m.status.files.is_empty();
        let clean_text = match &m.status.branch.head {
            Some(head) => t!("git-nothing-to-commit-on", head = head.to_string()),
            None => ts!("git-nothing-to-commit").to_owned(),
        };
        let rows: Vec<FileEntry> = m.visible_files().into_iter().cloned().collect();
        let selected = m.selected.clone();
        let (by, asc) = m.sort;
        let root = m.repo.as_ref().map(|r| r.root().to_owned());
        let model = self.model.clone();
        let header = div()
            .flex_none()
            .h(px(22.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(title(ts!("panels-files")))
            .when(files_w >= 340., |d| d.child(weak(summary, &p)))
            .when_some(dir, |d, dir| {
                d.child(
                    look::small_button(
                        "dir-chip",
                        crate::components::IconName::FolderX,
                        t!("git-in", dir = dir.to_string()),
                        &p,
                    )
                    .tooltip(|w, cx| Tooltip::new(ts!("git-show-all-files")).build(w, cx))
                    .on_click(self.on_click(Action::FilterDir(None))),
                )
            })
            .child(div().flex_1())
            .child(look::field(&self.filter, true, Some(220.), &p).flex_shrink(1.).min_w(px(80.)));
        let body = if clean {
            look::art_note(snout_core::art::clean(), ts!("git-the-working-tree-is-clean"), clean_text, cx)
        } else {
            let sorts = [SortColumn::Name, SortColumn::State, SortColumn::Directory];
            let sorted = sorts.iter().position(|c| *c == by).map(|i| (i, asc));
            let header = table_header(
                "files-head",
                &self.file_columns,
                sorted,
                Some(Rc::new({
                    let model = self.model.clone();
                    move |i: usize, _: &mut Window, cx: &mut App| model.update(cx, |m, cx| m.sort_by(sorts[i], cx))
                })),
                cx,
            );
            let widths = self.file_columns.read(cx).shown();
            let tight_pills = widths[1].is_some_and(|w| w < 130.);
            let no_directory = widths[2] == Some(0.);
            let focused = self.focused.0;
            let lead = m.anchor.clone();
            let view = cx.entity().downgrade();
            let list = uniform_list("files", rows.len(), move |range, _, cx| {
                range
                    .map(|i| {
                        let f = &rows[i];
                        let is_selected = selected.contains(&f.path);
                        let entries: Vec<FileEntry> =
                            if is_selected { model.read(cx).selected_entries() } else { vec![f.clone()] };
                        let (model, root) = (model.clone(), root.clone());
                        let (path, f2) = (f.path.clone(), f.clone());
                        let conflicted = f.conflicted;
                        let cells = vec![
                            file_label(f.file_name().to_owned(), &p).into_any_element(),
                            if tight_pills {
                                tight_state_pills(&file_pills(f), &p)
                            } else {
                                state_pills(&file_pills(f), &p)
                            }
                            .into_any_element(),
                            path_text(("file-dir", i), f.directory().to_owned(), p.fg_dim).into_any_element(),
                        ];
                        let state = RowState::new(is_selected, focused).lead(lead.as_deref() == Some(f.path.as_str()));
                        let full_path = f.path.clone();
                        // A long name is cut short: the tooltip tells such files apart.
                        let cut_short = no_directory || f.file_name().chars().count() > 30;
                        table_row(("file", i), state, &widths, cells, &p)
                            .debug_selector(move || format!("file-row-{i}"))
                            .when(cut_short, |r| r.tooltip(move |w, cx| Tooltip::new(full_path.clone()).build(w, cx)))
                            .on_click({
                                let (model, view) = (model.clone(), view.clone());
                                move |e: &ClickEvent, window, cx| {
                                    let mods = e.modifiers();
                                    // A double click: the file's diff in a window, whole; a
                                    // conflicted file in the conflict solver.
                                    if e.click_count() == 2 && !mods.shift && !mods.platform {
                                        let _ = view.update(cx, |g, cx| {
                                            if conflicted {
                                                g.open_conflict_window(Some(path.clone()), window, cx)
                                            } else {
                                                g.open_diff_window(&path, window, cx)
                                            }
                                        });
                                        return;
                                    }
                                    model.update(cx, |m, cx| m.click_file(&path, mods.shift, mods.platform, cx));
                                }
                            })
                            .on_mouse_down(MouseButton::Right, {
                                let model = model.clone();
                                let path = f2.path.clone();
                                move |_, _, cx| {
                                    // A right click on an unselected file selects it first.
                                    if !model.read(cx).selected.contains(&path) {
                                        model.update(cx, |m, cx| m.click_file(&path, false, false, cx));
                                    }
                                }
                            })
                            .context_menu(move |menu, window, cx| {
                                let send = |a: Action| {
                                    let model = model.clone();
                                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                        let a = a.clone();
                                        model.update(cx, |m, cx| m.handle(a, cx))
                                    }
                                };
                                let conflicts: Vec<String> =
                                    entries.iter().filter(|e| e.conflicted).map(|e| e.path.clone()).collect();
                                let menu = match conflicts.first() {
                                    Some(first) => menu
                                        .item(
                                            PopupMenuItem::new(ts!("git-resolve-conflict"))
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::GitMerge,
                                                ))
                                                .on_click(send(Action::ResolveConflicts(Some(first.clone())))),
                                        )
                                        .item(
                                            PopupMenuItem::new(ts!("conflict-resolve-with-ai"))
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::Sparkles,
                                                ))
                                                .on_click(send(Action::ResolveWithAgent)),
                                        )
                                        .separator(),
                                    None => menu,
                                };
                                let mut menu = menu
                                    .item(
                                        PopupMenuItem::new(ts!("cmd-stage"))
                                            .icon(crate::components::menu_icon(crate::components::IconName::Plus))
                                            .disabled(!entries.iter().any(FileEntry::has_unstaged))
                                            .on_click(send(Action::Stage(stage_paths(&entries)))),
                                    )
                                    .item(
                                        PopupMenuItem::new(ts!("cmd-unstage"))
                                            .icon(crate::components::menu_icon(crate::components::IconName::Minus))
                                            .disabled(!entries.iter().any(FileEntry::has_staged))
                                            .on_click(send(Action::Unstage(unstage_paths(&entries)))),
                                    )
                                    .item(
                                        PopupMenuItem::new(ts!("git-discard"))
                                            .icon(crate::components::menu_icon(crate::components::IconName::Undo2))
                                            .on_click(send(Action::AskDiscard(entries.clone()))),
                                    )
                                    .item(
                                        PopupMenuItem::new(ts!("git-delete"))
                                            .icon(crate::components::menu_icon(crate::components::IconName::Trash))
                                            .disabled(!entries.iter().any(on_disk))
                                            .on_click(send(Action::AskDeleteFiles(entries.clone()))),
                                    );
                                // Add to .gitignore: the untracked files (a rule leaves a
                                // tracked file tracked), by name, folder or extension.
                                let untracked: Vec<String> =
                                    entries.iter().filter(|e| e.is_untracked()).map(|e| e.path.clone()).collect();
                                let rules = snout_core::ignore_rules(&untracked);
                                if rules.is_empty() {
                                    menu = menu.item(
                                        PopupMenuItem::new(ts!("git-add-to-gitignore"))
                                            .icon(crate::components::menu_icon(crate::components::IconName::EyeOff))
                                            .disabled(true),
                                    );
                                } else {
                                    let model = model.clone();
                                    menu = menu.submenu_with_icon(
                                        Some(crate::components::menu_icon(crate::components::IconName::EyeOff)),
                                        ts!("git-add-to-gitignore"),
                                        window,
                                        cx,
                                        move |sub, _, _| {
                                            rules.iter().fold(sub, |sub, r| {
                                                let (model, pattern) = (model.clone(), r.pattern.clone());
                                                sub.item(PopupMenuItem::new(r.label.clone()).on_click(
                                                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                                        let a = Action::AddToGitignore(pattern.clone());
                                                        model.update(cx, |m, cx| m.handle(a, cx))
                                                    },
                                                ))
                                            })
                                        },
                                    );
                                }
                                menu = menu.separator();
                                if let Some(root) = &root {
                                    // The file in a tab of this window's editor; the
                                    // repository stays as it is, the project too.
                                    menu = menu
                                        .item(
                                            PopupMenuItem::new(ts!("git-open-in-editor"))
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::SquarePen,
                                                ))
                                                .disabled(!on_disk(&f2))
                                                .on_click(send(Action::OpenFile(root.join(&f2.path), None))),
                                        )
                                        .item(
                                            PopupMenuItem::new(ts!("cmd-show-history"))
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::FileClock,
                                                ))
                                                .on_click(send(Action::ShowHistory(root.join(&f2.path)))),
                                        )
                                        .item(
                                            PopupMenuItem::new(crate::platform::reveal())
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::FolderOpen,
                                                ))
                                                .on_click(send(Action::Reveal(root.join(&f2.path)))),
                                        )
                                        .item(
                                            PopupMenuItem::new(ts!("cmd-open-in-external-terminal"))
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::SquareTerminal,
                                                ))
                                                .on_click(send(Action::OpenInTerminal(root.join(&f2.path)))),
                                        );
                                }
                                menu.item(
                                    PopupMenuItem::new(ts!("projects-copy-path"))
                                        .icon(crate::components::menu_icon(crate::components::IconName::Copy))
                                        .on_click(send(Action::Copy(f2.path.clone()))),
                                )
                            })
                            .into_any_element()
                    })
                    .collect()
            })
            .track_scroll(&self.files_scroll)
            .flex_1();
            let focus = self.files_focus.clone();
            table(header, scrolled("files", list, &self.files_scroll))
                .track_focus(&self.files_focus)
                .on_mouse_down(MouseButton::Left, move |_, window, cx| focus.focus(window, cx))
                .on_mouse_down(MouseButton::Right, {
                    let focus = self.files_focus.clone();
                    move |_, window, cx| focus.focus(window, cx)
                })
                .into_any_element()
        };
        pane(&p)
            .debug_selector(|| "git-pane-files".into())
            .child(header)
            .child(separator(&p))
            .child(body)
            .into_any_element()
    }

    fn commit_box(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let m = self.model.read(cx);
        let scope = m.commit_scope();
        let has_changes = m.repo.is_some() && scope != snout_core::Scope::Nothing;
        let drafting = m.drafting();
        let agent = crate::agents::console_agent(cx).short;
        let waiting: SharedString = if m.draft.as_ref().is_some_and(|d| d.asking) {
            ts!("git-see-console").into()
        } else {
            ts!("git-writing").into()
        };
        let can_commit = m.can_commit();
        let amend = m.amend;
        let has_log = !m.log.is_empty();
        let draft_tip: SharedString = if has_changes {
            t!(
                "git-writes-the-message-from-building-on-anything-you",
                agent = agent.to_string(),
                what = crate::core_text::scope_what(&scope)
            )
            .into()
        } else {
            ts!("git-nothing-to-commit").into()
        };
        let commit_tip: SharedString =
            crate::keymap::shown(&t!("git-commits", what = crate::core_text::scope_what(&scope))).into();
        let header = div()
            .flex_none()
            .h(px(22.))
            .flex()
            .items_center()
            .gap(px(6.))
            .child(title(ts!("cmd-commit")))
            .child(div().flex_1())
            .when(drafting, |d| {
                d.child(div().min_w_0().truncate().text_size(px(11.5)).text_color(p.fg_dim).child(waiting))
                    .child(Spinner::new().xsmall())
                    .child(
                        look::chip_button("stop-draft", Glyph::Close, ts!("cmd-stop"), true, &p)
                            .on_click(self.on_click(Action::CancelDraft)),
                    )
            })
            .when(!drafting, |d| {
                d.child(
                    look::chip_button("draft", Glyph::Spark, ts!("git-draft"), has_changes, &p)
                        .tooltip(move |w, cx| Tooltip::new(draft_tip.clone()).build(w, cx))
                        .when(has_changes, |b| b.on_click(self.on_click(Action::DraftMessage))),
                )
            });
        let message = div().flex_1().min_h_0().overflow_hidden().p(px(8.)).child(
            div()
                .size_full()
                .bg(p.input)
                .border_1()
                .border_color(mix(p.fg, 0.08, p.button))
                .rounded(px(6.))
                .child(Textarea::new(&self.message).appearance(false).small().h_full().text_size(px(BODY))),
        );
        // In a very narrow box the words give way to the buttons.
        let tiny = self.fitted.is_some_and(|f| f.commit < 200.);
        let amend_box = look::checkbox(
            "amend",
            if tiny { ts!("git-amend") } else { ts!("git-amend-last-commit") },
            amend,
            has_log,
            &p,
        );
        let amend_box = amend_box.when(has_log, |c| {
            c.on_click(cx.listener(move |this, _, _, cx| this.model.update(cx, |m, cx| m.set_amend(!amend, cx))))
        });
        let commit = div()
            .flex_1()
            .flex()
            .items_center()
            .justify_end()
            .gap(px(8.))
            .when(!tiny, |d| d.child(weak(crate::core_text::scope_label(&scope), &p)))
            .child(
                look::primary_button("commit", crate::components::IconName::Check, ts!("cmd-commit"), can_commit, &p)
                    .tooltip(move |w, cx| Tooltip::new(commit_tip.clone()).build(w, cx))
                    .when(can_commit, |b| b.on_click(self.on_click(Action::Commit))),
            );
        // Side by side when there is room, the button under the checkbox when not.
        let actions = if self.narrow_commit {
            div()
                .flex_none()
                .px(px(8.))
                .flex()
                .flex_col()
                .gap(px(5.))
                .child(div().h(px(22.)).flex().items_center().child(amend_box))
                .child(div().h(px(32.)).flex().child(commit))
        } else {
            div().flex_none().h(px(32.)).px(px(8.)).flex().items_center().gap(px(8.)).child(amend_box).child(commit)
        };
        pane(&p)
            .debug_selector(|| "git-pane-commit".into())
            .child(header)
            .child(separator(&p))
            .child(message)
            // egui draws a hairline over the panel holding the checkbox and the button.
            .child(div().flex_none().h(px(1.)).bg(p.border))
            .child(actions)
            .into_any_element()
    }

    /// About how wide the words beside the Commit button are.
    fn commit_scope_width(&self, cx: &App) -> f32 {
        let scope = self.model.read(cx).commit_scope();
        crate::core_text::scope_label(&scope).chars().count() as f32 * 7.5
    }

    fn changes(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let m = self.model.read(cx);
        let base = m.settings.diff_base;
        let empty = if m.selected.len() > 1 {
            t!("git-files-selected", count = (m.selected.len()).to_string())
        } else {
            ts!("git-select-a-file-to-see-its-changes").to_owned()
        };
        let model = self.model.clone();
        let compare = Trigger(
            div()
                .id("compare")
                .flex_none()
                .h(px(22.))
                .px(px(8.))
                .flex()
                .items_center()
                .gap(px(6.))
                .rounded(px(6.))
                .bg(p.button)
                .border_1()
                .border_color(mix(p.fg, 0.08, p.button))
                .cursor_pointer()
                .whitespace_nowrap()
                .child(crate::core_text::diff_base(base))
                .child(look::disclosure(true, p.fg)),
        )
        .dropdown_menu(move |mut menu, _, _| {
            for b in DiffBase::ALL {
                let model = model.clone();
                menu = menu.item(
                    PopupMenuItem::new(crate::core_text::diff_base(b))
                        .checked(b == base)
                        .on_click(move |_, _, cx| model.update(cx, |m, cx| m.set_diff_base(b, cx))),
                );
            }
            menu
        });
        let header = div()
            .flex_none()
            .h(px(22.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(title(ts!("git-changes")))
            .child(diff_title(m.diff.as_ref(), &p))
            .child(div().flex_1())
            .child(compare)
            .child(look::vseparator(&p))
            .child(diff_controls(&self.model, self.middle_w < DIFF_WORDS_W, cx));
        let short = self.rows.is_some_and(|r| r.changes < ART_LEAST_H);
        let body = if base == DiffBase::HeadToIndex && m.status.staged_count() == 0 && m.diff.is_none() {
            pane_note(
                short,
                snout_core::art::spots::nothing_staged(),
                ts!("git-nothing-staged"),
                ts!("git-stage-files-to-see-what-the-next-commit"),
                cx,
            )
        } else {
            let sbs = m.settings.side_by_side;
            let layout = shown_layout(m.diff.as_ref());
            let raw = diff_body(
                "diff-lines",
                m.diff.as_ref(),
                crate::core_text::diff_sides(base),
                sbs,
                &empty,
                short,
                self.diff_sel_for("diff-lines", layout.as_ref(), sbs),
                &self.diff_scroll,
                cx,
            );
            self.diff_area("diff-lines", layout, sbs, raw, cx)
        };
        pane(&p)
            .debug_selector(|| "git-pane-changes".into())
            .child(header)
            .child(separator(&p))
            .child(body)
            .into_any_element()
    }

    // ----- Journal -----------------------------------------------------------------------

    fn journal(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let tab = self.bottom;
        let m = self.model.read(cx);
        let history = m.file_history.clone();
        // Only where it fits beside the tabs.
        let hint = m.commit_view.is_none() && history.is_none() && !m.log.is_empty() && self.middle_w > 836.;
        let tabs = div()
            .flex_none()
            .h(px(22.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(
                look::toggle(
                    "tab-journal",
                    crate::components::IconName::NotebookText,
                    ts!("git-journal"),
                    tab == BottomTab::Journal,
                    &p,
                )
                .on_click(cx.listener(|this, _, _, cx| {
                    this.bottom = BottomTab::Journal;
                    cx.notify();
                })),
            )
            .child(
                look::toggle(
                    "tab-output",
                    crate::components::IconName::SquareTerminal,
                    ts!("cmd-output"),
                    tab == BottomTab::Output,
                    &p,
                )
                .debug_selector(|| "tab-output".into())
                .on_click(cx.listener(|this, _, _, cx| {
                    this.bottom = BottomTab::Output;
                    cx.notify();
                })),
            )
            .child(div().flex_1())
            .when(tab == BottomTab::Journal, |d| {
                d.when(hint, |d| d.child(weak(ts!("git-click-a-commit-to-see-what-it-changed"), &p)))
                    .when_some(history.as_ref(), |d, h| {
                        let path = h.path.clone();
                        d.child(
                            look::small_button(
                                "history-chip",
                                crate::components::IconName::FileClock,
                                t!("git-history-of", name = h.name().to_string()),
                                &p,
                            )
                            .debug_selector(|| "history-chip".into())
                            .tooltip(move |w, cx| {
                                Tooltip::new(t!("git-history-of-tooltip", path = path.clone())).build(w, cx)
                            })
                            .on_click(self.on_click(Action::CloseHistory)),
                        )
                    })
                    .child(look::field(&self.journal_filter, true, Some(240.), &p).flex_shrink(1.).min_w(px(80.)))
            })
            .when(tab == BottomTab::Output, |d| {
                d.child(
                    look::small_button("clear-output", crate::components::IconName::Eraser, ts!("tabs-clear"), &p)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.model.update(cx, |m, cx| {
                                m.output.clear();
                                cx.notify();
                            })
                        })),
                )
            });
        let body = match tab {
            BottomTab::Output => {
                div()
                    .id("output")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scrollbar()
                    .font_family(look::mono_font(cx))
                    .text_size(px(MONO_SIZE))
                    .children(m.output.iter().map(|l| {
                        div().text_color(if l.error { p.error } else { p.fg }).child(look::text(l.text.clone()))
                    }))
                    .into_any_element()
            }
            BottomTab::Journal if history.as_ref().is_some_and(|h| !h.loading && h.commits.is_empty()) => pane_note(
                self.rows.is_some_and(|r| r.journal < ART_LEAST_H),
                snout_core::art::seed(),
                ts!("git-no-commits-changed-it"),
                ts!("git-it-is-not-committed-yet"),
                cx,
            ),
            BottomTab::Journal if history.is_none() && m.log.is_empty() => pane_note(
                self.rows.is_some_and(|r| r.journal < ART_LEAST_H),
                snout_core::art::seed(),
                ts!("git-no-commits-yet"),
                ts!("git-stage-some-files-and-make-the-first-one"),
                cx,
            ),
            BottomTab::Journal => self.journal_table(cx),
        };
        pane(&p)
            .debug_selector(|| "git-pane-journal".into())
            .child(tabs)
            .child(separator(&p))
            .child(body)
            .into_any_element()
    }

    fn journal_table(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let m = self.model.read(cx);
        let rows = m.journal_rows();
        // Lanes only mean something over the whole history, so a filter (or a file's history)
        // hides them.
        let show_graph = m.file_history.is_none() && rows.len() == m.log.len();
        let graph_w = if show_graph { snout_core::graph::lane_count(&m.graph) as f32 * LANE_W + 8.0 } else { 14.0 };
        let log = Rc::new(m.journal_log().to_vec());
        let graph = Rc::new(m.graph.clone());
        let shown = m.commit_view.as_ref().and_then(|v| v.id()).map(str::to_owned);
        let model = self.model.clone();
        self.journal_columns.update(cx, |c, _| c.fit(0, graph_w));
        let columns = self.journal_columns.read(cx).shown();
        let focused = self.focused.2;
        // A commit picked elsewhere (an editor's annotations) scrolls into sight.
        if shown != self.journal_shown {
            self.journal_shown = shown.clone();
            if let Some(k) = shown.as_ref().and_then(|id| rows.iter().position(|&i| &log[i].id == id)) {
                self.journal_scroll.scroll_to_item(k, gpui::ScrollStrategy::Center);
            }
        }
        let mono = look::mono_font(cx);
        let list = uniform_list("journal", rows.len(), move |range, _, _| {
            range
                .map(|k| {
                    let i = rows[k];
                    let c = &log[i];
                    let is_head = c.refs.iter().any(|r| r == "HEAD" || r.starts_with("HEAD -> "));
                    let selected = shown.as_deref() == Some(c.id.as_str());
                    let (row, unpushed) = (graph.get(i).cloned().unwrap_or_default(), c.unpushed);
                    let (id, summary, short) = (c.id.clone(), c.summary.clone(), c.short_id.clone());
                    let model = model.clone();
                    let lanes = canvas(
                        |_, _, _| {},
                        move |bounds, _, window, _| {
                            // Over the row's frame too, so the lanes run on from row to row.
                            let bounds = Bounds::new(
                                point(bounds.origin.x, bounds.origin.y - px(1.)),
                                gpui::size(bounds.size.width, bounds.size.height + px(2.)),
                            );
                            if show_graph {
                                paint_graph(bounds, &row, unpushed, is_head, &p, window);
                            } else if unpushed {
                                let c = bounds.center();
                                let b = Bounds::new(point(c.x - px(3.5), c.y - px(3.5)), gpui::size(px(7.), px(7.)));
                                window.paint_quad(quad(
                                    b,
                                    px(3.5),
                                    p.ill_accent,
                                    px(0.),
                                    p.ill_accent,
                                    BorderStyle::Solid,
                                ));
                            }
                        },
                    )
                    .size_full();
                    let cells =
                        vec![
                            lanes.into_any_element(),
                            div()
                                .flex()
                                .items_center()
                                .min_w_0()
                                .w_full()
                                .gap(px(8.))
                                // A long branch must not push the message out: two refs at most,
                                // each cut short, and the message keeps some of the row.
                                .when(!c.refs.is_empty(), |d| {
                                    d.child(
                                        div()
                                            .flex()
                                            .flex_shrink(1.)
                                            .min_w_0()
                                            .items_center()
                                            .gap(px(4.))
                                            .overflow_hidden()
                                            .children(c.refs.iter().take(2).map(|r| {
                                                look::ref_badge(r, &p).flex_shrink(1.).min_w_0().max_w(px(150.))
                                            }))
                                            .when(c.refs.len() > 2, |d| {
                                                d.child(
                                                    div()
                                                        .flex_none()
                                                        .text_color(p.fg_dim)
                                                        .child(format!("+{}", c.refs.len() - 2)),
                                                )
                                            }),
                                    )
                                })
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w(px(if c.refs.is_empty() { 0. } else { 90. }))
                                        .truncate()
                                        .child(c.summary.clone()),
                                )
                                .into_any_element(),
                            crate::components::dim(c.author.clone(), &p).into_any_element(),
                            crate::components::dim(c.date.clone(), &p).into_any_element(),
                            div()
                                .font_family(mono.clone())
                                .text_size(px(MONO_SIZE - 1.))
                                .text_color(p.fg_dim)
                                .child(c.short_id.clone())
                                .into_any_element(),
                        ];
                    table_row(("commit", k), RowState::new(selected, focused), &columns, cells, &p)
                        .on_click({
                            let model = model.clone();
                            move |_, _, cx| {
                                if !selected {
                                    model.update(cx, |m, cx| {
                                        if let Some(a) = m.journal_action(i) {
                                            m.handle(a, cx)
                                        }
                                    });
                                }
                            }
                        })
                        .context_menu(move |menu, _, _| {
                            let send = |a: Action| {
                                let model = model.clone();
                                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                    let a = a.clone();
                                    model.update(cx, |m, cx| m.handle(a, cx))
                                }
                            };
                            let start = StartPoint { label: format!("{short} {summary}"), rev: id.clone() };
                            menu.item(
                                PopupMenuItem::new(ts!("git-show-changes"))
                                    .icon(crate::components::menu_icon(crate::components::IconName::FileDiff))
                                    .on_click(send(Action::ShowCommit(id.clone()))),
                            )
                            .separator()
                            .item(
                                PopupMenuItem::new(ts!("git-check-out-this-commit-detached"))
                                    .icon(crate::components::menu_icon(crate::components::IconName::ArrowRightLeft))
                                    .on_click(send(Action::RequestCheckout(CheckoutTarget::Commit(id.clone())))),
                            )
                            .item(
                                PopupMenuItem::new(ts!("git-create-branch-here"))
                                    .icon(crate::components::menu_icon(crate::components::IconName::GitBranch))
                                    .on_click(send(Action::ShowNewBranch(Some(start)))),
                            )
                            .separator()
                            .item(
                                PopupMenuItem::new(ts!("git-copy-sha"))
                                    .icon(crate::components::menu_icon(crate::components::IconName::Copy))
                                    .on_click(send(Action::Copy(id.clone()))),
                            )
                            .item(
                                PopupMenuItem::new(ts!("git-copy-message"))
                                    .icon(crate::components::menu_icon(crate::components::IconName::Copy))
                                    .on_click(send(Action::Copy(summary.clone()))),
                            )
                        })
                        .into_any_element()
                })
                .collect()
        })
        .track_scroll(&self.journal_scroll)
        .flex_1();
        let focus = self.journal_focus.clone();
        table(
            table_header("journal-head", &self.journal_columns, None, None, cx),
            scrolled("journal", list, &self.journal_scroll),
        )
        .track_focus(&self.journal_focus)
        .on_any_mouse_down(move |_, window, cx| focus.focus(window, cx))
        .into_any_element()
    }

    // ----- Commit view -------------------------------------------------------------------

    fn commit_view(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let model = self.model.clone();
        let m = self.model.read(cx);
        let Some(view) = &m.commit_view else { return div().into_any_element() };
        let back = look::glyph_button("back", Glyph::Back, ts!("git-working-tree"), true, &p)
            .tooltip(|w, cx| Tooltip::new(ts!("git-back-esc")).build(w, cx))
            .on_click(self.on_click(Action::CloseCommit));
        let d = match &view.details {
            Ok(d) => d.clone(),
            Err(e) => {
                return div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(back)
                    .child(look::art_note(
                        snout_core::art::spots::warning(),
                        ts!("git-the-commit-could-not-be-read"),
                        e.clone(),
                        cx,
                    ))
                    .into_any_element();
            }
        };
        let root = m.repo.as_ref().map(|r| r.root().to_owned());
        let selected = view.selected.clone();
        let rows = d.files.clone();
        let widths = self.commit_columns.read(cx).shown();
        let no_directory = widths[2] == Some(0.);
        let focused = self.focused.1;
        let list = uniform_list("commit-files", rows.len(), {
            let model = model.clone();
            move |range, _, _| {
                range
                    .map(|i| {
                        let f = &rows[i];
                        let dir = match &f.orig_path {
                            Some(orig) => {
                                t!("git-from", directory = (f.directory()).to_string(), orig = orig.to_string())
                            }
                            None => f.directory().to_owned(),
                        };
                        let is_sel = selected.as_ref() == Some(&f.path);
                        let path = f.path.clone();
                        let (model, root) = (model.clone(), root.clone());
                        let cells = vec![
                            file_label(f.file_name().to_owned(), &p).into_any_element(),
                            state_pill(change_pill(f.change), &p).into_any_element(),
                            path_text(("cfile-dir", i), dir, p.fg_dim).into_any_element(),
                        ];
                        let full_path = f.path.clone();
                        let cut_short = no_directory || f.file_name().chars().count() > 30;
                        table_row(("cfile", i), RowState::new(is_sel, focused), &widths, cells, &p)
                            .when(cut_short, |r| r.tooltip(move |w, cx| Tooltip::new(full_path.clone()).build(w, cx)))
                            .on_click({
                                let (model, path) = (model.clone(), path.clone());
                                move |_, _, cx| model.update(cx, |m, cx| m.select_commit_file(path.clone(), cx))
                            })
                            .context_menu(move |menu, _, _| {
                                let send = |a: Action| {
                                    let model = model.clone();
                                    move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                        let a = a.clone();
                                        model.update(cx, |m, cx| m.handle(a, cx))
                                    }
                                };
                                let menu = match &root {
                                    Some(root) => menu
                                        .item(
                                            PopupMenuItem::new(ts!("cmd-show-history"))
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::FileClock,
                                                ))
                                                .on_click(send(Action::ShowHistory(root.join(&path)))),
                                        )
                                        .item(
                                            PopupMenuItem::new(crate::platform::reveal())
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::FolderOpen,
                                                ))
                                                .on_click(send(Action::Reveal(root.join(&path)))),
                                        )
                                        .item(
                                            PopupMenuItem::new(ts!("cmd-open-in-external-terminal"))
                                                .icon(crate::components::menu_icon(
                                                    crate::components::IconName::SquareTerminal,
                                                ))
                                                .on_click(send(Action::OpenInTerminal(root.join(&path)))),
                                        ),
                                    None => menu,
                                };
                                menu.item(
                                    PopupMenuItem::new(ts!("projects-copy-path"))
                                        .icon(crate::components::menu_icon(crate::components::IconName::Copy))
                                        .on_click(send(Action::Copy(path.clone()))),
                                )
                            })
                            .into_any_element()
                    })
                    .collect()
            }
        })
        .track_scroll(&self.commit_files_scroll)
        .flex_1();
        let files_body = if d.files.is_empty() {
            look::art_note(snout_core::art::clean(), "", ts!("git-this-commit-changes-no-files"), cx)
        } else {
            let focus = self.commit_focus.clone();
            table(
                table_header("commit-files-head", &self.commit_columns, None, None, cx),
                scrolled("commit-files", list, &self.commit_files_scroll),
            )
            .track_focus(&self.commit_focus)
            .on_any_mouse_down(move |_, window, cx| focus.focus(window, cx))
            .into_any_element()
        };
        let show_commit_id = self.middle_w - self.details_width() >= 260.;
        let files = pane(&p)
            .child(
                div()
                    .flex_none()
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(back)
                    // In a tight pane the way back keeps its room: the status bar names the commit.
                    .when(show_commit_id, |h| {
                        h.child(div().w(px(4.)))
                            .child(glyph(Glyph::Commit, 18., p.ill_ink))
                            .child(div().font_family(MONO).text_size(px(MONO_SIZE)).child(d.short_id.clone()))
                            .child(div().min_w_0().truncate().child(d.summary().to_owned()))
                    }),
            )
            .child(div().flex_none().h(px(8.)))
            .child(
                div()
                    .flex_none()
                    .h(px(22.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .child(title(ts!("panels-files")))
                    .child(weak(t!("git-changed", count = (d.files.len()).to_string()), &p)),
            )
            .child(separator(&p))
            .child(files_body);

        let differs = (&d.committer, &d.committer_email) != (&d.author, &d.email) || d.committer_date != d.date;
        // egui's grid: the keys' column is as wide as its widest key.
        let key_w = if differs { 72. } else { 46. };
        let key = |k: &str| {
            div().w(px(key_w)).flex_none().whitespace_nowrap().text_color(p.fg_dim).child(look::label(k.to_owned()))
        };
        let fact = |k: &str, v: AnyElement| div().h(px(22.)).flex().items_center().gap(px(14.)).child(key(k)).child(v);
        let parents: Vec<AnyElement> = d
            .parents
            .iter()
            .enumerate()
            .map(|(i, parent)| {
                let summary: SharedString =
                    m.log.iter().find(|c| &c.id == parent).map(|c| c.summary.clone()).unwrap_or_default().into();
                div()
                    .id(("parent", i))
                    .font_family(look::mono_font(cx))
                    .text_size(px(MONO_SIZE))
                    .text_color(if p.dark { p.accent } else { p.fg })
                    .cursor_pointer()
                    .hover(|s| s.underline())
                    .child(parent[..parent.len().min(7)].to_owned())
                    .tooltip(move |w, cx| Tooltip::new(summary.clone()).build(w, cx))
                    .on_click(self.on_click(Action::ShowCommit(parent.clone())))
                    .into_any_element()
            })
            .collect();
        let details = pane(&p)
            .child(div().flex_none().h(px(15.)).flex().items_center().child(title(ts!("cmd-commit"))))
            .child(separator(&p))
            .child(
                div()
                    .id("commit-details")
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .flex_col()
                    .overflow_y_scrollbar()
                    .when(!d.refs.is_empty(), |e| {
                        e.child(
                            div()
                                .flex()
                                .flex_wrap()
                                .gap(px(8.))
                                .pt(px(2.5))
                                .mb(px(6.5))
                                .children(d.refs.iter().map(|r| look::ref_badge(r, &p))),
                        )
                    })
                    .child(
                        div()
                            .debug_selector(|| "commit-summary".into())
                            .text_size(px(16.))
                            .child(look::text(d.summary().to_owned())),
                    )
                    .when(!d.body().is_empty(), |e| e.child(div().mt(px(9.)).child(look::text(d.body().to_owned()))))
                    .child(div().h(px(13.)))
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap(px(6.))
                            .child(fact(
                                ts!("git-author"),
                                div().child(look::text(format!("{} <{}>", d.author, d.email))).into_any_element(),
                            ))
                            .child(fact(ts!("git-date"), div().child(look::text(d.date.clone())).into_any_element()))
                            .when(differs, |e| {
                                e.child(fact(
                                    ts!("git-committer"),
                                    div()
                                        .child(look::text(format!("{} <{}>", d.committer, d.committer_email)))
                                        .into_any_element(),
                                ))
                                .child(fact(
                                    ts!("git-committed"),
                                    div().child(look::text(d.committer_date.clone())).into_any_element(),
                                ))
                            })
                            .child(fact(
                                "SHA",
                                div()
                                    .flex()
                                    .items_center()
                                    .gap(px(8.))
                                    .child(
                                        div()
                                            .flex_1()
                                            .min_w_0()
                                            .truncate()
                                            .font_family(look::mono_font(cx))
                                            .text_size(px(look::SMALL))
                                            .child(look::text(d.id.clone())),
                                    )
                                    .child(
                                        look::small_button(
                                            "copy-sha",
                                            crate::components::IconName::Copy,
                                            ts!("cmd-copy"),
                                            &p,
                                        )
                                        .flex_none()
                                        .on_click(self.on_click(Action::Copy(d.id.clone()))),
                                    )
                                    .into_any_element(),
                            ))
                            .child(fact(
                                if d.parents.len() > 1 { ts!("git-parents") } else { ts!("git-parent") },
                                if d.parents.is_empty() {
                                    weak(ts!("git-none-this-is-the-first-commit"), &p).into_any_element()
                                } else {
                                    div().flex().flex_col().children(parents).into_any_element()
                                },
                            )),
                    ),
            );

        let empty = if d.files.is_empty() { ts!("git-this-commit-changes-no-files") } else { ts!("git-select-a-file") };
        let parent = if d.parents.is_empty() { ts!("git-nothing") } else { ts!("git-parent") };
        let sbs = m.settings.side_by_side;
        let layout = shown_layout(view.diff.as_ref());
        let header = div()
            .flex_none()
            .h(px(22.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(title(ts!("git-changes")))
            .child(diff_title(view.diff.as_ref(), &p))
            .child(div().flex_1())
            .child(diff_controls(&self.model, self.middle_w < DIFF_WORDS_W, cx));
        let raw = diff_body(
            "commit-diff",
            view.diff.as_ref(),
            (parent, ts!("git-this-commit")),
            sbs,
            empty,
            self.rows.is_some_and(|r| r.commit_changes < ART_LEAST_H),
            self.diff_sel_for("commit-diff", layout.as_ref(), sbs),
            &self.commit_diff_scroll,
            cx,
        );
        let body = self.diff_area("commit-diff", layout, sbs, raw, cx);
        let diff = pane(&p).child(header).child(separator(&p)).child(body);

        let s = &self.sizes;
        let changes_h = self.rows.map_or(s.commit_changes, |r| r.commit_changes);
        let details_w = self.details_width();
        div()
            .size_full()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(div().flex_1().min_w_0().flex().flex_col().child(files))
                    .child(self.handle(Split::Details, cx))
                    .child(div().flex_none().w(px(details_w)).flex().flex_col().child(details)),
            )
            .child(self.handle(Split::CommitChanges, cx))
            .child(div().flex_none().h(px(changes_h)).flex().flex_col().child(diff))
            .into_any_element()
    }

    // ----- Welcome -----------------------------------------------------------------------

    /// No project open: the Git view says so and offers to open one (the Welcome page, with
    /// the recent projects, is the Project view's).
    /// The Git view of a project with no repository: what Git says, and what to do about it.
    fn no_repository(
        &mut self,
        root: std::path::PathBuf,
        trouble: Option<String>,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let button = |id: &'static str, g: Glyph, label: &'static str, action: Action| {
            look::glyph_button(id, g, crate::keymap::shown(label), true, &p)
                .debug_selector(move || id.to_owned())
                .w(px(240.))
                .h(px(34.))
                .on_click(self.on_click(action))
        };
        // Git refused the folder, so there may well be a repository: nothing here starts another.
        let refused = trouble.is_some();
        let (title, line) = if refused {
            (ts!("git-git-could-not-read-this-folder"), ts!("git-the-project-works-without-it-but-its-changes"))
        } else {
            (ts!("git-this-folder-has-no-git-repository"), ts!("git-the-project-works-without-git-start-a-repository"))
        };
        pane(&p)
            .child(
                div()
                    .id("git-no-repository")
                    .debug_selector(|| "git-no-repository".into())
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .child(drawing(snout_core::art::welcome(), 240., 152., None))
                    .child(div().mt(px(6.)).text_size(px(16.)).child(look::label(title)))
                    .child(div().text_color(p.fg_dim).child(look::label(line)))
                    .when_some(trouble, |d, said| {
                        d.child(
                            div()
                                .debug_selector(|| "git-trouble".into())
                                .mt(px(6.))
                                .max_w(px(620.))
                                .p(px(10.))
                                .rounded(px(6.))
                                .bg(p.card)
                                .border_1()
                                .border_color(p.border)
                                .font_family(look::mono_font(cx))
                                .text_size(px(12.))
                                .child(look::text(said)),
                        )
                    })
                    .child(div().h(px(10.)))
                    .when(refused, |d| {
                        d.child(button(
                            "git-no-repo-retry",
                            Glyph::Refresh,
                            ts!("git-try-again"),
                            Action::OpenRepo(root.clone()),
                        ))
                    })
                    .when(!refused, |d| {
                        d.child(button(
                            "git-no-repo-init",
                            Glyph::Branch,
                            ts!("git-initialize-a-repository-here"),
                            Action::InitRepo(root.clone()),
                        ))
                        .child(button(
                            "git-no-repo-find",
                            Glyph::Open,
                            ts!("git-find-repositories-inside"),
                            Action::Scan(root.clone()),
                        ))
                    }),
            )
            .into_any_element()
    }

    fn welcome(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let p = palette(cx);
        let button = |id: &'static str, g: Glyph, label: &'static str, action: Action| {
            look::glyph_button(id, g, crate::keymap::shown(label), true, &p)
                .w(px(240.))
                .h(px(34.))
                .on_click(self.on_click(action))
        };
        pane(&p)
            .child(
                div()
                    .id("git-empty")
                    .size_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center()
                    .gap(px(6.))
                    .child(drawing(snout_core::art::welcome(), 240., 152., None))
                    .child(div().mt(px(6.)).text_size(px(16.)).child(look::label(ts!("files-no-project-open"))))
                    .child(
                        div()
                            .text_color(p.fg_dim)
                            .child(look::label(ts!("git-open-a-project-to-see-its-changes-branches"))),
                    )
                    .child(div().h(px(10.)))
                    .child(button("git-empty-open", Glyph::Open, ts!("git-open-project-o"), Action::PickFolder))
                    .child(button("git-empty-clone", Glyph::Pull, ts!("welcome-clone-repository"), Action::ShowClone)),
            )
            .into_any_element()
    }
}

impl Render for GitView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.focused = (
            self.files_focus.contains_focused(window, cx),
            self.commit_focus.contains_focused(window, cx),
            self.journal_focus.contains_focused(window, cx),
        );
        let p = palette(cx);
        let m = self.model.read(cx);
        let has_repo = m.repo.is_some();
        let no_git = m.no_git.clone().zip(m.project_root());
        let in_commit = m.commit_view.is_some();
        let console_open = m.settings.console_open;
        let width = f32::from(window.viewport_size().width) - crate::workspace::ACTIVITY_W;
        self.width = width;
        let toolbar = self.toolbar(cx);
        let s = &self.sizes;
        let body = f32::from(window.viewport_size().height) - CHROME_H;
        let rows = fit_rows(body, s.branches, s.changes, s.journal, s.commit_changes);
        let FittedRows { branches: branches_h, changes: changes_h, journal: journal_h, .. } = rows;
        let fitted = fit_columns(width, s.left, s.console, s.commit, console_open);
        let Fitted { left: left_w, console: console_w, commit: commit_w, middle } = fitted;
        let least = 106. + [ts!("git-amend-last-commit"), ts!("cmd-commit")].concat().chars().count() as f32 * 7.5;
        self.narrow_commit = commit_w < 364.0_f32.max(least + self.commit_scope_width(cx));
        self.middle_w = middle;
        self.fitted = Some(fitted);
        self.rows = Some(rows);
        // The tables know their room, so their columns give way rather than run off the pane.
        // The Files table keeps the words of two pills while it can.
        let details_w = self.details_width();
        let files_room = middle - commit_w - PANE_FRAME;
        self.file_columns.update(cx, |c, _| {
            c.set_min(1, if files_room < 290. { 92. } else { 132. });
            c.fit_room(files_room);
        });
        self.commit_columns.update(cx, |c, _| {
            c.set_min(1, 92.);
            c.fit_room(middle - details_w - PANE_FRAME);
        });
        self.journal_columns.update(cx, |c, _| c.fit_room(middle - PANE_FRAME));

        let left = div()
            .flex_none()
            .w(px(left_w))
            .h_full()
            .flex()
            .flex_col()
            .child(pane(&p).debug_selector(|| "git-pane-projects".into()).child(self.projects.clone()))
            .child(self.handle(Split::Branches, cx))
            .child(div().flex_none().h(px(branches_h)).flex().flex_col().child(self.branches(cx)));

        let center = if let Some((no_git, root)) = no_git.filter(|_| !has_repo) {
            self.no_repository(root, no_git.trouble, cx)
        } else if !has_repo {
            self.welcome(cx)
        } else {
            let top = if in_commit {
                self.commit_view(cx)
            } else {
                div()
                    .size_full()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .flex_1()
                            .min_h_0()
                            .flex()
                            .child(div().flex_1().min_w_0().flex().flex_col().child(self.files(cx)))
                            .child(self.handle(Split::Commit, cx))
                            .child(div().flex_none().w(px(commit_w)).flex().flex_col().child(self.commit_box(cx))),
                    )
                    .child(self.handle(Split::Changes, cx))
                    .child(div().flex_none().h(px(changes_h)).flex().flex_col().child(self.changes(cx)))
                    .into_any_element()
            };
            let bar = if in_commit { None } else { self.conflict_bar(cx) };
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(bar)
                .child(div().flex_1().min_h_0().child(top))
                .child(self.handle(Split::Journal, cx))
                .child(div().flex_none().h(px(journal_h)).flex().flex_col().child(self.journal(cx)))
                .into_any_element()
        };

        let console = self.console.clone().filter(|_| console_open).map(|view| {
            div()
                .flex_none()
                .w(px(console_w))
                .h_full()
                .flex()
                .flex_col()
                .child(pane(&p).debug_selector(|| "git-pane-console".into()).child(view))
        });

        div()
            .id("git-view")
            .size_full()
            .flex()
            .flex_col()
            .bg(p.frame())
            .text_color(p.fg)
            .font_family(look::ui_font(cx))
            .text_size(px(BODY))
            .on_mouse_move(cx.listener(|this, e: &MouseMoveEvent, _, cx| {
                if this.dragging.is_some() {
                    if e.pressed_button == Some(MouseButton::Left) {
                        this.drag_to(e.position, cx);
                    } else {
                        this.dragging = None;
                    }
                }
            }))
            .on_mouse_up(MouseButton::Left, cx.listener(|this, _, _, _| this.dragging = None))
            .child(toolbar)
            .child(
                // The panes' own margins make every gap one size, as the main window's islands.
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .px(px(look::PANE_GAP))
                    .when(left_w > 0., |d| d.child(left).child(self.handle(Split::Left, cx)))
                    .child(div().flex_1().min_w_0().h_full().flex().flex_col().child(center))
                    .when_some(console, |d, c| d.child(self.handle(Split::Console, cx)).child(c)),
            )
    }
}

// ----- Pieces ------------------------------------------------------------------------------

/// Path and +/− counts of the diff showing.
fn diff_title(diff: Option<&Result<Rc<DiffLayout>, String>>, p: &Palette) -> AnyElement {
    let Some(Ok(view)) = diff else { return div().into_any_element() };
    let d = &view.diff;
    div()
        .flex()
        .items_center()
        .gap(px(8.))
        .min_w_0()
        .overflow_hidden()
        .whitespace_nowrap()
        .child(div().min_w_0().truncate().font_family(MONO).text_size(px(MONO_SIZE)).child(look::text(d.path.clone())))
        .when(!d.binary && !d.too_large, |e| {
            e.child(div().flex_none().text_color(p.added).child(look::label(format!("+{}", d.additions))))
                .child(div().flex_none().text_color(p.removed).child(look::label(format!("−{}", d.deletions))))
        })
        .into_any_element()
}

/// What a pane says instead of its content: with its drawing, or in a short pane the words
/// alone, as the drawing would be cut off and push them out of sight.
fn pane_note(
    short: bool,
    art: &'static snout_core::art::Drawing,
    title: &str,
    text: impl Into<SharedString>,
    cx: &App,
) -> AnyElement {
    let text: SharedString = text.into();
    if short {
        let p = palette(cx);
        let words = if title.is_empty() { text } else { format!("{title}. {text}").into() };
        look::centered_note(words, &p).px(px(8.)).into_any_element()
    } else {
        look::art_note(art, title.to_owned(), text, cx)
    }
}

/// Layout toggles shared by every diff.
fn diff_controls(model: &Entity<Model>, narrow: bool, cx: &App) -> AnyElement {
    let p = palette(cx);
    let s = &model.read(cx).settings;
    let (sbs, compact) = (s.side_by_side, s.compact);
    let set = |side: Option<bool>, compact: Option<bool>| {
        let model = model.clone();
        move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
            model.update(cx, |m, cx| m.set_diff_options(side, compact, cx))
        }
    };
    use crate::components::IconName;
    // Its word when there is room; in a tight pane its icon, the word in its tooltip.
    let toggle = |id: &'static str, ico: IconName, word: &'static str, on: bool| {
        if narrow {
            look::icon_toggle(id, ico, on, &p).tooltip(move |w, cx| Tooltip::new(word).build(w, cx))
        } else {
            look::toggle(id, ico, word, on, &p)
        }
    };
    div()
        .flex_none()
        .flex()
        .items_center()
        .gap(px(if narrow { 2. } else { 8. }))
        .child(toggle("uni", IconName::Rows2, ts!("git-unified"), !sbs).on_click(set(Some(false), None)))
        .child(toggle("sbs", IconName::Columns2, ts!("git-side-by-side"), sbs).on_click(set(Some(true), None)))
        .child(look::vseparator(&p))
        .child(if narrow {
            look::icon_toggle("compact", IconName::FoldVertical, compact, &p)
                .tooltip(|w, cx| Tooltip::new(ts!("git-compact-hide-unchanged-lines-away-from-changes")).build(w, cx))
                .on_click(set(None, Some(!compact)))
        } else {
            look::toggle("compact", IconName::FoldVertical, ts!("git-compact"), compact, &p)
                .tooltip(|w, cx| Tooltip::new(ts!("git-hide-unchanged-lines-away-from-changes")).build(w, cx))
                .on_click(set(None, Some(!compact)))
        })
        .into_any_element()
}

/// The diff itself, or a note saying why there is none.
#[allow(clippy::too_many_arguments)]
fn diff_body(
    id: &'static str,
    diff: Option<&Result<Rc<DiffLayout>, String>>,
    (left, right): (&str, &str),
    side_by_side: bool,
    empty: &str,
    short: bool,
    sel: Option<DiffSel>,
    scroll: &gpui::UniformListScrollHandle,
    cx: &App,
) -> AnyElement {
    let p = palette(cx);
    let view = match diff {
        None => return pane_note(short, snout_core::art::pick(), "", empty.to_owned(), cx),
        Some(Err(e)) => return pane_note(short, snout_core::art::spots::warning(), ts!("git-no-diff"), e.clone(), cx),
        Some(Ok(view)) => view.clone(),
    };
    let d = &view.diff;
    if d.binary {
        return pane_note(
            short,
            snout_core::art::spots::info(),
            ts!("git-binary-file"),
            ts!("git-its-versions-differ-as-bytes"),
            cx,
        );
    }
    if d.too_large {
        return pane_note(
            short,
            snout_core::art::spots::info(),
            ts!("git-too-large-to-show"),
            ts!("git-the-file-is-too-large-to-diff-here"),
            cx,
        );
    }
    if d.is_identical() {
        return pane_note(
            short,
            snout_core::art::clean(),
            ts!("git-no-differences"),
            t!("git-and-are-the-same", left = left.to_string(), right = right.to_string()),
            cx,
        );
    }
    let count = view.len(side_by_side);
    let digits = view.number_digits;
    let list = uniform_list(id, count, move |range, _, _| {
        range.map(|i| diff_line(&view, i, side_by_side, digits, sel.as_ref(), &p)).collect()
    })
    .track_scroll(scroll)
    .flex_1()
    .font_family(look::mono_font(cx))
    .text_size(px(MONO_SIZE));
    div()
        .flex_1()
        .min_h_0()
        .flex()
        .flex_col()
        .when(side_by_side, |e| {
            e.child(
                div()
                    .flex_none()
                    .h(px(15.))
                    .mb(px(5.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(p.weak())
                    .child(div().flex_1().child(left.to_owned()))
                    .child(div().flex_1().child(right.to_owned())),
            )
        })
        .child(scrolled(id, list, scroll))
        .into_any_element()
}

/// A line-number gutter (one column per entry in `numbers`), a marker and the text.
fn cell(
    bg: Option<Hsla>,
    numbers: &[Option<u32>],
    marker: &str,
    text: Option<&str>,
    digits: usize,
    selected: Option<(usize, usize)>,
    p: &Palette,
) -> Div {
    let num_w = (digits as f32 + 1.0) * CHAR_W;
    let mut row = div()
        .flex()
        .flex_1()
        .min_w_0()
        .h_full()
        .items_center()
        .pl(px(4.))
        .overflow_hidden()
        .when_some(bg, |d, bg| d.bg(bg));
    for n in numbers {
        row = row.child(
            div()
                .flex_none()
                .w(px(num_w))
                .pr(px(CHAR_W * 0.5))
                .text_right()
                .text_color(p.weak())
                .child(n.map(|n| n.to_string()).unwrap_or_default()),
        );
    }
    row = row.child(div().flex_none().w(px(CHAR_W * 0.5)));
    if !marker.is_empty() {
        row = row.child(div().flex_none().w(px(CHAR_W * 1.5)).text_color(p.weak()).child(marker.to_owned()));
    }
    let shown = shown_text(text.unwrap_or_default());
    row.child(
        div()
            .relative()
            .whitespace_nowrap()
            .when_some(selected, |d, (from, to)| {
                d.child(
                    div()
                        .absolute()
                        .top_0()
                        .bottom_0()
                        .left(px(CHAR_W * from as f32))
                        .w(px(CHAR_W * (to - from) as f32))
                        .bg(p.selection()),
                )
            })
            .child(shown),
    )
}

fn diff_line(
    view: &DiffLayout,
    i: usize,
    side_by_side: bool,
    digits: usize,
    sel: Option<&DiffSel>,
    p: &Palette,
) -> AnyElement {
    let rows = &view.diff.rows;
    let cols = |side: DiffSide, text: Option<&str>| {
        let sel = sel.filter(|s| s.side == side)?;
        sel.cols(i, shown_text(text?).chars().count())
    };
    let gap = |n: usize| {
        div()
            .h(px(DIFF_ROW))
            .w_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(p.input)
            .text_color(p.weak())
            .child(crate::core_text::gap_label(n))
            .into_any_element()
    };
    let line = div().h(px(DIFF_ROW)).w_full().flex();
    if side_by_side {
        let row = match view.sbs[i] {
            SbsLine::Gap(n) => return gap(n),
            SbsLine::Row(i) => &rows[i],
        };
        let (old_bg, new_bg) = match row.kind {
            RowKind::Equal => (None, None),
            RowKind::Delete => (Some(p.diff_del()), None),
            RowKind::Insert => (None, Some(p.diff_add())),
            RowKind::Replace => (Some(p.diff_del()), Some(p.diff_add())),
        };
        let old_bg = if row.old.is_none() { Some(p.stripe) } else { old_bg };
        let new_bg = if row.new.is_none() { Some(p.stripe) } else { new_bg };
        let (old, new) = (row.old.as_ref().map(|l| l.1.as_str()), row.new.as_ref().map(|l| l.1.as_str()));
        line.child(cell(old_bg, &[row.old.as_ref().map(|l| l.0)], "", old, digits, cols(DiffSide::Old, old), p))
            .child(
                div()
                    .flex_none()
                    .w(px(2.))
                    .h_full()
                    .flex()
                    .justify_center()
                    .child(div().w(px(1.)).h_full().bg(p.border)),
            )
            .child(cell(new_bg, &[row.new.as_ref().map(|l| l.0)], "", new, digits, cols(DiffSide::New, new), p))
            .into_any_element()
    } else {
        match view.unified[i] {
            UniLine::Gap(n) => gap(n),
            UniLine::Both(i) => {
                let r = &rows[i];
                let (o, n) = (r.old.as_ref().unwrap(), r.new.as_ref().unwrap());
                let c = cols(DiffSide::Unified, Some(&n.1));
                line.child(cell(None, &[Some(o.0), Some(n.0)], " ", Some(&n.1), digits, c, p)).into_any_element()
            }
            UniLine::Old(i) => {
                let o = rows[i].old.as_ref().unwrap();
                let c = cols(DiffSide::Unified, Some(&o.1));
                line.child(cell(Some(p.diff_del()), &[Some(o.0), None], "-", Some(&o.1), digits, c, p))
                    .into_any_element()
            }
            UniLine::New(i) => {
                let n = rows[i].new.as_ref().unwrap();
                let c = cols(DiffSide::Unified, Some(&n.1));
                line.child(cell(Some(p.diff_add()), &[None, Some(n.0)], "+", Some(&n.1), digits, c, p))
                    .into_any_element()
            }
        }
    }
}

/// Which column of a diff a selection is in: a side of the side by side view, or the one
/// column of the unified view.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DiffSide {
    Old,
    New,
    Unified,
}

/// A place in a diff: (line of the view, character as shown, a tab as four).
type DiffPos = (usize, usize);

/// A selection in a diff, from where the mouse went down to where it is. It holds the layout
/// it was made on, so a new diff or the other view drops it.
#[derive(Clone)]
struct DiffSel {
    list: &'static str,
    layout: Rc<DiffLayout>,
    side_by_side: bool,
    side: DiffSide,
    anchor: DiffPos,
    head: DiffPos,
}

impl DiffSel {
    fn ordered(&self) -> (DiffPos, DiffPos) {
        if self.anchor <= self.head { (self.anchor, self.head) } else { (self.head, self.anchor) }
    }

    fn is_empty(&self) -> bool {
        self.anchor == self.head
    }

    /// The shown characters of line `line` (of `len`) it covers, the end past the last when
    /// it goes on to the next line.
    fn cols(&self, line: usize, len: usize) -> Option<(usize, usize)> {
        let (a, b) = self.ordered();
        if self.is_empty() || line < a.0 || line > b.0 {
            return None;
        }
        let from = if line == a.0 { a.1.min(len) } else { 0 };
        let to = if line == b.0 { b.1.min(len) } else { len + 1 };
        (to > from).then_some((from, to))
    }

    /// The text it covers, tabs as they are in the file. The lines its side does not have (the
    /// other side's additions, the unchanged lines left out) are not in it.
    fn text(&self) -> String {
        let (a, b) = self.ordered();
        let mut out = Vec::new();
        for line in a.0..=b.0 {
            let Some(t) = diff_text(&self.layout, self.side_by_side, self.side, line) else { continue };
            let from = if line == a.0 { char_at_shown(t, a.1) } else { 0 };
            let to = if line == b.0 { char_at_shown(t, b.1) } else { t.chars().count() };
            out.push(t.chars().skip(from).take(to.saturating_sub(from)).collect::<String>());
        }
        out.join("\n")
    }
}

/// A diff line as it shows: a tab as four spaces.
fn shown_text(text: &str) -> String {
    text.replace('\t', "    ")
}

/// The character of `text` at shown column `col` (a tab four wide).
fn char_at_shown(text: &str, col: usize) -> usize {
    let mut w = 0;
    for (i, c) in text.chars().enumerate() {
        if w >= col {
            return i;
        }
        w += if c == '\t' { 4 } else { 1 };
    }
    text.chars().count()
}

/// The text line `i` of the view has in column `side`, if any.
fn diff_text(view: &DiffLayout, side_by_side: bool, side: DiffSide, i: usize) -> Option<&str> {
    let rows = &view.diff.rows;
    let line = if side_by_side {
        let SbsLine::Row(r) = *view.sbs.get(i)? else { return None };
        if side == DiffSide::Old { rows[r].old.as_ref() } else { rows[r].new.as_ref() }
    } else {
        match *view.unified.get(i)? {
            UniLine::Gap(_) => None,
            UniLine::Both(r) | UniLine::New(r) => rows[r].new.as_ref(),
            UniLine::Old(r) => rows[r].old.as_ref(),
        }
    };
    line.map(|l| l.1.as_str())
}

/// The diff's layout when it shows lines, for selecting in them.
fn shown_layout(diff: Option<&Result<Rc<DiffLayout>, String>>) -> Option<Rc<DiffLayout>> {
    let view = diff?.as_ref().ok()?;
    (!view.diff.binary && !view.diff.too_large && !view.diff.is_identical()).then(|| view.clone())
}

/// The column and place under the window point `at` in a diff list scrolled by `scroll`:
/// the rows are [`DIFF_ROW`] high, the text starts after the gutter [`cell`] draws. `side`
/// keeps a drag in the column it began in. None above the list.
fn diff_pos(
    scroll: &gpui::UniformListScrollHandle,
    at: Point<Pixels>,
    side_by_side: bool,
    digits: usize,
    side: Option<DiffSide>,
) -> Option<(DiffSide, DiffPos)> {
    let state = scroll.0.borrow();
    let (bounds, offset) = (state.base_handle.bounds(), state.base_handle.offset());
    if at.y < bounds.top() && side.is_none() {
        return None;
    }
    let x = f32::from(at.x - bounds.left());
    let y = f32::from(at.y - bounds.top() - offset.y);
    let num_w = (digits as f32 + 1.0) * CHAR_W;
    let (side, text_x) = if side_by_side {
        let half = (f32::from(bounds.size.width) - 2.) / 2.;
        let side = side.unwrap_or(if x < half + 1. { DiffSide::Old } else { DiffSide::New });
        let left = if side == DiffSide::Old { 0. } else { half + 2. };
        (side, left + 4. + num_w + CHAR_W * 0.5)
    } else {
        (DiffSide::Unified, 4. + 2. * num_w + CHAR_W * 2.)
    };
    let line = (y / DIFF_ROW).floor().max(0.) as usize;
    let col = ((x - text_x) / CHAR_W).round().max(0.) as usize;
    Some((side, (line, col)))
}

impl GitView {
    /// Move the end of the selection in diff `list` to where the mouse is, in its column.
    fn diff_drag_select(&mut self, list: &'static str, side_by_side: bool, digits: usize, cx: &mut Context<Self>) {
        let Some(side) = self.diff_sel.as_ref().filter(|s| s.list == list).map(|s| s.side) else { return };
        let at = self.diff_drag_at;
        let Some((_, head)) = diff_pos(self.diff_scroll(list), at, side_by_side, digits, Some(side)) else { return };
        if let Some(sel) = self.diff_sel.as_mut().filter(|s| s.head != head) {
            sel.head = head;
            cx.notify();
        }
    }

    fn diff_scroll(&self, list: &str) -> &gpui::UniformListScrollHandle {
        match list {
            "commit-diff" => &self.commit_diff_scroll,
            diff_window::LIST => &self.window_diff_scroll,
            _ => &self.diff_scroll,
        }
    }

    /// The focus diff `list` takes for ⌘C: the sheet's diff has its own, as the panel's shows
    /// under it.
    fn diff_focus_of(&self, list: &str) -> &FocusHandle {
        if list == diff_window::LIST { &self.window_diff_focus } else { &self.diff_focus }
    }

    /// The selection in diff `list`, if it was made on `layout` in this view.
    fn diff_sel_for(&self, list: &str, layout: Option<&Rc<DiffLayout>>, side_by_side: bool) -> Option<DiffSel> {
        let layout = layout?;
        self.diff_sel
            .clone()
            .filter(|s| s.list == list && s.side_by_side == side_by_side && Rc::ptr_eq(&s.layout, layout))
    }

    /// `body`, a diff, with the mouse selecting in it: a drag selects, a double click a word,
    /// a triple click a line, and ⌘C or the menu's Copy copies.
    fn diff_area(
        &self,
        list: &'static str,
        layout: Option<Rc<DiffLayout>>,
        side_by_side: bool,
        body: AnyElement,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(layout) = layout else { return body };
        let this = cx.entity().downgrade();
        let copy_text = {
            let layout = layout.clone();
            move |cx: &App| -> Option<String> {
                let view = this.upgrade()?;
                let sel = view.read(cx).diff_sel_for(list, Some(&layout), side_by_side).filter(|s| !s.is_empty())?;
                Some(sel.text())
            }
        };
        let digits = layout.number_digits;
        let menu = {
            move |menu: gpui_component::menu::PopupMenu,
                  _: &mut Window,
                  cx: &mut Context<gpui_component::menu::PopupMenu>| {
                let text = copy_text(cx);
                menu.item(
                    PopupMenuItem::new(ts!("cmd-copy"))
                        .icon(crate::components::menu_icon(crate::components::IconName::Copy))
                        .disabled(text.is_none())
                        .on_click(move |_, _, cx| {
                            if let Some(text) = text.clone() {
                                cx.write_to_clipboard(gpui::ClipboardItem::new_string(text));
                            }
                        }),
                )
            }
        };
        div()
            .id(SharedString::from(format!("{list}-area")))
            .debug_selector(move || format!("{list}-area"))
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .cursor_text()
            .track_focus(self.diff_focus_of(list))
            .key_context("GitDiff")
            .on_action(cx.listener({
                let layout = layout.clone();
                move |this, _: &gpui_component::input::Copy, _, cx| {
                    let sel = this.diff_sel_for(list, Some(&layout), side_by_side).filter(|s| !s.is_empty());
                    if let Some(sel) = sel {
                        cx.write_to_clipboard(gpui::ClipboardItem::new_string(sel.text()));
                    }
                }
            }))
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, e: &MouseDownEvent, window, cx| {
                    window.focus(this.diff_focus_of(list), cx);
                    let Some((side, at)) = diff_pos(this.diff_scroll(list), e.position, side_by_side, digits, None)
                    else {
                        return;
                    };
                    let shown = diff_text(&layout, side_by_side, side, at.0).map(shown_text).unwrap_or_default();
                    let (anchor, head) = match e.click_count {
                        1 => match this.diff_sel_for(list, Some(&layout), side_by_side) {
                            // Shift extends what is selected, in its column.
                            Some(s) if e.modifiers.shift && s.side == side => (s.anchor, at),
                            _ => (at, at),
                        },
                        2 => match crate::run::windows::word_at(&shown, at.1) {
                            Some((from, to)) => ((at.0, from), (at.0, to)),
                            None => (at, at),
                        },
                        _ => ((at.0, 0), (at.0, shown.chars().count())),
                    };
                    this.diff_sel = Some(DiffSel { list, layout: layout.clone(), side_by_side, side, anchor, head });
                    this.diff_selecting = e.click_count == 1;
                    cx.notify();
                }),
            )
            // The drag goes on outside the diff, which scrolls when the mouse is at its top or bottom.
            .child(crate::drag_select::follow_mouse(
                cx.entity().downgrade(),
                move |this: &mut Self, at, cx| {
                    if !this.diff_selecting || this.diff_sel.as_ref().is_none_or(|s| s.list != list) {
                        return;
                    }
                    this.diff_drag_at = at;
                    this.diff_drag_select(list, side_by_side, digits, cx);
                    let handle = this.diff_scroll(list).0.borrow().base_handle.clone();
                    if this.diff_autoscroll.is_none() && crate::drag_select::edge_scroll(&handle, at, false, false) {
                        this.diff_autoscroll = Some(crate::drag_select::autoscroll(cx, move |this: &mut Self, cx| {
                            let at = this.diff_drag_at;
                            if !this.diff_selecting || !crate::drag_select::edge_scroll(&handle, at, false, true) {
                                this.diff_autoscroll = None;
                                return false;
                            }
                            this.diff_drag_select(list, side_by_side, digits, cx);
                            cx.notify();
                            true
                        }));
                    }
                },
                |this: &mut Self, _| {
                    this.diff_selecting = false;
                    this.diff_autoscroll = None;
                },
            ))
            .context_menu(menu)
            .child(body)
            .into_any_element()
    }
}

fn lane_x(bounds: Bounds<Pixels>, lane: usize) -> Pixels {
    bounds.left() + px(LANE_W * 0.5 + 4.0 + lane as f32 * LANE_W)
}

/// Paint one row of the graph. `filled` paints the commit solid (not pushed yet); `head`
/// adds a ring.
fn paint_graph(bounds: Bounds<Pixels>, row: &GraphRow, filled: bool, head: bool, p: &Palette, window: &mut Window) {
    let colors = p.lanes();
    let color = |lane: usize| colors[lane % colors.len()];
    let (top, mid, bottom) = (bounds.top(), bounds.center().y, bounds.bottom());
    for e in &row.edges {
        let (y0, y1) = if e.top { (top, mid) } else { (mid, bottom) };
        let (a, b) = (point(lane_x(bounds, e.from), y0), point(lane_x(bounds, e.to), y1));
        // A line keeps the colour of the lane it belongs to: the branch it comes from when
        // it converges, the branch it goes to when it forks.
        let c = color(if e.top { e.from } else { e.to });
        let mut path = PathBuilder::stroke(px(1.6));
        path.move_to(a);
        if a.x == b.x {
            path.line_to(b);
        } else {
            let k = (b.y - a.y) * 0.6;
            path.cubic_bezier_to(b, point(a.x, a.y + k), point(b.x, b.y - k));
        }
        if let Ok(path) = path.build() {
            window.paint_path(path, c);
        }
    }
    let c = point(lane_x(bounds, row.lane), mid);
    let lane = color(row.lane);
    let dot = |r: f32| Bounds::new(point(c.x - px(r), c.y - px(r)), gpui::size(px(2. * r), px(2. * r)));
    if head {
        window.paint_quad(quad(dot(6.5), px(6.5), gpui::transparent_black(), px(1.5), lane, BorderStyle::Solid));
    }
    window.paint_quad(quad(dot(4.0), px(4.0), if filled { lane } else { p.panel }, px(1.8), lane, BorderStyle::Solid));
}

/// "SnoutCode" with its mark beside it and a green stroke under it, after the website's lockup.
pub(crate) fn wordmark(p: &Palette) -> impl IntoElement {
    let accent = p.ill_accent;
    div().flex().items_center().gap(px(10.)).child(drawing(snout_core::art::mark(), 52., 44., None)).child(
        div().relative().text_size(px(40.)).child("SnoutCode").child(
            canvas(
                |_, _, _| {},
                move |b, _, window, _| {
                    let y = b.bottom() - px(1.);
                    let (x0, x1) = (b.left() + px(2.), b.right() - px(2.));
                    let mut path = PathBuilder::stroke(px(4.));
                    path.move_to(point(x0, y + px(2.)));
                    path.cubic_bezier_to(
                        point(x1, y - px(1.)),
                        point(x0 + px(20.), y - px(2.)),
                        point(x1 - px(30.), y - px(3.)),
                    );
                    if let Ok(path) = path.build() {
                        window.paint_path(path, accent);
                    }
                },
            )
            .absolute()
            .inset_0(),
        ),
    )
}

#[cfg(test)]
mod fit_tests {
    use super::{fit_columns, fit_rows};

    #[test]
    fn with_the_console_open_the_middle_keeps_its_room() {
        // A large window: everything as dragged.
        let f = fit_columns(2000., 260., 680., 380., true);
        assert_eq!((f.left, f.console, f.commit), (260., 680., 380.));
        // 1400 wide, less the stripes: the console gives way, not the left column.
        let f = fit_columns(1320., 260., 680., 380., true);
        assert_eq!((f.left, f.middle), (260., 640.));
        assert!(f.console >= 320.);
        // Smaller: the left column gives way too, and the Files table keeps its room.
        let f = fit_columns(1020., 260., 680., 380., true);
        assert_eq!((f.left, f.console), (210., 320.));
        assert!(f.middle - f.commit >= 240.);
        // The smallest window: the left column steps aside while the console is open.
        let f = fit_columns(720., 260., 680., 380., true);
        assert_eq!((f.left, f.middle), (0., 400.));
        let f = fit_columns(720., 260., 680., 380., false);
        assert!(f.left > 0.);
        assert_eq!(f.middle, 720. - f.left);
    }

    #[test]
    fn files_and_the_commit_box_keep_their_height() {
        // Tall: as dragged.
        let r = fit_rows(1200., 360., 340., 190., 380.);
        assert_eq!((r.branches, r.changes, r.journal, r.commit_changes), (360., 340., 190., 380.));
        // 750 tall: Changes gives way first.
        let r = fit_rows(640., 360., 340., 190., 380.);
        assert_eq!(r.journal, 190.);
        assert!(640. - r.changes - r.journal >= 210.);
        // 500 tall, the smallest: the top row still has its room.
        let r = fit_rows(390., 360., 340., 190., 380.);
        assert!(390. - r.changes - r.journal >= 210.);
        assert!(r.branches <= 195.);
    }
}
