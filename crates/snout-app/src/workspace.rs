//! The window's content: a toolbar, the activity bar beside GPUI Kit's dock area (the left
//! dock holding the panel the activity bar picked, tabs in the center, the Claude Code
//! console and Output in the bottom dock), and a status bar.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    App, AppContext as _, Context, Entity, ExternalPaths, InteractiveElement as _, IntoElement, ParentElement as _,
    Render, Styled as _, Subscription, Window, div, px,
};
use gpui::{Global, Task};
use gpui_component::Theme;
use gpui_component::dock::{
    BasePanelView, DockArea, DockAreaState, DockEvent, DockLayout, DockPlacement, DockToggleEvent, PanelId,
    panel_handle, register_panel,
};
use snout_core::{FileEntry, PullMode, on_disk, stage_paths, unstage_paths};

use crate::components::sheet;
use crate::dialogs::SaveAnswer;
use crate::editor::{EditorEvent, EditorPanel};
use crate::git_view::GitView;
use crate::menus::{self, *};
use crate::model::{Action, Dialog, Model, ModelEvent};
use crate::panels::{Activity, OutputPanel, SidePanel, WelcomePanel};
use crate::projects::ProjectsView;
use crate::search::{Mode, SearchEvent, SearchView};
use crate::settings::ThemeChoice;
use crate::status::StatusBar;
use crate::theme::{self, palette};

mod debug_ui;
mod lang_ui;
mod nav_history;
pub mod quit;
mod record_ui;
mod remote_ui;
mod run_ui;
pub mod session;
mod stripes;
mod title;
pub use stripes::{STRIPE_W, Side, Tool, ToolPlaces, active_in, dock_of, move_menu};
pub use title::{TITLE_H, badge_color, branch_popup, initials};

/// The center and bottom tabs, so events can bring one forward.
pub struct Tabs {
    pub welcome: PanelId,
    pub console: Option<PanelId>,
    pub terminal: PanelId,
    pub output: PanelId,
    pub problems: PanelId,
    pub gradle: PanelId,
    pub maven: PanelId,
    pub cypress: PanelId,
    pub browser: PanelId,
    pub spring: PanelId,
    pub notifications: PanelId,
    pub claude_changes: PanelId,
    pub structure: PanelId,
    pub hierarchy: PanelId,
    pub run: PanelId,
    pub debug: PanelId,
    pub build: PanelId,
    pub processes: PanelId,
    pub tests: PanelId,
    pub agent_log: PanelId,
    pub agent_view: PanelId,
}

pub struct Workspace {
    pub model: Entity<Model>,
    pub dock: Entity<DockArea>,
    pub side: Entity<SidePanel>,
    /// The Git view: the whole area right of the activity bar while Git is picked.
    pub git: Entity<GitView>,
    pub tabs: Tabs,
    menu_checks: Option<menus::MenuState>,
    /// A change of the recent files only, put up once the tabs stop changing.
    menu_pending: Option<menus::MenuState>,
    _menu_later: Option<Task<()>>,
    /// The menu bar waits until the window has painted (see [`Workspace::hold_menus`]).
    menus_held: bool,
    /// The menus drawn in the title bar, where the system has no menu bar (Linux).
    pub(crate) menu_bar: Option<Entity<crate::menu_bar::MenuBar>>,
    /// Holds the keyboard when no field or panel does, so shortcuts reach the workspace.
    pub(crate) focus: gpui::FocusHandle,
    title: String,
    /// The go-to-file or find-in-files box, while it shows.
    pub search: Option<Entity<SearchView>>,
    /// Find or Replace in Files, while it shows.
    pub find_in_files: Option<Entity<crate::find_in_files::FindInFiles>>,
    /// The last Replace in Files, to undo.
    pub replace_undo: Option<crate::find_in_files::ReplaceUndo>,
    /// The editor tabs, to find the one a file already has.
    editors: Vec<gpui::WeakEntity<EditorPanel>>,
    /// The commit HEAD was at, to notice when it moves.
    head: Option<String>,
    /// The status bar under the docks; it follows the editor in front.
    pub status: Entity<StatusBar>,
    /// What an update has to say, at the window's bottom right.
    update_toast: Entity<crate::updates::UpdateToast>,
    /// The quick tour, while it runs.
    tour: Option<Entity<crate::tour::Tour>>,
    /// The language servers.
    pub hub: Entity<crate::lang::LangHub>,
    /// The bottom dock's Problems and References tabs.
    pub problems: Entity<crate::lang::panels::ProblemsPanel>,
    pub references: Entity<crate::lang::panels::ReferencesPanel>,
    /// The title bar's branch popup, while it shows.
    branch_popup: Option<Entity<crate::branch_popup::BranchPopup>>,
    /// The Settings sheet, while it shows.
    pub settings_sheet: Option<Entity<crate::settings_view::SettingsView>>,
    /// The page the Settings sheet opens on when it comes up (from Project Structure).
    settings_page: Option<crate::settings_view::Page>,
    /// Whether the open folder is a project SnoutCode knows (a Gradle, Maven or Node build), by
    /// its root, once looked at: Project Settings is there only for one.
    project_kind: Option<(PathBuf, Option<bool>)>,
    /// The Project Settings window, while it shows.
    pub project_structure: Option<Entity<crate::structure::ProjectStructureView>>,
    /// The right stripe's tool windows.
    pub gradle: Entity<crate::run::gradle_window::GradleWindow>,
    pub maven: Entity<crate::run::maven_window::MavenWindow>,
    pub cypress: Entity<crate::cypress::window::CypressWindow>,
    /// The Browser window.
    pub browser: Entity<crate::browser::window::BrowserWindow>,
    pub spring_window: Entity<crate::spring::window::SpringWindow>,
    /// The project's Spring model, for the Spring window and the editors' gutters.
    pub spring: Entity<crate::spring::Spring>,
    pub notifications: Entity<crate::tool_windows::NotificationsPanel>,
    /// What agents asked of the app, and what waits for the user's answer.
    pub agent_log: Entity<crate::claude_ide::agent_log::AgentLog>,
    /// What agents chose to show the user.
    pub agent_view: Entity<crate::claude_ide::agent_view::AgentView>,
    pub harness: crate::claude_ide::capabilities::Harness,
    /// The processes SnoutCode runs, and their tool window.
    pub processes: Entity<crate::processes::Processes>,
    pub processes_window: Entity<crate::processes::window::ProcessesWindow>,
    /// Runs, tests and the debugger, and their tool windows.
    pub runs: Entity<crate::run::Runs>,
    /// What the open Playwright project still needs (its packages, its browsers).
    pub pw_setup: Entity<crate::playwright::setup::Setup>,
    /// A Playwright project's tests, runs and history, and their tool window.
    pub pw_tests: Entity<crate::playwright::tests::PwTests>,
    pub tests_window: Entity<crate::playwright::window::TestsWindow>,
    /// Edit Environments, while it shows.
    pub env_dialog: Option<Entity<crate::playwright::env_dialog::EnvDialog>>,
    /// Record at Cursor, while it writes into a tab.
    recording: Option<record_ui::Recording>,
    /// Pick Locator, while its picks go to a tab.
    picking: Option<record_ui::Picking>,
    pub run_window: Entity<crate::run::windows::RunWindow>,
    pub debug_window: Entity<crate::run::windows::RunWindow>,
    pub build_window: Entity<crate::run::windows::RunWindow>,
    /// The Welcome page, while no file is open.
    pub welcome: Entity<WelcomePanel>,
    /// The Edit Configurations dialog, while it shows.
    pub config_dialog: Option<Entity<crate::run::config_dialog::ConfigDialog>>,
    /// View Breakpoints and Evaluate Expression, while they show.
    pub breakpoints_dialog: Option<Entity<crate::run::debug_dialogs::BreakpointsDialog>>,
    pub evaluate_dialog: Option<Entity<crate::run::debug_dialogs::EvaluateDialog>>,
    /// The New Project dialog, while it shows.
    pub new_project: Option<Entity<crate::new_project::NewProjectView>>,
    /// Connect to SSH Host, while it shows.
    pub connect_dialog: Option<Entity<crate::remote::dialog::ConnectDialog>>,
    /// The folder picker of a remote machine, while it shows.
    pub remote_picker: Option<Entity<crate::remote::picker::FolderPicker>>,
    /// Claude Code's connection to this window, when the app runs one.
    pub claude: Option<crate::claude_ide::bridge::Bridge>,
    /// The Structure tool window: the symbols of the file in front.
    pub structure: Entity<crate::lang::structure::StructureWindow>,
    /// The Hierarchy tool window: a type's supertypes or subtypes, a method's calls.
    pub hierarchy: Entity<crate::lang::hierarchy::HierarchyWindow>,
    /// The Claude Changes tool window, and the session's changes it shows.
    pub claude_changes: Entity<crate::claude_ide::panel::ChangesPanel>,
    /// The Git view's Repositories box, with its Commit tab.
    pub repositories: Entity<ProjectsView>,
    /// Every panel the window made, and where it goes when a layout does not place it.
    panels: Vec<(Arc<dyn BasePanelView>, DockPlacement)>,
    /// The project whose tabs show.
    shown: Option<PathBuf>,
    _save_layout: Option<Task<()>>,
    /// The window size the docks' sizes are for, saved with the layout. A window still
    /// opening (too small to be one) leaves it.
    viewport: gpui::Size<gpui::Pixels>,
    /// Where the window is, saved with the layout for the next start.
    placed: Option<gpui::WindowBounds>,
    /// Quitting has begun: the window is going.
    pub quitting: bool,
    /// Quitting hid the window (and the app): the first thing it does.
    pub hidden: bool,
    /// The project's settings file is being read.
    reading_project_settings: bool,
    /// The panels were collapsed for files on their own: a project brings back the saved layout.
    collapsed_for_files: bool,
    _project_settings_poll: Task<()>,
    /// Navigate ▸ Back and Forward: the places jumps left.
    history: nav_history::NavHistory,
    _subscriptions: Vec<Subscription>,
}

/// The width the stripes take from the window, both edges together.
pub const ACTIVITY_W: f32 = 2. * STRIPE_W;

/// What a small window keeps for the editor, and the least a side dock narrows to.
const MIN_CENTER_W: f32 = 300.;
const MIN_DOCK_W: f32 = 180.;

/// The widths of the left and right docks (0 when closed) so that the editor keeps
/// [`MIN_CENTER_W`] of `room`: the wider one gives way first, then both. Never below
/// [`MIN_DOCK_W`].
pub fn docks_fitted(left: f32, right: f32, room: f32) -> (f32, f32) {
    let mut over = left + right + MIN_CENTER_W - room;
    if over <= 0. {
        return (left, right);
    }
    let spare = |w: f32| (w - MIN_DOCK_W).max(0.);
    let (mut wide, mut narrow) = (left.max(right), left.min(right));
    // The wider gives way until the two are level...
    let first = over.min(wide - narrow).min(spare(wide));
    wide -= first;
    over -= first;
    // ...then each gives its share.
    let share = over / if narrow > 0. { 2. } else { 1. };
    wide -= share.min(spare(wide));
    narrow -= share.min(spare(narrow));
    if left >= right { (wide, narrow) } else { (narrow, wide) }
}

/// A window this small is one still opening, not one to keep the docks' share of.
const SIZED: (f32, f32) = (400., 250.);

pub fn sized(s: gpui::Size<gpui::Pixels>) -> bool {
    f32::from(s.width) >= SIZED.0 && f32::from(s.height) >= SIZED.1
}

/// How much the side docks (by width) and the bottom dock (by height) grow or shrink as the
/// window goes from `before` to `now`, keeping their share of it.
pub fn dock_ratio(before: gpui::Size<gpui::Pixels>, now: gpui::Size<gpui::Pixels>) -> (f32, f32) {
    if !sized(before) || !sized(now) {
        return (1., 1.);
    }
    (f32::from(now.width) / f32::from(before.width), f32::from(now.height) / f32::from(before.height))
}

/// The layout format this build writes; a saved layout of another version is ignored.
const LAYOUT_VERSION: usize = 2;

/// How long the tabs stay as they are before the menu bar follows their order.
const MENUS_SETTLE: std::time::Duration = std::time::Duration::from_millis(500);

/// The workspace whose menus the app's menu bar shows: the last to put them up.
pub(crate) struct MenuOwner(pub gpui::EntityId);

impl Global for MenuOwner {}

/// The panels of the window being restored, by name, for the dock's panel registry.
struct PanelPool(HashMap<&'static str, Arc<dyn BasePanelView>>, Vec<Entity<EditorPanel>>);

impl Global for PanelPool {}

/// The first layout: the side panel on the left, the tabs in the center, the console and
/// Output in the bottom dock.
fn default_layout(
    dock: &Entity<DockArea>,
    panels: &[(Arc<dyn BasePanelView>, DockPlacement)],
    window: &mut Window,
    cx: &mut App,
) {
    dock.update(cx, |d, cx| {
        let mut regions = [
            (DockPlacement::Left, DockLayout::tabs(), px(320.)),
            (DockPlacement::Center, DockLayout::tabs(), px(0.)),
            (DockPlacement::Bottom, DockLayout::tabs(), px(260.)),
            (DockPlacement::Right, DockLayout::tabs(), px(300.)),
        ];
        for (view, place) in panels {
            if let Some((_, layout, _)) = regions.iter_mut().find(|(p, _, _)| p == place) {
                *layout = std::mem::replace(layout, DockLayout::tabs()).panel_view(view.clone(), cx);
            }
        }
        for (place, layout, size) in regions {
            if place == DockPlacement::Center {
                d.set_center(layout, window, cx);
            } else {
                d.set_dock(place, layout, window, cx);
                d.set_dock_size(place, size, window, cx);
            }
        }
        // The right stripe's tool windows start hidden.
        if d.is_dock_open(DockPlacement::Right) {
            d.toggle_dock(DockPlacement::Right, window, cx);
        }
    });
}

/// Put back the layout `state` (saved last time, or a project's tabs over the layout as it
/// is), with the panels this window already made; a panel the saved layout lacks (one
/// added since) goes to its usual place. What this build cannot place is left out first:
/// a panel it no longer has, a file deleted since and, unless the tabs are `own` (saved for
/// `project`), a file outside `project` (see [`session::sanitize`]). False when the saved
/// layout cannot be used.
/// Editor tabs open their files again, the caret and the view where they were; they come
/// back too.
fn restore_layout(
    dock: &Entity<DockArea>,
    state: serde_json::Value,
    panels: &[(Arc<dyn BasePanelView>, DockPlacement)],
    project: Option<&std::path::Path>,
    own: bool,
    window: &mut Window,
    cx: &mut App,
) -> (bool, Vec<Entity<EditorPanel>>) {
    if state.get("version").and_then(|v| v.as_u64()) != Some(LAYOUT_VERSION as u64) {
        return (false, Vec::new());
    }
    let pool: HashMap<&'static str, Arc<dyn BasePanelView>> =
        panels.iter().map(|(view, _)| (view.panel_name(cx), view.clone())).collect();
    let names: std::collections::HashSet<String> = pool.keys().map(|n| n.to_string()).collect();
    let keep = session::Keep { panels: &names, editor: crate::editor::PANEL_NAME, project, own, host: None };
    let Ok(state) = serde_json::from_value::<DockAreaState>(session::sanitize(state, &keep)) else {
        return (false, Vec::new());
    };
    for name in pool.keys().copied() {
        register_panel(cx, name, move |_, _, cx| cx.global::<PanelPool>().0[name].clone());
    }
    register_panel(cx, crate::editor::PANEL_NAME, |ctx, window, cx| {
        let class_file = crate::editor::saved_class_file(ctx.state());
        let path = if class_file.is_some() {
            PathBuf::new()
        } else {
            crate::editor::saved_path(ctx.state()).unwrap_or_default()
        };
        let editor = cx.new(|cx| EditorPanel::open(path, window, cx));
        let pinned = crate::editor::saved_pinned(ctx.state());
        editor.update(cx, |e, _| {
            e.close_if_gone = true;
            e.pinned = pinned;
        });
        if let Some((uri, root)) = class_file {
            let loading = "// Loading the class from the Java server…\n".to_owned();
            editor.update(cx, |e, cx| e.show_class_file(uri, root, loading, window, cx));
        } else if let Some((n, text)) = crate::editor::saved_untitled(ctx.state()) {
            editor.update(cx, |e, cx| e.restore_untitled(n, text, window, cx));
        } else if let Some((line, column, scroll)) = crate::editor::saved_view(ctx.state()) {
            editor.update(cx, |e, cx| e.restore_view(line, column, scroll, cx));
        }
        cx.global_mut::<PanelPool>().1.push(editor.clone());
        panel_handle(editor)
    });
    cx.set_global(PanelPool(pool, Vec::new()));
    let loaded = dock.update(cx, |d, cx| d.load(state, window, cx));
    let editors = cx.remove_global::<PanelPool>().1;
    if loaded.is_err() {
        return (false, Vec::new());
    }
    dock.update(cx, |d, cx| {
        // A layout saved before the right stripe's tool windows has no right dock: they
        // join one that starts hidden.
        let had_right = d.has_dock(DockPlacement::Right);
        // The Welcome page only fills a center the layout left empty.
        let center_empty = d.layout(DockPlacement::Center).is_none_or(|t| t.panels().next().is_none());
        for (view, place) in panels {
            if d.panel(view.panel_id(cx)).is_none() && (*place != DockPlacement::Center || center_empty) {
                d.add_panel_view(view.clone(), *place, None, window, cx);
            }
        }
        if !had_right && d.is_dock_open(DockPlacement::Right) {
            d.toggle_dock(DockPlacement::Right, window, cx);
        }
    });
    (true, editors)
}

/// Only the editor shows: the left, right and bottom panels collapse.
fn collapse_docks(dock: &Entity<DockArea>, window: &mut Window, cx: &mut App) {
    dock.update(cx, |d, cx| {
        for place in [DockPlacement::Left, DockPlacement::Right, DockPlacement::Bottom] {
            if d.is_dock_open(place) {
                d.toggle_dock(place, window, cx);
            }
        }
    });
}

impl Workspace {
    pub fn new(model: Entity<Model>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let cx_ws = cx.weak_entity();
        // Restored editor tabs start with the settings' defaults.
        let defaults = crate::editor::EditorDefaults::of(&model.read(cx).settings);
        cx.set_global(defaults);
        // The language servers come first: restored editor tabs connect to them.
        let hub = cx.new(|cx| crate::lang::LangHub::new(model.clone(), cx));
        cx.set_global(crate::lang::hub::HubHandle(hub.clone()));
        // The window first: the Java servers start once it has drawn (see `render`).
        hub.update(cx, |h, _| h.paused = true);
        let runs = cx.new(|cx| crate::run::Runs::new(model.clone(), hub.clone(), cx));
        cx.set_global(crate::run::RunsHandle(runs.clone()));
        let pw_setup = cx.new(|cx| crate::playwright::setup::Setup::new(model.clone(), runs.clone(), cx));
        cx.set_global(crate::playwright::setup::SetupHandle(pw_setup.clone()));
        cx.observe(&pw_setup, |_, _, cx| cx.notify()).detach();
        let pw_tests = cx.new(|cx| crate::playwright::tests::PwTests::new(model.clone(), runs.clone(), cx));
        cx.set_global(crate::playwright::tests::PwTestsHandle(pw_tests.clone()));
        cx.observe(&pw_tests, |_, _, cx| cx.notify()).detach();
        let marks = runs.read(cx).marks.clone();
        cx.set_global(crate::run::MarksHandle(marks));
        let processes = cx.new(|cx| crate::processes::Processes::new(model.clone(), hub.clone(), runs.clone(), cx));
        cx.set_global(crate::processes::ProcessesHandle(processes.clone()));
        let spring = cx.new(|cx| crate::spring::Spring::new(runs.clone(), hub.clone(), model.clone(), cx));
        cx.set_global(crate::spring::SpringHandle(spring.clone()));
        let problems = cx.new(|cx| crate::lang::panels::ProblemsPanel::new(hub.clone(), window, cx));
        let references = cx.new(|cx| crate::lang::panels::ReferencesPanel::new(hub.clone(), cx));
        let projects = cx.new(|cx| ProjectsView::new(model.clone(), window, cx));
        let files = cx.new(|cx| crate::files::FileTree::new(model.clone(), cx));
        let models = cx.new(|cx| crate::project_model::ProjectModels::new(model.clone(), Some(hub.clone()), cx));
        cx.set_global(crate::project_model::ProjectModelsHandle(models.clone()));
        let project =
            cx.new(|cx| crate::project_view::ProjectView::new(model.clone(), files.clone(), models.clone(), cx));
        let side = cx.new(|cx| SidePanel::new(model.clone(), files, project.clone(), cx));
        let welcome = cx.new(|cx| WelcomePanel::new(model.clone(), window, cx));
        let output = cx.new(|cx| OutputPanel::new(model.clone(), cx));
        let console = crate::console::build(&model, window, cx);
        let console_view = console.as_ref().map(|c| c.view());
        let git = cx.new(|cx| GitView::new(model.clone(), projects.clone().into(), console_view, window, cx));
        let (dock, _skin) = crate::tabs::dock_area("snout-code", Some(LAYOUT_VERSION), window, cx);

        // Every panel, where it goes when the saved layout does not place it.
        let mut panels: Vec<(Arc<dyn BasePanelView>, DockPlacement)> = vec![
            (panel_handle(side.clone()), DockPlacement::Left),
            (panel_handle(welcome.clone()), DockPlacement::Center),
        ];
        let terminal = crate::console::build_terminal(&model, cx);
        let gradle = cx.new(|cx| crate::run::gradle_window::GradleWindow::new(runs.clone(), cx));
        let maven = cx.new(|cx| crate::run::maven_window::MavenWindow::new(runs.clone(), cx));
        use crate::run::Place;
        use crate::run::windows::RunWindow;
        let run_window = cx.new(|cx| RunWindow::new(runs.clone(), Place::Run, window, cx));
        let debug_window = cx.new(|cx| RunWindow::new(runs.clone(), Place::Debug, window, cx));
        let build_window = cx.new(|cx| RunWindow::new(runs.clone(), Place::Build, window, cx));
        let tests_window = cx.new(|cx| crate::playwright::window::TestsWindow::new(pw_tests.clone(), window, cx));
        let cypress_window =
            cx.new(|cx| crate::cypress::window::CypressWindow::new(pw_tests.clone(), runs.clone(), cx));
        let browser = cx.new(|cx| crate::browser::window::BrowserWindow::new(runs.clone(), window, cx));
        let notifications = cx.new(|cx| crate::tool_windows::NotificationsPanel::new(model.clone(), cx));
        let claude_changes = cx.new(|cx| crate::claude_ide::panel::ChangesPanel::new(cx_ws.clone(), cx));
        let agent_log = cx.new(|_| crate::claude_ide::agent_log::AgentLog::default());
        let agent_log_panel = cx.new(|cx| crate::claude_ide::agent_log::AgentLogPanel::new(agent_log.clone(), cx));
        let agent_view = cx.new(|_| crate::claude_ide::agent_view::AgentView::default());
        let ws_handle = cx.weak_entity();
        let agent_view_panel =
            cx.new(|cx| crate::claude_ide::agent_view::AgentViewPanel::new(agent_view.clone(), ws_handle, cx));
        let processes_window = cx.new(|cx| crate::processes::window::ProcessesWindow::new(processes.clone(), cx));
        let spring_window = cx.new(|cx| crate::spring::window::SpringWindow::new(spring.clone(), window, cx));
        let structure = cx.new(|cx| crate::lang::structure::StructureWindow::new(window, cx));
        let hierarchy = cx.new(|cx| crate::lang::hierarchy::HierarchyWindow::new(hub.clone(), cx));
        let mut tabs = Tabs {
            welcome: PanelId::from(welcome.entity_id()),
            console: None,
            terminal: terminal.panel_id(cx),
            output: PanelId::from(output.entity_id()),
            problems: PanelId::from(problems.entity_id()),
            gradle: PanelId::from(gradle.entity_id()),
            maven: PanelId::from(maven.entity_id()),
            cypress: PanelId::from(cypress_window.entity_id()),
            browser: PanelId::from(browser.entity_id()),
            spring: PanelId::from(spring_window.entity_id()),
            notifications: PanelId::from(notifications.entity_id()),
            claude_changes: PanelId::from(claude_changes.entity_id()),
            structure: PanelId::from(structure.entity_id()),
            hierarchy: PanelId::from(hierarchy.entity_id()),
            run: PanelId::from(run_window.entity_id()),
            debug: PanelId::from(debug_window.entity_id()),
            build: PanelId::from(build_window.entity_id()),
            processes: PanelId::from(processes_window.entity_id()),
            agent_log: PanelId::from(agent_log_panel.entity_id()),
            agent_view: PanelId::from(agent_view_panel.entity_id()),
            tests: PanelId::from(tests_window.entity_id()),
        };
        if let Some(console) = console {
            tabs.console = Some(console.panel_id(cx));
            panels.push((console, DockPlacement::Bottom));
        }
        panels.push((terminal, DockPlacement::Bottom));
        panels.push((panel_handle(output.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(problems.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(references.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(run_window.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(debug_window.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(build_window.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(processes_window.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(agent_log_panel), DockPlacement::Bottom));
        panels.push((panel_handle(agent_view_panel), DockPlacement::Right));
        panels.push((panel_handle(tests_window.clone()), DockPlacement::Bottom));
        panels.push((panel_handle(structure.clone()), DockPlacement::Right));
        panels.push((panel_handle(hierarchy.clone()), DockPlacement::Right));
        panels.push((panel_handle(gradle.clone()), DockPlacement::Right));
        panels.push((panel_handle(maven.clone()), DockPlacement::Right));
        panels.push((panel_handle(cypress_window.clone()), DockPlacement::Right));
        panels.push((panel_handle(browser.clone()), DockPlacement::Right));
        panels.push((panel_handle(spring_window.clone()), DockPlacement::Right));
        panels.push((panel_handle(notifications.clone()), DockPlacement::Right));
        panels.push((panel_handle(claude_changes.clone()), DockPlacement::Right));

        let viewport = window.viewport_size();
        let now = (f32::from(viewport.width), f32::from(viewport.height));
        let saved_in = model.read(cx).settings.dock_window;
        // Too small to be the window yet: the docks keep their saved sizes until it is.
        let docks_for = match saved_in {
            Some((w, h)) if !sized(viewport) => gpui::size(px(w), px(h)),
            _ => viewport,
        };
        let mut saved = model
            .read(cx)
            .settings
            .dock
            .clone()
            .map(|s| if sized(viewport) { session::scale_docks(s, saved_in, now) } else { s });
        // Files on their own: the tabs of the project last open stay out of it.
        if model.read(cx).files_alone {
            saved = saved.map(|state| session::with_center(state, session::empty_tabs()));
        }
        let root = model.read(cx).project_root();
        // The project's own tabs, as saved for it, in place of the layout's: those may be
        // another project's, opened last time.
        let session = root.as_ref().and_then(|r| model.read(cx).settings.sessions.get(r).cloned());
        let own = session.is_some();
        if let (Some(center), false) = (session, model.read(cx).files_alone) {
            saved = saved.map(|state| session::with_center(state, center));
        }
        let restored = match saved.clone() {
            Some(state) => restore_layout(&dock, state, &panels, root.as_deref(), own, window, cx),
            None => (false, Vec::new()),
        };
        // A layout this build cannot use (an earlier build's) gives way to the usual one;
        // the project's files it had open open again in it.
        let mut reopen = Vec::new();
        if !restored.0 {
            default_layout(&dock, &panels, window, cx);
            if let (Some(saved), Some(root)) = (&saved, &root) {
                reopen = session::editor_files(saved, crate::editor::PANEL_NAME);
                // A file gone since closes its tab once it is found so (off the UI thread).
                reopen.retain(|p| own || p.starts_with(root));
            }
        }
        let open = model.read(cx).settings.console_open;
        // The console's dock opens as the console was left; another dock as the layout has it.
        let console_dock = tabs
            .console
            .and_then(|id| stripes::dock_of(dock.read(cx), id))
            .filter(|p| *p != DockPlacement::Left)
            .unwrap_or(DockPlacement::Bottom);
        dock.update(cx, |d, cx| {
            d.set_dock_collapsible(DockPlacement::Bottom, true, window, cx);
            d.set_dock_collapsible(DockPlacement::Right, true, window, cx);
            if d.is_dock_open(console_dock) != open {
                d.toggle_dock(console_dock, window, cx);
            }
        });
        // Before the subscriptions: nothing of this is saved as the user's choice.
        let files_alone = model.read(cx).files_alone;
        if files_alone {
            collapse_docks(&dock, window, cx);
        }

        let subscriptions = vec![
            // With the theme on System, the window turns light or dark when the Mac does.
            theme::follow_system(window),
            cx.observe_in(&model, window, |this, model, window, cx| {
                // A project opened with none open before: its tabs come back.
                let root = model.read(cx).project_root();
                if root != this.shown {
                    let was = std::mem::replace(&mut this.shown, root.clone());
                    if was.is_none() && root.is_some() {
                        this.load_session(window, cx);
                    }
                }
                // A new commit (or another branch): the editors' gutters compare with it.
                let head = model.read(cx).log.first().map(|c| c.id.clone());
                if head != this.head {
                    this.head = head;
                    for editor in this.editors(cx) {
                        editor.update(cx, |e, cx| e.refresh_head(cx));
                    }
                }
                this.ensure_project_server(cx);
                cx.notify()
            }),
            // A card closed with no answer turns the agent's call down; the next waits its turn.
            cx.observe(&model, |this, _, cx| {
                if !this.harness.is_idle() {
                    // After the events of this change: closing the card comes before the answer.
                    let ws = cx.entity();
                    cx.defer(move |cx| ws.update(cx, crate::claude_ide::capabilities::next_ask));
                }
            }),
            cx.observe_window_bounds(window, |this, window, _| {
                this.placed = Some(crate::window_place::keep_restore(this.placed, window.window_bounds()));
            }),
            cx.subscribe_in(&dock, window, |this, _, e: &DockEvent, window, cx| {
                if matches!(e, DockEvent::LayoutChanged) {
                    this.keep_welcome(window, cx);
                    this.refresh_tool_places(cx);
                    this.save_layout_soon(cx);
                }
            }),
            // The collapse control of the console's dock shows or hides the console too.
            cx.subscribe(&dock, |this, _, e: &DockToggleEvent, cx| {
                if e.placement() == this.placement_of(Tool::Claude, cx) {
                    this.note_console_open(e.is_open(), cx);
                }
            }),
            cx.subscribe_in(&model, window, Self::on_model_event),
            cx.subscribe_in(&hub, window, Self::on_hub_event),
            cx.subscribe_in(&problems, window, |this, _, e: &crate::lang::panels::ProblemsEvent, window, cx| {
                let crate::lang::panels::ProblemsEvent::AskToFix { path, lines, text } = e;
                crate::claude_ide::bridge::ask_to_fix(this, path.clone(), *lines, text, window, cx);
            }),
            cx.subscribe_in(&runs, window, Self::on_runs_event),
            cx.subscribe_in(&spring, window, Self::on_spring_event),
            cx.subscribe_in(&project, window, |this, _, e: &crate::project_view::ProjectViewEvent, window, cx| {
                let crate::project_view::ProjectViewEvent::OpenClass { package, class } = e;
                this.open_library_class(package.clone(), class.clone(), window, cx);
            }),
            // The status bar lists the Scala compile and the Gradle runs among the tasks.
            cx.observe(&runs, |this, _, cx| this.status.update(cx, |_, cx| cx.notify())),
            // The status bar lists the model's sync among the background tasks.
            cx.observe(&models, |this, _, cx| {
                this.status.update(cx, |_, cx| cx.notify());
                cx.notify()
            }),
            // Coming back to the window, re-read the repository and count again, so
            // changes made elsewhere (terminal, editor, an agent) show up at once.
            cx.observe_window_activation(window, |this, window, cx| {
                if window.is_window_active() {
                    crate::platform::clear_attention();
                    // Another window's menus up, this one's go up again.
                    if cx.try_global::<MenuOwner>().map(|o| o.0) != Some(cx.entity_id()) {
                        this.menu_checks = None;
                    }
                    cx.notify();
                } else {
                    this.menu_pending = None;
                    this._menu_later = None;
                    // Leaving the window saves every tab (Settings ▸ Editor ▸ Saving).
                    let editors = this.editors(cx);
                    this.autosave(&editors, cx);
                }
                if window.is_window_active() && this.model.read(cx).job.is_none() {
                    this.model.update(cx, |m, cx| {
                        m.refresh(cx);
                        m.survey(true, cx);
                        cx.notify();
                    });
                }
            }),
        ];
        let status = cx.new(|cx| StatusBar::new(model.clone(), cx));
        status.update(cx, |s, cx| s.set_hub(hub.clone(), cx));
        let update_toast = cx.new(crate::updates::UpdateToast::new);
        let mut this = Self {
            viewport: docks_for,
            // Opened maximised: the size to go back to is the one saved.
            placed: Some(crate::window_place::keep_restore(
                crate::window_place::dir(model.read(cx), cx)
                    .and_then(|dir| crate::window_place::load(&dir))
                    .map(|p| p.window_bounds()),
                window.window_bounds(),
            )),
            model,
            dock,
            side,
            git,
            tabs,
            menu_checks: None,
            menu_pending: None,
            _menu_later: None,
            menus_held: false,
            menu_bar: crate::platform::IN_WINDOW_MENUS.then(|| crate::menu_bar::MenuBar::new(cx)),
            focus: cx.focus_handle(),
            title: String::new(),
            search: None,
            find_in_files: None,
            replace_undo: None,
            editors: Vec::new(),
            head: None,
            status,
            update_toast,
            tour: None,
            hub,
            problems,
            references,
            branch_popup: None,
            settings_sheet: None,
            settings_page: None,
            project_kind: None,
            project_structure: None,
            gradle,
            maven,
            cypress: cypress_window,
            browser,
            spring_window,
            spring,
            notifications,
            processes,
            processes_window,
            agent_log,
            agent_view,
            harness: Default::default(),
            runs,
            pw_setup,
            pw_tests,
            tests_window,
            run_window,
            debug_window,
            build_window,
            welcome,
            config_dialog: None,
            env_dialog: None,
            recording: None,
            picking: None,
            breakpoints_dialog: None,
            evaluate_dialog: None,
            new_project: None,
            connect_dialog: None,
            remote_picker: None,
            claude: None,
            structure,
            hierarchy,
            claude_changes,
            repositories: projects,
            panels,
            shown: root.clone(),
            _save_layout: None,
            quitting: false,
            hidden: false,
            reading_project_settings: false,
            collapsed_for_files: files_alone,
            history: Default::default(),
            _project_settings_poll: Task::ready(()),
            _subscriptions: subscriptions,
        };
        crate::claude_ide::bridge::start(&mut this, window, cx);
        this.model.update(cx, |m, _| m.confirm_switch = true);
        // The project's own settings: read now, and again when the project or the file
        // changes (its stamp is looked at every second; a project change at once).
        // The user's settings file, which an editor tab may change, likewise.
        if let Some(file) = this.model.read(cx).store_file() {
            cx.set_global(crate::editor::settings_lang::UserSettingsFile(file));
        }
        this.check_project_settings(true, window, cx);
        this._project_settings_poll = cx.spawn_in(window, async move |this, cx| {
            for tick in 1u64.. {
                cx.background_executor().timer(std::time::Duration::from_millis(250)).await;
                let ok = this.update_in(cx, |this, window, cx| {
                    let stat = tick % 4 == 0;
                    this.check_project_settings(stat, window, cx);
                    if stat {
                        this.check_user_settings(window, cx);
                    }
                });
                if ok.is_err() {
                    break;
                }
            }
        });
        // The keyboard never stays with something no longer drawn (a tool window hidden with
        // its dock, or put behind another tab, a terminal most of all): keys and the window's
        // actions, the tool windows' header buttons among them, would reach nothing. It
        // comes back to the editor in front, or else to the window.
        let lost = cx.on_focus_lost(window, |this, window, cx| {
            let editor = (this.side.read(cx).activity == Activity::Project)
                .then(|| this.status.read(cx).editor())
                .flatten()
                .map(|e| gpui::Focusable::focus_handle(e.read(cx).state.read(cx), cx));
            window.focus(&editor.unwrap_or_else(|| this.focus.clone()), cx);
        });
        this._subscriptions.push(lost);
        this.adopt_editors(restored.1, window, cx);
        this.refresh_tool_places(cx);
        for path in reopen {
            let editor = this.reveal_file(path, false, true, window, cx);
            editor.update(cx, |e, _| e.close_if_gone = true);
        }
        // What the user arranged is kept on the way out: the caret and the view of each
        // tab move without saying so.
        cx.on_app_quit(|this, cx| {
            this.save_layout(cx);
            async {}
        })
        .detach();
        // Open on the activity the window showed last (files on their own show only the editor).
        if let Some(activity) = this.model.read(cx).settings.activity.filter(|_| !files_alone) {
            this.show_activity(activity, window, cx);
        }
        let size = this.model.read(cx).settings.editor_font_size;
        cx.set_global(crate::editor::EditorFont(size.clamp(crate::editor::FONT_MIN, crate::editor::FONT_MAX)));
        // Closing the last window quits: as ⌘Q does, asking first if need be. Another
        // window closes on its own, asking about its unsaved changes.
        let weak = cx.weak_entity();
        cx.set_global(quit::CurrentWorkspace(weak.clone()));
        window.on_window_should_close(cx, move |window, cx| {
            weak.update(cx, |this, cx| this.window_should_close(window, cx)).unwrap_or(true)
        });
        window.focus(&this.focus, cx);
        if this.model.update(cx, |m, _| std::mem::take(&mut m.collapse_panels)) && !files_alone {
            this.only_the_editor(window, cx);
        }
        // A file named on the command line.
        if let Some((path, at)) = this.model.update(cx, |m, _| m.pending_file.take()) {
            this.open_file(path, at, false, window, cx);
        }
        this
    }

    /// A file came from the system: only the editor shows. The Git view gives way first, or
    /// opening the file would bring the left panel back.
    fn only_the_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side.read(cx).activity == Activity::Git {
            self.side.update(cx, |s, cx| {
                s.activity = Activity::Project;
                cx.notify();
            });
        }
        collapse_docks(&self.dock, window, cx);
    }

    /// Make the editors' font larger or smaller by `by` points, or the usual size again.
    pub fn zoom(&mut self, by: Option<f32>, cx: &mut Context<Self>) {
        let size = match by {
            Some(by) => (crate::editor::font_size(cx) + by).clamp(crate::editor::FONT_MIN, crate::editor::FONT_MAX),
            None => crate::look::MONO_SIZE,
        };
        cx.set_global(crate::editor::EditorFont(size));
        self.model.update(cx, |m, _| {
            m.settings.editor_font_size = size;
            m.persist();
        });
        for editor in self.editors(cx) {
            editor.update(cx, |_, cx| cx.notify());
        }
    }

    /// ⌘W: close the editor tab with the keyboard, asking first if it has changes.
    pub fn close_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let focused = self
            .editors(cx)
            .into_iter()
            .find(|e| gpui::Focusable::focus_handle(e.read(cx).state.read(cx), cx).contains_focused(window, cx));
        let Some(editor) = focused else { return };
        let dock = self.dock.clone();
        let e = editor.clone();
        crate::editor::confirm_close(Some(editor), window, cx, move |window, cx| {
            dock.update(cx, |d, cx| d.remove_panel(e, window, cx));
        });
    }

    /// Open the file of the tab closed last again (one still open is passed by).
    pub fn reopen_closed_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let open: Vec<PathBuf> = self.editors(cx).iter().map(|e| e.read(cx).path.clone()).collect();
        let next =
            cx.try_global::<crate::editor::ClosedTabs>().and_then(|c| c.0.iter().rposition(|p| !open.contains(p)));
        let Some(at) = next else { return };
        let path = cx.global_mut::<crate::editor::ClosedTabs>().0.remove(at);
        self.open_file(path, None, false, window, cx);
    }

    /// Close the editor tab whose panel is `id` (asking first about unsaved changes): even
    /// the last one, the dock's own refusal to empty a group notwithstanding.
    pub fn close_editor(&mut self, id: u64, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.editors(cx).into_iter().find(|e| e.entity_id().as_u64() == id) else { return };
        let dock = self.dock.clone();
        let e = editor.clone();
        crate::editor::confirm_close(Some(editor), window, cx, move |window, cx| {
            dock.update(cx, |d, cx| d.remove_panel(e, window, cx));
        });
    }

    /// New File: make `path` (and its folders) on the host, empty, unless it is there, and
    /// open it.
    pub fn create_file(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        let host = crate::host::host(cx);
        let made = cx.background_executor().spawn({
            let path = path.clone();
            async move {
                if host.exists(&path) {
                    return Ok(());
                }
                if let Some(dir) = path.parent() {
                    host.create_dir_all(dir)?;
                }
                host.write(&path, b"")
            }
        });
        cx.spawn_in(window, async move |ws, cx| {
            let made = made.await;
            let _ = ws.update_in(cx, |ws, window, cx| match made {
                Ok(()) => {
                    ws.open_file(path, None, true, window, cx);
                    ws.model.update(cx, |m, cx| m.refresh(cx));
                }
                Err(e) => ws.model.update(cx, |m, cx| {
                    m.message = t!("workspace-could-not-make", path = (path.display()).to_string(), e = e.to_string());
                    cx.notify();
                }),
            });
        })
        .detach();
    }

    /// Ask about the tabs with unsaved changes, if any, and go on with `then` once they are
    /// saved or dropped; Cancel (or a save that fails) stops there. True when nothing had
    /// to be asked and `then` ran at once.
    fn settle_unsaved(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        then: impl FnOnce(&mut Self, &mut Window, &mut Context<Self>) + 'static,
    ) -> bool {
        let dirty: Vec<Entity<EditorPanel>> = self.editors(cx).into_iter().filter(|e| e.read(cx).dirty).collect();
        if dirty.is_empty() {
            then(self, window, cx);
            return true;
        }
        let names = dirty.iter().map(|e| e.read(cx).tab_name().to_string()).collect();
        let answer = crate::dialogs::ask_to_save(names, window, cx);
        let this = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                let Ok(answer) = answer.await else { return };
                match answer {
                    SaveAnswer::Save => {
                        // Written off the UI thread; a save that fails stops here.
                        let Ok(saves) = cx
                            .update(|_, cx| dirty.iter().map(|e| e.update(cx, |e, cx| e.save(cx))).collect::<Vec<_>>())
                        else {
                            return;
                        };
                        let mut all = true;
                        for s in saves {
                            all &= s.await;
                        }
                        if !all {
                            return;
                        }
                    }
                    SaveAnswer::DontSave => {
                        let _ = cx.update(|_, cx| {
                            for e in &dirty {
                                e.update(cx, |e, cx| e.discard(cx));
                            }
                        });
                    }
                }
                let _ = cx.update(|window, cx| {
                    let _ = this.update(cx, |this, cx| then(this, window, cx));
                });
            })
            .detach();
        false
    }

    /// Before the window closes or the app quits: true when no tab has unsaved changes.
    /// Otherwise ask whether to save them; the answer saves (or drops) them and closes
    /// the window (or quits) itself.
    pub fn confirm_unsaved(&mut self, quit: bool, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let dirty = self.editors(cx).into_iter().any(|e| e.read(cx).dirty);
        if !dirty {
            return true;
        }
        self.settle_unsaved(window, cx, move |_, window, cx| {
            if quit {
                cx.quit();
            } else {
                window.remove_window();
            }
        });
        false
    }

    /// File ▸ Close Project: ask about unsaved changes first, then keep the project's tabs
    /// for when it opens again, close them and the project, and show the Welcome page.
    pub fn close_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.model.read(cx).project_open() {
            return;
        }
        self.settle_unsaved(window, cx, |this, _, cx| {
            this.stash_session(cx);
            this.send(Action::CloseRepo, cx);
        });
    }

    /// Another project is to open in place of this one: settle the unsaved tabs, keep
    /// this project's tabs for when it opens again, open the other, and bring back its
    /// tabs (or the Welcome page).
    fn switch_project(&mut self, path: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        // A file of the other project (Open on a file) opens once the switch is done.
        let file = self.model.update(cx, |m, _| m.pending_file.take());
        self.settle_unsaved(window, cx, move |this, window, cx| {
            this.stash_session(cx);
            if this.model.update(cx, |m, cx| m.switch_project(&path, cx)) {
                this.shown = this.model.read(cx).project_root();
                cx.set_global(crate::editor::ClosedTabs::default());
                this.load_session(window, cx);
                if let Some((path, at)) = file {
                    this.open_file(path, at, false, window, cx);
                }
            }
            cx.notify();
        });
    }

    /// Keep the open project's editor tabs (the center of the layout) for when it opens
    /// again, and save the layout.
    fn stash_session(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.model.read(cx).project_root() else { return };
        let Ok(full) = serde_json::to_value(self.dock.read(cx).dump(cx)) else { return };
        let center = full.get("center").cloned().unwrap_or_else(session::empty_tabs);
        let size = (f32::from(self.viewport.width), f32::from(self.viewport.height));
        self.model.update(cx, |m, _| {
            m.settings.dock_window = Some(size);
            let recent = m.recent_projects();
            m.settings.sessions.insert(root.clone(), center);
            m.settings.sessions.retain(|p, _| *p == root || recent.contains(p));
            m.settings.dock = Some(full);
            m.persist();
        });
    }

    /// Bring back the open project's editor tabs as it left them, in place of those
    /// showing; a project without saved tabs shows the Welcome page.
    fn load_session(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.model.read(cx).project_root();
        let center = project
            .as_ref()
            .and_then(|p| self.model.read(cx).settings.sessions.get(p).cloned())
            .unwrap_or_else(session::empty_tabs);
        // The panels collapsed for files on their own open again as they were saved.
        let saved = std::mem::take(&mut self.collapsed_for_files).then(|| self.model.read(cx).settings.dock.clone());
        let size = (f32::from(window.viewport_size().width), f32::from(window.viewport_size().height));
        let saved_in = self.model.read(cx).settings.dock_window;
        let full = match saved.flatten() {
            Some(saved) if sized(window.viewport_size()) => {
                self.viewport = window.viewport_size();
                session::scale_docks(saved, saved_in, size)
            }
            Some(saved) => saved,
            None => {
                let Ok(full) = serde_json::to_value(self.dock.read(cx).dump(cx)) else { return };
                full
            }
        };
        let state = session::with_center(full, center);
        let (loaded, editors) = restore_layout(&self.dock, state, &self.panels, project.as_deref(), true, window, cx);
        if !loaded {
            return;
        }
        self.editors.retain(|e| e.upgrade().is_some());
        self.set_active_editor(None, cx);
        self.adopt_editors(editors, window, cx);
        // The keyboard was in a tab that went: it goes to the tab in front, or the window.
        match self.status.read(cx).editor() {
            Some(editor) => editor.update(cx, |e, cx| e.state.update(cx, |s, cx| s.focus(window, cx))),
            None => window.focus(&self.focus, cx),
        }
        self.save_layout_soon(cx);
    }

    /// Editor tabs a layout brought back: the workspace follows them, a library class
    /// fills once the server can show it, and the Welcome page does not stay beside them.
    fn adopt_editors(&mut self, editors: Vec<Entity<EditorPanel>>, window: &mut Window, cx: &mut Context<Self>) {
        if !editors.is_empty() {
            let welcome = self.welcome.clone();
            self.dock.update(cx, |d, cx| d.remove_panel(welcome, window, cx));
        }
        for editor in editors {
            self.track_editor(&editor, window, cx);
            if let Some((uri, root)) = editor.read(cx).class_file.clone() {
                self.load_class_file(editor, root, uri, None, window, cx);
            }
        }
        // The tab in front is the one the status bar follows.
        let fronts = self.front_panels(cx);
        let front = self.editors(cx).into_iter().find(|e| fronts.contains(&PanelId::from(e.entity_id())));
        self.set_active_editor(front.as_ref(), cx);
    }

    /// The project closed: its editor tabs go, and the Welcome page comes forward.
    fn after_close(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editors = self.editors(cx);
        let welcome = self.tabs.welcome;
        let page = self.welcome.clone();
        self.dock.update(cx, |d, cx| {
            for e in editors {
                d.remove_panel(e, window, cx);
            }
            if d.panel(welcome).is_none() {
                d.add_panel_view(panel_handle(page), DockPlacement::Center, None, window, cx);
            }
            d.select_panel(welcome, window, cx);
        });
        self.editors.clear();
        self.set_active_editor(None, cx);
        window.focus(&self.focus, cx);
        cx.notify();
    }

    /// The center is never left empty: with its last tab closed, the Welcome page comes
    /// back in its place.
    fn keep_welcome(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dock = self.dock.read(cx);
        let empty = dock.layout(DockPlacement::Center).is_none_or(|t| t.panels().next().is_none());
        if empty {
            let page = panel_handle(self.welcome.clone());
            self.dock.update(cx, |d, cx| d.add_panel_view(page, DockPlacement::Center, None, window, cx));
        }
    }

    /// Keep `editor` among the tabs, and follow it when it gets the keyboard.
    fn track_editor(&mut self, editor: &Entity<EditorPanel>, window: &mut Window, cx: &mut Context<Self>) {
        self.editors.push(editor.downgrade());
        self._subscriptions.push(cx.subscribe_in(editor, window, |this, editor, e: &EditorEvent, window, cx| {
            match e {
                EditorEvent::Focused => this.set_active_editor(Some(editor), cx),
                // The other views of the same file (a split) follow.
                EditorEvent::Changed => {
                    let twins = this.twins_of(editor, cx);
                    if !twins.is_empty() {
                        let text = editor.read(cx).text(cx);
                        for twin in twins {
                            twin.update(cx, |t, cx| t.sync_from(&text, window, cx));
                        }
                    }
                }
                EditorEvent::Saved => {
                    let disk = editor.read(cx).disk_stamp();
                    for twin in this.twins_of(editor, cx) {
                        twin.update(cx, |t, cx| t.mark_saved(disk, cx));
                    }
                }
                EditorEvent::Reloaded(before) => {
                    crate::claude_ide::bridge::followed_reload(this, editor, before, window, cx)
                }
                EditorEvent::Discarded => {
                    let e = editor.clone();
                    this.dock.update(cx, |d, cx| d.remove_panel(e, window, cx));
                }
                EditorEvent::CaretMoved => this.save_layout_soon(cx),
                EditorEvent::Claude(r) => crate::claude_ide::bridge::editor_request(this, editor, r, window, cx),
                EditorEvent::AgentLines => crate::claude_ide::bridge::take_lines(this, editor, cx),
                EditorEvent::Jumped(from) => {
                    if let Some(place) = nav_history::place_of(editor, Some(*from), cx) {
                        this.history.note(place);
                        cx.notify();
                    }
                }
                EditorEvent::OpenLink(path) => {
                    let action = Action::OpenFile(path.clone(), None);
                    this.model.update(cx, |m, cx| m.handle(action, cx));
                }
                EditorEvent::Git(r) => {
                    use crate::editor::GitRequest;
                    let action = match r.clone() {
                        GitRequest::Select(id) => Action::SelectCommit(id),
                        GitRequest::ShowInLog(id) => Action::ShowCommit(id),
                        GitRequest::ShowDiff(id, path) => Action::ShowCommitFile(id, path),
                    };
                    this.model.update(cx, |m, cx| m.handle(action, cx));
                }
            }
        }));
    }

    /// The other editor tabs showing the same file as `editor`.
    fn twins_of(&self, editor: &Entity<EditorPanel>, cx: &App) -> Vec<Entity<EditorPanel>> {
        let path = &editor.read(cx).path;
        // A new file (Untitled-N) has no path yet: each is a file of its own.
        if path.as_os_str().is_empty() {
            return Vec::new();
        }
        self.editors(cx)
            .into_iter()
            .filter(|e| e.entity_id() != editor.entity_id() && &e.read(cx).path == path)
            .collect()
    }

    /// Show the editor in front again in a new tab group to its right, as a second view
    /// of the same file: what is typed in one shows in the other.
    pub fn split_right(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use gpui_component::dock::InsertTarget;
        let Some(editor) = self.active_editor(window, cx) else { return };
        let path = editor.read(cx).path.clone();
        let text = editor.read(cx).text(cx);
        let twin = cx.new(|cx| EditorPanel::open(path, window, cx));
        twin.update(cx, |t, cx| t.sync_from(&text, window, cx));
        self.track_editor(&twin, window, cx);
        let (from, to) = (PanelId::from(editor.entity_id()), PanelId::from(twin.entity_id()));
        let view = panel_handle(twin.clone());
        self.dock.update(cx, |d, cx| {
            let node = d.layout(DockPlacement::Center).and_then(|t| t.find_panel_node(from));
            d.add_panel_view(view, DockPlacement::Center, None, window, cx);
            if let Some(node) = node {
                let target = InsertTarget::Split { node, placement: gpui_component::Placement::Right, size: None };
                d.move_panel(to, target, window, cx);
            }
            d.select_panel(to, window, cx);
        });
        // The new view shows what the other did, the caret where it was: no jump.
        let (at, scroll) = {
            let s = editor.read(cx).state.read(cx);
            (s.cursor_position(), -f32::from(s.scroll_offset().y))
        };
        twin.update(cx, |t, cx| {
            t.restore_view(at.line, at.character, scroll, cx);
            t.state.update(cx, |s, cx| s.focus(window, cx));
        });
        self.set_active_editor(Some(&twin), cx);
    }

    /// The command palette: every command, with the shortcut it has where the keyboard
    /// is now. The chosen one runs there.
    pub fn open_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = window.focused(cx);
        let recent = self.model.read(cx).recent_projects();
        let commands: Vec<crate::search::Command> = menus::commands(&recent)
            .into_iter()
            .map(|(name, action)| {
                let binding = match &before {
                    Some(f) => window.highest_precedence_binding_for_action_in(&*action, f),
                    None => window.highest_precedence_binding_for_action(&*action),
                }
                .or_else(|| window.highest_precedence_binding_for_action(&*action));
                let keys = binding.map(|b| crate::keymap::binding_label(&b, cx));
                crate::search::Command { name, action, keys }
            })
            .collect();
        let model = self.model.clone();
        let view = cx.new(|cx| SearchView::new(model, PathBuf::new(), Mode::Commands, window, cx));
        view.update(cx, |v, cx| v.set_commands(commands, cx));
        cx.subscribe_in(&view, window, move |this, _, e: &SearchEvent, window, cx| match e {
            SearchEvent::Run(action) => {
                this.search = None;
                match &before {
                    Some(f) => window.focus(f, cx),
                    None => window.focus(&this.focus, cx),
                }
                window.dispatch_action(action.boxed_clone(), cx);
                cx.notify();
            }
            _ => {
                this.search = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
        })
        .detach();
        let v = view.clone();
        cx.defer_in(window, move |_, window, cx| v.update(cx, |v, cx| v.focus_input(window, cx)));
        self.search = Some(view);
        cx.notify();
    }

    /// The editor in front changed: the status bar, the file tree and the Cypress window
    /// follow it.
    pub fn set_active_editor(&mut self, editor: Option<&Entity<EditorPanel>>, cx: &mut Context<Self>) {
        // Leaving a tab saves it (Settings ▸ Editor ▸ Saving).
        if let Some(left) = self.status.read(cx).editor()
            && editor != Some(&left)
        {
            self.autosave(&[left], cx);
        }
        self.status.update(cx, |s, cx| s.set_editor(editor, cx));
        self.structure.update(cx, |s, cx| s.follow(editor, cx));
        let path = editor.map(|e| e.read(cx).path.clone());
        self.cypress.update(cx, |c, cx| c.follow(path.clone(), cx));
        if let Some(e) = editor.filter(|e| e.read(cx).class_file.is_none()) {
            let p = e.read(cx).path.clone();
            self.model.update(cx, |m, _| m.note_recent_file(&p));
        }
        let files = self.side.read(cx).files.clone();
        files.update(cx, |f, cx| f.reveal(path.clone(), cx));
        if let Some(path) = path {
            let project = self.side.read(cx).project.clone();
            project.update(cx, |v, cx| v.reveal(&path, cx));
        }
    }

    /// Save `editors` on their own, when autosave is on.
    fn autosave(&self, editors: &[Entity<EditorPanel>], cx: &mut Context<Self>) {
        self.autosave_tasks(editors, cx).into_iter().for_each(Task::detach);
    }

    /// [`Self::autosave`], with the writes to wait for.
    fn autosave_tasks(&self, editors: &[Entity<EditorPanel>], cx: &mut Context<Self>) -> Vec<Task<()>> {
        if self.model.read(cx).settings.auto_save != crate::settings::AutoSave::OnFocusChange {
            return Vec::new();
        }
        // A tab closed (its changes dropped) is not written.
        let open = self.editors(cx);
        editors.iter().filter(|e| open.contains(e)).map(|e| e.update(cx, |e, cx| e.autosave(cx))).collect()
    }

    /// The editor tab with the keyboard, or else the one the status bar follows.
    pub fn active_editor(&self, window: &Window, cx: &App) -> Option<Entity<EditorPanel>> {
        self.editors(cx)
            .into_iter()
            .find(|e| gpui::Focusable::focus_handle(e.read(cx).state.read(cx), cx).contains_focused(window, cx))
            .or_else(|| self.status.read(cx).editor())
    }

    fn on_model_event(&mut self, model: &Entity<Model>, e: &ModelEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e {
            ModelEvent::Dialog => crate::dialogs::open(model, window, cx),
            ModelEvent::Theme => {
                let s = &model.read(cx).settings;
                let (colors, choice) = (s.colors, s.theme);
                theme::apply(colors, choice, Some(window), cx);
            }
            // The Git view shows its own console pane by the setting alone.
            ModelEvent::ToggleConsole if self.side.read(cx).activity == Activity::Git => {}
            // Hidden when it shows, else brought to the front of its dock (open or not).
            ModelEvent::ToggleConsole => {
                let show = !self.tool_open(Tool::Claude, cx);
                self.set_console_shown(show, window, cx);
            }
            // The commit and the diff show in the Git view.
            ModelEvent::ShowCommit | ModelEvent::ShowDiff | ModelEvent::ShowHistory => {
                self.show_activity(Activity::Git, window, cx)
            }
            ModelEvent::Message => {}
            ModelEvent::DraftAsked => crate::claude_ide::bridge::ask_for_draft(self, window, cx),
            ModelEvent::DraftStopped(root) => crate::claude_ide::bridge::stop_draft(self, root, cx),
            ModelEvent::Closed => self.after_close(window, cx),
            ModelEvent::Switch(path) => self.switch_project(path.clone(), window, cx),
            ModelEvent::NewProject => self.open_new_project(window, cx),
            ModelEvent::AgentAnswer(how) => crate::claude_ide::capabilities::asked(self, *how, window, cx),
            ModelEvent::AskAgent { root, prompt } => {
                let note = |name: &str| t!("agents-asked-to-fix-the-sign-in", name = name.to_string());
                crate::claude_ide::bridge::ask_agent(self, root, prompt, note, window, cx)
            }
            ModelEvent::AskAgentToResolve { root, prompt } => {
                let note = |name: &str| t!("agents-asked-to-resolve-conflicts", name = name.to_string());
                crate::claude_ide::bridge::ask_agent(self, root, prompt, note, window, cx)
            }
            // The conflicts show in the Git view; its solver opens a window of its own.
            ModelEvent::Conflicts | ModelEvent::ResolveConflicts(_) => self.show_activity(Activity::Git, window, cx),
            ModelEvent::Quit(choice) => self.on_quit_choice(*choice, window, cx),
            ModelEvent::PickRemoteFolder(then) => self.pick_remote(remote_ui::Purpose::Then(then.0), window, cx),
            ModelEvent::CollapsePanels => {
                model.update(cx, |m, _| m.collapse_panels = false);
                self.only_the_editor(window, cx);
            }
            ModelEvent::OpenFile(path, at, preview) => {
                model.update(cx, |m, _| m.pending_file = None);
                self.open_file(path.clone(), *at, *preview, window, cx)
            }
        }
    }

    /// Show `activity`: the Git view, or the docks with its panel in the left dock (opened
    /// if it is closed).
    pub fn show_activity(&mut self, activity: Activity, window: &mut Window, cx: &mut Context<Self>) {
        self.remember_activity(activity, cx);
        // A commit, a checkout or a pull there sees what was typed (Settings ▸ Editor ▸ Saving):
        // once it is written, the status is read again so Changes lists it.
        if activity == Activity::Git {
            let editors = self.editors(cx);
            let saves = self.autosave_tasks(&editors, cx);
            if !saves.is_empty() {
                let model = self.model.clone();
                cx.spawn(async move |_, cx| {
                    for save in saves {
                        save.await;
                    }
                    model.update(cx, |m, cx| m.refresh(cx));
                })
                .detach();
            }
        }
        if activity != Activity::Git && !self.dock.read(cx).is_dock_open(DockPlacement::Left) {
            self.dock.update(cx, |d, cx| d.toggle_dock(DockPlacement::Left, window, cx));
        }
        if activity != Activity::Git {
            self.front_side(window, cx);
        }
        self.side.update(cx, |s, cx| {
            s.activity = activity;
            cx.notify();
        });
        self.ensure_project_server(cx);
        cx.notify();
    }

    /// Save the activity showing, so the next start opens on it.
    fn remember_activity(&mut self, activity: Activity, cx: &mut Context<Self>) {
        if self.model.read(cx).settings.activity != Some(activity) {
            self.model.update(cx, |m, _| {
                m.settings.activity = Some(activity);
                m.persist();
            });
        }
    }

    /// The activity bar: show `activity`, or close the left dock when it already shows it.
    pub fn set_activity(&mut self, activity: Activity, window: &mut Window, cx: &mut Context<Self>) {
        if activity == Activity::Git {
            return self.show_activity(activity, window, cx);
        }
        let same = self.side.read(cx).activity == activity;
        let open = self.dock.read(cx).is_dock_open(DockPlacement::Left);
        if same && open && self.side_in_front(cx) {
            self.dock.update(cx, |d, cx| d.toggle_dock(DockPlacement::Left, window, cx));
        } else {
            if !open {
                self.dock.update(cx, |d, cx| d.toggle_dock(DockPlacement::Left, window, cx));
            }
            self.front_side(window, cx);
            self.remember_activity(activity, cx);
            self.side.update(cx, |s, cx| {
                s.activity = activity;
                cx.notify();
            });
        }
        cx.notify();
    }

    /// ↑ ↓ in the commit view; elsewhere, and in a terminal, the keys go on as usual.
    fn step_commit(&mut self, up: bool, window: &mut Window, cx: &mut Context<Self>) {
        // Only in the Git view: the commit view stays open behind the Project view, and a key
        // there must not bring the Git view forward.
        if in_terminal(window)
            || self.model.read(cx).commit_view.is_none()
            || self.side.read(cx).activity != Activity::Git
        {
            cx.propagate();
            return;
        }
        self.model.update(cx, |m, cx| m.step_commit(up, cx));
    }

    /// Open `path` in an editor tab (or bring its tab forward), the caret at `at`. A
    /// preview takes the place of the preview tab already open, unless that one has
    /// changes. The docks come forward if the Git view was showing.
    pub fn open_file(
        &mut self,
        path: PathBuf,
        at: Option<(u32, u32)>,
        preview: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_editor(path, at, preview, true, true, window, cx);
    }

    /// Open `path` in a tab (or find its tab) without taking the keyboard from where it
    /// is, as Claude Code's requests do; `front` brings the tab forward.
    pub fn reveal_file(
        &mut self,
        path: PathBuf,
        preview: bool,
        front: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorPanel> {
        self.open_editor(path, None, preview, front, false, window, cx)
    }

    #[allow(clippy::too_many_arguments)]
    fn open_editor(
        &mut self,
        path: PathBuf,
        at: Option<(u32, u32)>,
        preview: bool,
        front: bool,
        focus: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Entity<EditorPanel> {
        // Opening a place is a jump: Back comes back to where the caret is now.
        if focus && at.is_some() {
            self.note_jump(window, cx);
        }
        // As the host writes paths: one put together from Git's output has slashes on Windows.
        let path = crate::host::host(cx).info().native_path(&path);
        self.editors.retain(|e| e.upgrade().is_some());
        let open = self.editors(cx).into_iter().find(|e| e.read(cx).path == path);
        let reusable = if open.is_none() && preview {
            self.editors(cx).into_iter().find(|e| e.read(cx).preview && !e.read(cx).dirty)
        } else {
            None
        };
        let editor = match open {
            Some(editor) => {
                if !preview {
                    editor.update(cx, |e, cx| e.pin(cx));
                }
                editor
            }
            None if reusable.is_some() => {
                let editor = reusable.expect("checked");
                editor.update(cx, |e, cx| e.load(path, window, cx));
                editor
            }
            None => {
                let editor = cx.new(|cx| EditorPanel::open(path, window, cx));
                editor.update(cx, |e, _| e.preview = preview);
                self.track_editor(&editor, window, cx);
                let view = panel_handle(editor.clone());
                let welcome = self.welcome.clone();
                let welcome_id = self.tabs.welcome;
                self.dock.update(cx, |d, cx| {
                    d.add_panel_view(view, DockPlacement::Center, None, window, cx);
                    // The first file takes the Welcome page's place.
                    if d.panel(welcome_id).is_some() {
                        d.remove_panel(welcome, window, cx);
                    }
                });
                editor
            }
        };
        if !front {
            cx.notify();
            return editor;
        }
        self.set_active_editor(Some(&editor), cx);
        if self.side.read(cx).activity == Activity::Git {
            self.show_activity(Activity::Project, window, cx);
        }
        let id = PanelId::from(editor.entity_id());
        self.dock.update(cx, |d, cx| d.select_panel(id, window, cx));
        if focus {
            editor.update(cx, |e, cx| match at {
                Some((line, column)) => e.go_to(line, column, window, cx),
                None => e.state.update(cx, |s, cx| s.focus(window, cx)),
            });
        }
        cx.notify();
        editor
    }

    /// A new file with no name yet (⌘N): an empty tab, Untitled-N, to type in at once. Saving
    /// asks where it goes; closed empty, it goes without asking.
    pub fn new_untitled(&mut self, window: &mut Window, cx: &mut Context<Self>) -> Entity<EditorPanel> {
        self.editors.retain(|e| e.upgrade().is_some());
        let taken: Vec<usize> = self.editors(cx).iter().filter_map(|e| e.read(cx).untitled).collect();
        let n = (1..).find(|n| !taken.contains(n)).expect("a free number");
        let editor = cx.new(|cx| EditorPanel::open(PathBuf::new(), window, cx));
        editor.update(cx, |e, _| e.untitled = Some(n));
        self.track_editor(&editor, window, cx);
        let view = panel_handle(editor.clone());
        let welcome = self.welcome.clone();
        let welcome_id = self.tabs.welcome;
        self.dock.update(cx, |d, cx| {
            d.add_panel_view(view, DockPlacement::Center, None, window, cx);
            if d.panel(welcome_id).is_some() {
                d.remove_panel(welcome, window, cx);
            }
        });
        self.set_active_editor(Some(&editor), cx);
        if self.side.read(cx).activity == Activity::Git {
            self.show_activity(Activity::Project, window, cx);
        }
        let id = PanelId::from(editor.entity_id());
        self.dock.update(cx, |d, cx| d.select_panel(id, window, cx));
        editor.update(cx, |e, cx| e.state.update(cx, |s, cx| s.focus(window, cx)));
        cx.notify();
        editor
    }

    /// Put up the go-to-file or find-in-files box over the open repository.
    pub fn open_search(&mut self, mode: Mode, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.active_editor(window, cx);
        let root = match mode {
            Mode::GoToLine => match &target {
                Some(e) => e.read(cx).path.parent().map(PathBuf::from).unwrap_or_default(),
                None => return,
            },
            _ => match self.model.read(cx).project_root() {
                Some(r) => r,
                None => return,
            },
        };
        let model = self.model.clone();
        let view = cx.new(|cx| SearchView::new(model, root, mode, window, cx));
        let target = target.map(|e| e.downgrade());
        cx.subscribe_in(&view, window, move |this, _, e: &SearchEvent, window, cx| match e {
            SearchEvent::Close => {
                this.search = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            SearchEvent::GoToLine(line, column) => {
                this.search = None;
                if let Some(editor) = target.as_ref().and_then(|t| t.upgrade()) {
                    if let Some(place) = nav_history::place_of(&editor, None, cx) {
                        this.history.note(place);
                    }
                    editor.update(cx, |e, cx| e.go_to(*line, *column, window, cx));
                }
                cx.notify();
            }
            SearchEvent::OpenLocation(root, uri, at) => {
                this.search = None;
                this.open_location(root.clone(), uri.clone(), *at, window, cx);
                cx.notify();
            }
            SearchEvent::NewFile(path) => {
                this.search = None;
                this.create_file(path.clone(), window, cx);
                cx.notify();
            }
            SearchEvent::Run(_) => {}
        })
        .detach();
        // Give the field the keyboard once this action is done.
        let v = view.clone();
        cx.defer_in(window, move |_, window, cx| v.update(cx, |v, cx| v.focus_input(window, cx)));
        self.search = Some(view);
        cx.notify();
    }

    /// Put up Find in Files, or Replace in Files when `replace`, over the project: the
    /// selection of the editor in front is what it looks for, the folder of its file the
    /// Directory scope's, its module the Module scope's.
    pub fn open_find_in_files(&mut self, replace: bool, window: &mut Window, cx: &mut Context<Self>) {
        use crate::find_in_files::{FindEvent, FindInFiles};
        if let Some(view) = self.find_in_files.clone() {
            view.update(cx, |v, cx| {
                v.set_replace_mode(replace, window, cx);
                if !replace {
                    v.focus_input(window, cx);
                }
            });
            return;
        }
        let Some(root) = self.model.read(cx).project_root() else { return };
        let editor = self.active_editor(window, cx);
        let initial = editor.as_ref().map(|e| {
            let s = e.read(cx).state.read(cx);
            let range = s.selected_range();
            s.text().slice(range).to_string()
        });
        let file = editor.as_ref().map(|e| e.read(cx).path.clone());
        let directory = file
            .as_ref()
            .and_then(|f| f.parent())
            .and_then(|d| d.strip_prefix(&root).ok())
            .map(|d| d.to_string_lossy().into_owned());
        let mut modules: Vec<(String, PathBuf)> = crate::project_model::store(cx)
            .and_then(|s| s.read(cx).current.clone())
            .map(|m| m.modules.iter().map(|m| (m.name.clone(), m.content_root.clone())).collect())
            .unwrap_or_default();
        modules.sort_by(|a, b| a.0.cmp(&b.0));
        // The module of the file in front: the deepest folder holding it.
        let module = file.as_ref().and_then(|f| {
            modules
                .iter()
                .enumerate()
                .filter(|(_, (_, dir))| f.starts_with(dir))
                .max_by_key(|(_, (_, dir))| dir.components().count())
                .map(|(i, _)| i)
        });
        let weak = cx.entity().downgrade();
        let open_root = root.clone();
        let open: crate::find_in_files::OpenTexts = std::rc::Rc::new(move |cx: &App| {
            let Some(ws) = weak.upgrade() else { return Default::default() };
            ws.read(cx)
                .editors(cx)
                .into_iter()
                .filter(|e| !e.read(cx).loading && e.read(cx).class_file.is_none())
                .filter_map(|e| {
                    let e = e.read(cx);
                    let rel = snout_host::slash_path(e.path.strip_prefix(&open_root).ok()?);
                    Some((rel, Arc::new(e.text(cx))))
                })
                .collect()
        });
        let view = cx.new(|cx| FindInFiles::new(root, replace, initial, modules, module, directory, open, window, cx));
        cx.subscribe_in(&view, window, |this, _, e: &FindEvent, window, cx| match e {
            FindEvent::Close => {
                this.find_in_files = None;
                window.focus(&this.focus, cx);
                cx.notify();
            }
            FindEvent::Open(path, at) => {
                this.find_in_files = None;
                this.open_file(path.clone(), Some(*at), false, window, cx);
                cx.notify();
            }
            FindEvent::Replace(changes) => crate::find_in_files::apply(this, changes.clone(), false, window, cx),
        })
        .detach();
        let v = view.clone();
        cx.defer_in(window, move |_, window, cx| v.update(cx, |v, cx| v.focus_input(window, cx)));
        self.search = None;
        self.find_in_files = Some(view);
        cx.notify();
    }

    /// Search Everywhere: the files of the project, and the symbols of its Java server
    /// when one runs, in one box.
    pub fn search_everywhere(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.model.read(cx).project_root().is_none() {
            self.model.update(cx, |m, cx| {
                m.message = ts!("title-open-a-project-to-search-it").into();
                cx.notify();
            });
            return;
        }
        self.open_search(Mode::GoToFile, window, cx);
        let source = self.workspace_symbols(cx);
        if let (Some(view), Some(source)) = (self.search.clone(), source) {
            view.update(cx, |v, cx| v.set_symbols(source, cx));
        }
    }

    /// Put up the Settings sheet (⌘,): the user's settings, the same in every project.
    pub fn open_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::settings_view::{SettingsEvent, SettingsView};
        if self.settings_sheet.is_some() {
            return;
        }
        let model = self.model.clone();
        let page = self.settings_page.take();
        let sheet = cx.new(|cx| {
            let mut s = SettingsView::new(model, window, cx);
            if let Some(page) = page {
                s.page = page;
            }
            s
        });
        cx.subscribe_in(&sheet, window, |this, _, e: &SettingsEvent, window, cx| {
            let close = match e {
                SettingsEvent::Apply { user, project, close } => {
                    this.apply_layers((**user).clone(), project.as_deref().cloned(), window, cx);
                    *close
                }
                SettingsEvent::OpenJson(which) => {
                    this.open_settings_json(*which, window, cx);
                    true
                }
                SettingsEvent::OpenProjectSettings(page) => {
                    this.settings_sheet = None;
                    this.open_project_settings_at(crate::structure::Page::Settings(*page), window, cx);
                    cx.notify();
                    return;
                }
                SettingsEvent::Cancel => true,
            };
            if close {
                this.settings_sheet = None;
                window.focus(&this.focus, cx);
            }
            cx.notify();
        })
        .detach();
        let focus = gpui::Focusable::focus_handle(sheet.read(cx), cx);
        window.focus(&focus, cx);
        self.settings_sheet = Some(sheet);
        cx.notify();
    }

    /// Put up the Settings sheet on `page`.
    pub fn open_settings_at(&mut self, page: crate::settings_view::Page, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(sheet) = &self.settings_sheet {
            sheet.update(cx, |s, cx| {
                s.page = page;
                cx.notify();
            });
            return;
        }
        self.settings_page = Some(page);
        self.open_settings(window, cx);
    }

    /// Whether the open folder is a project (a Gradle, Maven or Node build), as last looked at
    /// on the host; the look is started (off the UI thread) when the folder is new.
    pub fn is_project(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(root) = self.model.read(cx).project_root() else { return false };
        // What the project models know already answers for a Java build.
        if crate::project_model::project_is_java(&root, cx) {
            return true;
        }
        if let Some((known, answer)) = &self.project_kind
            && *known == root
        {
            return answer.unwrap_or(false);
        }
        self.project_kind = Some((root.clone(), None));
        let host = crate::host::host(cx);
        let look = cx.background_executor().spawn({
            let root = root.clone();
            async move { crate::project_kind::Kind::of(&*host, &root).is_project() }
        });
        cx.spawn(async move |this, cx| {
            let answer = look.await;
            let _ = this.update(cx, |this, cx| {
                if this.project_kind.as_ref().is_some_and(|(r, _)| *r == root) {
                    this.project_kind = Some((root, Some(answer)));
                    cx.notify();
                }
            });
        })
        .detach();
        false
    }

    /// Look at whether the open folder is a project again (its build files changed).
    pub fn forget_project_kind(&mut self, cx: &mut Context<Self>) {
        self.project_kind = None;
        cx.notify();
    }

    /// Put up Project Settings on `page`.
    pub fn open_project_settings_at(
        &mut self,
        page: crate::structure::Page,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.open_project_structure(window, cx);
        if let Some(view) = &self.project_structure {
            view.update(cx, |v, cx| {
                v.page = page;
                cx.notify();
            });
        }
    }

    /// Put up the Project Settings window (⌘;): the project's structure, its own settings over
    /// the user's, and the JDKs.
    pub fn open_project_structure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::structure::{ProjectStructureView, StructureEvent};
        if self.project_structure.is_some() {
            return;
        }
        // A plain folder has no project settings (its menu item is off; this covers the other ways in).
        if !self.is_project(cx) {
            self.model.update(cx, |m, cx| {
                m.message = ts!("workspace-open-a-project-to-see-its-structure").into();
                cx.notify();
            });
            return;
        }
        let model = self.model.clone();
        let view = cx.new(|cx| ProjectStructureView::new(model, window, cx));
        cx.subscribe_in(&view, window, |this, view, e: &StructureEvent, window, cx| {
            let close = match e {
                StructureEvent::Apply { user, project, close } => {
                    this.apply_layers((**user).clone(), project.as_deref().cloned(), window, cx);
                    *close
                }
                StructureEvent::Open(place) => {
                    let at = place.line.map(|l| (l, 0));
                    this.open_file(place.file.clone(), at, false, window, cx);
                    true
                }
                StructureEvent::Settings(page) => {
                    this.project_structure = None;
                    this.open_settings_at(*page, window, cx);
                    cx.notify();
                    return;
                }
                StructureEvent::PickRemoteJdk => {
                    let view = view.clone();
                    this.pick_remote(remote_ui::Purpose::Jdk(view), window, cx);
                    false
                }
                StructureEvent::Cancel => true,
            };
            if close {
                this.project_structure = None;
                window.focus(&this.focus, cx);
            }
            cx.notify();
        })
        .detach();
        let focus = gpui::Focusable::focus_handle(view.read(cx), cx);
        window.focus(&focus, cx);
        self.project_structure = Some(view);
        cx.notify();
    }

    /// Put up the New Project dialog. The project it makes opens.
    pub fn open_new_project(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        use crate::new_project::{NewProjectEvent, NewProjectView};
        if self.new_project.is_some() {
            return;
        }
        // Beside the project open last, else in the home folder.
        let m = self.model.read(cx);
        let location = m
            .recent_projects()
            .first()
            .and_then(|p| p.parent().map(PathBuf::from))
            .unwrap_or_else(|| crate::host::host(cx).info().home.clone());
        let cache = m.support_dir().map(|d| d.join("start-spring-io.json"));
        let view = cx.new(|cx| NewProjectView::new(location, cache, window, cx));
        cx.subscribe_in(&view, window, |this, _, e: &NewProjectEvent, window, cx| {
            this.new_project = None;
            window.focus(&this.focus, cx);
            if let NewProjectEvent::Created(dir) = e {
                this.send(Action::OpenPath(dir.clone()), cx);
            }
            cx.notify();
        })
        .detach();
        let name = view.read(cx).name.clone();
        cx.defer_in(window, move |_, window, cx| name.update(cx, |i, cx| i.focus(window, cx)));
        self.new_project = Some(view);
        cx.notify();
    }

    /// Put the settings in use `next` in place (as a command or the Settings sheet changed
    /// them), save them, and make the window follow. A change to a value the project sets
    /// for itself goes to the project's file; any other to the user's settings.
    pub fn apply_settings(&mut self, next: crate::settings::Settings, window: &mut Window, cx: &mut Context<Self>) {
        use crate::project_settings as ps;
        let (user, project) = {
            let m = self.model.read(cx);
            let mut changes = ps::ProjectSettings::default();
            ps::take_changes(&m.settings, &next, &mut changes);
            let mut project = m.project_settings.clone();
            ps::route(&changes, &mut project);
            // The user's own values stay under those the project sets.
            let mut user = next;
            ps::take_back(m.project_under(), &mut user);
            (user, (project != m.project_settings).then_some(project))
        };
        self.apply_layers(user, project, window, cx);
    }

    /// Put the user's settings `user` and, when given, the project's `project` in place, save
    /// them, and make the window follow what is in use.
    pub fn apply_layers(
        &mut self,
        user: crate::settings::Settings,
        project: Option<crate::project_settings::ProjectSettings>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let before = self.model.read(cx).settings.clone();
        self.model.update(cx, |m, cx| {
            m.set_user_settings(user);
            if let Some(project) = project {
                m.save_project_settings(project, cx);
            }
            m.persist();
            cx.notify();
        });
        self.follow_settings(before, window, cx);
    }

    /// The settings in use changed from `before`: the window follows them.
    pub fn follow_settings(&mut self, before: crate::settings::Settings, window: &mut Window, cx: &mut Context<Self>) {
        let next = self.model.read(cx).settings.clone();
        crate::error_reports::set_enabled(next.error_reports);
        self.model.update(cx, |m, _| {
            if m.fetch_every.is_some() {
                m.fetch_every = Some(std::time::Duration::from_secs(next.fetch_minutes.max(1) * 60));
            }
        });
        theme::set_fonts(&next, cx);
        theme::apply(next.colors, next.theme, Some(window), cx);
        cx.set_global(crate::editor::EditorFont(
            next.editor_font_size.clamp(crate::editor::FONT_MIN, crate::editor::FONT_MAX),
        ));
        let defaults = crate::editor::EditorDefaults::of(&next);
        cx.set_global(defaults);
        if before.language != next.language {
            crate::i18n::select(next.language);
            // Every window speaks it at once, the menu bar too.
            self.menu_checks = None;
            cx.refresh_windows();
        }
        if before.keymap != next.keymap {
            crate::keymap::apply(&next.keymap, cx);
            // The menus show the shortcuts: they are made again.
            self.menu_checks = None;
        }
        let wrap_changed = (before.soft_wrap, before.show_whitespace) != (next.soft_wrap, next.show_whitespace);
        let hints_changed = before.param_hints != next.param_hints;
        for editor in self.editors(cx) {
            editor.update(cx, |e, cx| {
                if wrap_changed {
                    e.apply_defaults(defaults, window, cx);
                }
                if hints_changed {
                    e.refresh_param_hints(cx);
                }
                cx.notify();
            });
        }
        window.refresh();
    }

    /// Read the user's settings file again if it changed on disk (a tab saved it), and make
    /// the window follow what it says.
    pub fn check_user_settings(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.model.read(cx).settings.clone();
        let had_error = self.model.read(cx).user_settings_error.is_some();
        let changed = self.model.update(cx, |m, _| m.check_user_file());
        if changed {
            self.follow_settings(before, window, cx);
        }
        if changed || had_error != self.model.read(cx).user_settings_error.is_some() {
            self.model.update(cx, |_, cx| cx.notify());
            if let Some(sheet) = &self.settings_sheet {
                sheet.update(cx, |_, cx| cx.notify());
            }
        }
    }

    /// Open the settings of `which` as JSON in a tab: the user's `settings.json`, or the
    /// project's `.snout/settings.json` (made, with nothing in it yet, if it is not there).
    pub fn open_settings_json(
        &mut self,
        which: crate::settings_json::Which,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::settings_json::Which;
        let say = |this: &mut Self, text: &str, cx: &mut Context<Self>| {
            this.model.update(cx, |m, cx| {
                m.message = text.to_owned();
                cx.notify();
            })
        };
        match which {
            Which::User => {
                if crate::remote::is_remote(cx) {
                    say(self, &t!("workspace-settings-on-machine", machine = crate::platform::this_machine()), cx);
                    return;
                }
                let Some(file) = self.model.update(cx, |m, _| {
                    m.ensure_store_file();
                    m.store_file()
                }) else {
                    say(self, ts!("workspace-these-settings-are-not-kept-in-a-file"), cx);
                    return;
                };
                self.open_file(file, None, false, window, cx);
            }
            Which::Project => {
                let Some(root) = self.model.read(cx).project_root() else {
                    say(self, ts!("workspace-open-a-project-to-edit-its-settings"), cx);
                    return;
                };
                let host = self.model.read(cx).host.clone();
                let file = crate::project_settings::file_of(&root);
                let make = cx.background_executor().spawn({
                    let file = file.clone();
                    async move {
                        if host.is_file(&file) {
                            return Ok(());
                        }
                        if let Some(dir) = file.parent() {
                            host.create_dir_all(dir)?;
                        }
                        host.write(&file, b"{\n}\n")
                    }
                });
                cx.spawn_in(window, async move |this, cx| {
                    let made: std::io::Result<()> = make.await;
                    let _ = this.update_in(cx, |this, window, cx| match made {
                        Ok(()) => this.open_file(file, Some((1, 0)), false, window, cx),
                        Err(e) => say(
                            this,
                            &t!(
                                "workspace-could-not-make",
                                path = (crate::project_settings::FILE).to_string(),
                                e = e.to_string()
                            ),
                            cx,
                        ),
                    });
                })
                .detach();
            }
        }
    }

    /// Read the open project's settings file again when the project or the file changed
    /// (`stat`: look at the file's stamp; else only a project change reads it).
    pub fn check_project_settings(&mut self, stat: bool, window: &mut Window, cx: &mut Context<Self>) {
        use crate::project_settings as ps;
        if self.reading_project_settings {
            return;
        }
        let m = self.model.read(cx);
        let root = m.project_root();
        let moved = root != m.project_settings_root;
        if !moved && !stat {
            return;
        }
        let Some(root) = root else {
            let before = m.settings.clone();
            let ports = m.project_settings.forwarded_ports.clone();
            self.model.update(cx, |m, _| {
                m.project_settings_root = None;
                m.project_settings_stamp = None;
                m.project_settings_error = None;
                m.set_project_settings(Default::default());
            });
            self.follow_settings(before, window, cx);
            self.follow_forwarded_ports(ports, cx);
            return;
        };
        let known = (!moved).then_some(m.project_settings_stamp);
        let host = m.host.clone();
        self.reading_project_settings = true;
        let read = cx.background_executor().spawn({
            let root = root.clone();
            async move {
                let stamp = ps::stamp(&*host, &root);
                if known == Some(stamp) {
                    return None;
                }
                Some((stamp, ps::read(&*host, &root)))
            }
        });
        cx.spawn_in(window, async move |this, cx| {
            let read = read.await;
            let _ = this.update_in(cx, |this, window, cx| {
                this.reading_project_settings = false;
                if let Some((stamp, disk)) = read {
                    this.took_project_settings(root, stamp, disk, window, cx);
                }
            });
        })
        .detach();
    }

    /// The project's forwarded ports changed from `before` (another project, or its file):
    /// on a remote machine, forward those it names now.
    fn follow_forwarded_ports(
        &mut self,
        before: Option<Vec<crate::project_settings::ForwardedPort>>,
        cx: &mut Context<Self>,
    ) {
        if self.model.read(cx).project_settings.forwarded_ports != before {
            let model = self.model.clone();
            crate::remote::forward_ports(&model, cx);
        }
    }

    /// The project's settings file as read: in place, or its error shown and the values read
    /// last kept.
    fn took_project_settings(
        &mut self,
        root: PathBuf,
        stamp: crate::project_settings::Stamp,
        disk: crate::project_settings::OnDisk,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        use crate::project_settings::{self as ps, OnDisk};
        if self.model.read(cx).project_root().as_ref() != Some(&root) {
            return;
        }
        let parsed = match &disk {
            OnDisk::Missing => Ok(ps::ProjectSettings::default()),
            OnDisk::Text(text) => ps::parse(text),
        };
        let before = self.model.read(cx).settings.clone();
        let spring_before = self.model.read(cx).spring_mode();
        let ports = self.model.read(cx).project_settings.forwarded_ports.clone();
        self.model.update(cx, |m, cx| {
            let moved = m.project_settings_root.as_ref() != Some(&root);
            m.project_settings_root = Some(root.clone());
            m.project_settings_stamp = stamp;
            match parsed {
                Ok(values) => {
                    if m.project_settings_error.take().is_some() {
                        m.message = ts!("workspace-the-projects-settings-are-read-again").into();
                    }
                    if values != m.project_settings {
                        m.set_project_settings(values);
                    }
                }
                Err(e) => {
                    if moved {
                        m.set_project_settings(Default::default());
                    }
                    m.message = t!(
                        "workspace-has-an-error-so-its-last-good-values",
                        file = (ps::FILE).to_string(),
                        e = e.to_string()
                    );
                    m.project_settings_error = Some(e);
                }
            }
            cx.notify();
        });
        if before != self.model.read(cx).settings {
            self.follow_settings(before, window, cx);
        }
        self.follow_forwarded_ports(ports, cx);
        let mode = self.model.read(cx).spring_mode();
        if mode != spring_before
            && let Some(spring) = crate::spring::spring(cx)
        {
            spring.update(cx, |s, cx| s.use_mode(mode, cx));
        }
    }

    /// The tab in front of each of the center's tab groups.
    pub fn front_panels(&self, cx: &App) -> Vec<PanelId> {
        use gpui_component::dock::PaneRef;
        let mut out = Vec::new();
        if let Some(tree) = self.dock.read(cx).layout(DockPlacement::Center) {
            tree.root().walk(&mut |node| {
                if let PaneRef::Tabs { panels, active_ix } = node.kind()
                    && let Some(id) = panels.get(active_ix).or(panels.last())
                {
                    out.push(*id);
                }
            });
        }
        out
    }

    /// The editor tabs open now.
    /// Reload All from Disk: the project trees read their folders again, every open tab
    /// looks at its file (taking what changed, or asking when it has changes of its own),
    /// and the repository's status is read again. The status bar shows it as a background
    /// task, with how many tabs have looked, long enough to be seen, then what changed.
    pub fn reload_from_disk(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        /// The least time the task shows while it runs, and how long its outcome stays.
        const SHOWN: std::time::Duration = std::time::Duration::from_millis(700);
        const OUTCOME: std::time::Duration = std::time::Duration::from_millis(2500);
        if self.model.read(cx).reload.as_ref().is_some_and(|(_, done)| *done != Some(100)) {
            return;
        }
        let files = self.side.read(cx).files.clone();
        files.update(cx, |f, cx| f.reload(cx));
        self.model.update(cx, |m, cx| m.refresh(cx));
        let editors = self.editors(cx);
        let looks: Vec<_> =
            editors.iter().filter_map(|e| e.update(cx, |e, cx| e.reload_from_disk(window, cx))).collect();
        let total = editors.len();
        let stage = move |n: usize| match total {
            0 => ts!("workspace-reading-the-projects-folders").to_owned(),
            1 => ts!("workspace-reading-the-open-file-and-the-projects-folders").to_owned(),
            _ => t!(
                "workspace-reading-of-open-files-and-the-projects-folders",
                n = n.to_string(),
                total = total.to_string()
            ),
        };
        let model = self.model.clone();
        model.update(cx, |m, cx| {
            m.reload = Some((stage(0), Some(0)));
            cx.notify();
        });
        // On the executor's clock, as the timers below are (a test's stands still).
        let started = cx.background_executor().now();
        // The tabs not looking now (one was already) count as done.
        let skipped = total - looks.len();
        cx.spawn(async move |_, cx| {
            let mut changed = 0;
            for (i, look) in looks.into_iter().enumerate() {
                changed += usize::from(look.await);
                let n = skipped + i + 1;
                let percent = (n * 100 / total.max(1)).min(99) as u32;
                model.update(cx, |m, cx| {
                    m.reload = Some((stage(n), Some(percent)));
                    cx.notify();
                });
            }
            let elapsed = cx.background_executor().now().saturating_duration_since(started);
            cx.background_executor().timer(SHOWN.saturating_sub(elapsed)).await;
            let outcome = match changed {
                0 => ts!("workspace-nothing-changed-on-disk").to_owned(),
                1 => ts!("workspace-1-file-changed-on-disk").to_owned(),
                n => t!("workspace-files-changed-on-disk", n = n.to_string()),
            };
            model.update(cx, |m, cx| {
                m.reload = Some((outcome, Some(100)));
                cx.notify();
            });
            cx.background_executor().timer(OUTCOME).await;
            model.update(cx, |m, cx| {
                if m.reload.as_ref().is_some_and(|(_, done)| *done == Some(100)) {
                    m.reload = None;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    pub fn editors(&self, cx: &App) -> Vec<Entity<EditorPanel>> {
        let dock = self.dock.read(cx);
        self.editors
            .iter()
            .filter_map(|e| e.upgrade())
            .filter(|e| dock.panel(PanelId::from(e.entity_id())).is_some())
            .collect()
    }

    /// Save the dock layout once it has stopped changing for a moment (a drag resizes it
    /// many times).
    fn save_layout_soon(&mut self, cx: &mut Context<Self>) {
        self._save_layout = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(std::time::Duration::from_millis(400)).await;
            let _ = this.update(cx, |this, cx| this.save_layout(cx));
        }));
    }

    /// Save the layout and the activity showing: the next start opens as the window is now,
    /// whatever the settings file said meanwhile. The open project's tabs are kept as its
    /// own too, files from outside it included.
    pub fn save_layout(&mut self, cx: &mut Context<Self>) {
        if let (Some(placed), Some(dir)) = (self.placed, crate::window_place::dir(self.model.read(cx), cx)) {
            crate::window_place::save(&dir, crate::window_place::Placement::of(placed));
        }
        if self.model.read(cx).files_alone {
            return;
        }
        let state = self.dock.read(cx).dump(cx);
        let activity = self.side.read(cx).activity;
        let Ok(value) = serde_json::to_value(state) else { return };
        let size = (f32::from(self.viewport.width), f32::from(self.viewport.height));
        let root = self.model.read(cx).project_root().filter(|_| self.model.read(cx).project_open());
        self.model.update(cx, |m, _| {
            if let Some(root) = root {
                let center = value.get("center").cloned().unwrap_or_else(session::empty_tabs);
                m.settings.sessions.insert(root, center);
            }
            m.settings.dock = Some(value);
            m.settings.dock_window = Some(size);
            m.settings.activity = Some(activity);
            m.persist();
        });
    }

    pub(crate) fn send(&mut self, action: Action, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.handle(action, cx));
    }

    /// The docks keep their share of the window as it changes size (from `before`), so a
    /// start in a smaller window, maximised after, does not leave them narrow. The open side
    /// docks also stay inside a small window: wider than it has room for, their right edges
    /// and the buttons there would be cut off under the stripe.
    fn fit_docks(&mut self, before: gpui::Size<gpui::Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        let now = window.viewport_size();
        // A window still opening: nothing is cut off yet, and fitting to it would narrow the docks.
        if !sized(now) {
            return;
        }
        let (wide, high) = dock_ratio(before, now);
        let room = f32::from(now.width) - 2. * STRIPE_W;
        let (dock, sizes) = {
            let d = self.dock.read(cx);
            let size = |place| d.dock_size(place).map(f32::from);
            let open = |place| d.is_dock_open(place);
            let sizes = [(DockPlacement::Left, wide), (DockPlacement::Right, wide), (DockPlacement::Bottom, high)]
                .map(|(place, ratio)| (place, size(place), size(place).map(|s| s * ratio), open(place)));
            (self.dock.clone(), sizes)
        };
        let open_width =
            |(_, _, to, open): (DockPlacement, Option<f32>, Option<f32>, bool)| to.filter(|_| open).unwrap_or(0.);
        let (l, r) = docks_fitted(open_width(sizes[0]), open_width(sizes[1]), room);
        let to =
            [if sizes[0].3 { Some(l) } else { sizes[0].2 }, if sizes[1].3 { Some(r) } else { sizes[1].2 }, sizes[2].2];
        let changes: Vec<_> = sizes
            .iter()
            .zip(to)
            .filter_map(|((place, from, _, _), to)| Some((*place, to?)).filter(|(_, to)| Some(*to) != *from))
            .collect();
        if !changes.is_empty() {
            cx.defer_in(window, move |_, window, cx| {
                dock.update(cx, |d, cx| {
                    for (place, to) in changes {
                        d.set_dock_size(place, px(to), window, cx);
                    }
                });
            });
        }
    }

    fn sync_window(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let before = self.viewport;
        if sized(window.viewport_size()) {
            self.viewport = window.viewport_size();
        }
        self.fit_docks(before, window, cx);
        let m = self.model.read(cx);
        // The window's title names the remote machine the project is on.
        let title = match crate::remote::connection(cx) {
            Some((host, _)) => m.title().replacen(" · SnoutCode", &format!(" [{host}] · SnoutCode"), 1),
            None => m.title(),
        };
        if title != self.title {
            window.set_window_title(&title);
            self.title = title;
        }
        // The menu bar is the app's: the window in front puts up its own.
        if !self.menus_held && window.is_window_active() {
            self.sync_menus(cx);
        }
    }

    /// The menu bar, made again when what it shows (checks, recent projects and files) changed.
    /// Going from tab to tab changes only the order of the recent files: the bar, slow to make
    /// on a Mac, is made once the switching stops.
    fn sync_menus(&mut self, cx: &mut Context<Self>) {
        let m = self.model.read(cx);
        let recent = m.recent_projects();
        let remote = crate::remote::recents(cx).projects;
        let files = m.recent_project_files(cx);
        let checks = menus::checks(&m.settings, &recent, &remote, &files);
        if self.menu_checks.as_ref() == Some(&checks) {
            self.menu_pending = None;
            self._menu_later = None;
            return;
        }
        if self.menu_checks.as_ref().is_some_and(|c| menus::differ_in_files_only(c, &checks)) {
            if self.menu_pending.as_ref() != Some(&checks) {
                self.menu_pending = Some(checks);
                self._menu_later = Some(cx.spawn(async move |this, cx| {
                    cx.background_executor().timer(MENUS_SETTLE).await;
                    let _ = this.update(cx, |this, cx| this.install_menus(cx));
                }));
            }
            return;
        }
        self.install_menus(cx);
    }

    /// Put up the menu bar for what the window shows now.
    fn install_menus(&mut self, cx: &mut Context<Self>) {
        let m = self.model.read(cx);
        let recent = m.recent_projects();
        let remote = crate::remote::recents(cx).projects;
        let files = m.recent_project_files(cx);
        crate::menu_icons::install(menus::bar(&m.settings, &recent, &remote, &files), cx);
        self.menu_checks = Some(menus::checks(&m.settings, &recent, &remote, &files));
        let me = cx.entity_id();
        cx.set_global(MenuOwner(me));
        self.menu_pending = None;
        self._menu_later = None;
        if let Some(bar) = &self.menu_bar {
            bar.update(cx, |bar, cx| bar.reload(cx));
        }
    }

    /// Whether the window may close now: the last one quits, as ⌘Q does, asking first if need
    /// be; another asks about its unsaved changes.
    pub(crate) fn window_should_close(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        if self.quitting {
            return true;
        }
        self.save_layout(cx);
        if cx.windows().len() <= 1 {
            self.request_quit(window, cx);
            false
        } else {
            self.confirm_unsaved(false, window, cx)
        }
    }

    /// Leave the menu bar as it is until [`Workspace::release_menus`]: the app puts it up
    /// once its window has painted, since its first install is slow.
    pub fn hold_menus(&mut self) {
        self.menus_held = true;
    }

    /// Put the menu bar up, and keep it in step from now on. Once another window's menus are
    /// up, this one's go up when it is in front.
    pub fn release_menus(&mut self, cx: &mut Context<Self>) {
        self.menus_held = false;
        if cx.try_global::<MenuOwner>().is_none() {
            self.sync_menus(cx);
        } else {
            self.menu_checks = None;
            cx.notify();
        }
    }
}

impl Render for Workspace {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.sync_window(window, cx);
        let is_project = self.is_project(cx);
        if self.model.read(cx).pending_wsl.is_some() {
            cx.defer_in(window, |this, window, cx| this.go_to_wsl(window, cx));
        }
        // The first frame is drawn: the heavy work may start.
        if self.hub.read(cx).paused {
            cx.defer_in(window, |this, _, cx| {
                crate::startup::mark("language servers start");
                this.hub.update(cx, |h, cx| h.resume(cx));
                this.ensure_project_server(cx);
            });
        }
        // The first time a project is open in the app, the quick tour shows it round.
        if self.tour.is_none()
            && crate::tour::auto_start(cx)
            && !self.model.read(cx).settings.tour_seen
            && self.model.read(cx).project_open()
        {
            cx.defer_in(window, |this, window, cx| {
                if !this.model.read(cx).settings.tour_seen {
                    this.start_tour(window, cx);
                }
            });
        }
        // Which files are the project's, for the tabs and the breadcrumbs drawn after this.
        let scope = self.model.read(cx).project_root().filter(|_| self.model.read(cx).project_open());
        crate::model::set_project_scope(scope, cx);
        let p = palette(cx);
        let m = self.model.read(cx);
        let free = m.dialog.is_none();
        let has_repo = m.repo.is_some();
        let project_open = m.project_open();
        let idle = m.job.is_none();
        let entries = m.selected_entries();
        let in_tree = m.commit_view.is_none();
        let can_commit = m.can_commit();
        let can_draft = m.can_draft();
        let has_github = m.github_url.is_some();
        let stage = in_tree && entries.iter().any(FileEntry::has_unstaged);
        let unstage = in_tree && entries.iter().any(FileEntry::has_staged);
        let discard = in_tree && !entries.is_empty();
        let trash = in_tree && entries.iter().any(on_disk);

        macro_rules! act {
            ($el:expr, $ty:ty, $on:expr, $action:expr) => {
                $el.when($on, |d| {
                    d.on_action(cx.listener(|this, _: &$ty, _, cx| {
                        let entries = this.model.read(cx).selected_entries();
                        let _ = &entries;
                        let action: Action = $action(entries);
                        this.send(action, cx);
                    }))
                })
            };
        }
        let root = div()
            .id("workspace")
            .key_context("Workspace")
            .track_focus(&self.focus)
            // The mouse's side buttons go back and forth too.
            .capture_any_mouse_down(cx.listener(|this, e: &gpui::MouseDownEvent, w, cx| match e.button {
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Back) => this.navigate_back(w, cx),
                gpui::MouseButton::Navigate(gpui::NavigationDirection::Forward) => this.navigate_forward(w, cx),
                _ => {}
            }))
            .size_full()
            .flex()
            .flex_col()
            .bg(p.frame())
            .text_color(p.fg)
            .font_family(Theme::global(cx).font_family.clone())
            .text_size(px(crate::look::ui_size(cx)))
            .on_action(cx.listener(|this, _: &ShowProject, w, cx| this.show_activity(Activity::Project, w, cx)))
            .on_action(cx.listener(|this, _: &ShowGit, w, cx| this.show_activity(Activity::Git, w, cx)))
            .on_action(cx.listener(|this, _: &ToggleConsole, _, cx| this.send(Action::ToggleConsole, cx)))
            .on_action(cx.listener(|this, _: &About, _, cx| {
                this.model.update(cx, |m, cx| {
                    m.dialog = Some(Dialog::About);
                    cx.emit(ModelEvent::Dialog);
                })
            }))
            .on_action(cx.listener(|this, _: &SideBySide, _, cx| {
                this.model.update(cx, |m, cx| m.set_diff_options(Some(true), None, cx))
            }))
            .on_action(cx.listener(|this, _: &Unified, _, cx| {
                this.model.update(cx, |m, cx| m.set_diff_options(Some(false), None, cx))
            }))
            .on_action(cx.listener(|this, _: &Compact, _, cx| {
                let c = this.model.read(cx).settings.compact;
                this.model.update(cx, |m, cx| m.set_diff_options(None, Some(!c), cx))
            }))
            .on_action(cx.listener(|this, _: &ThemeSystem, _, cx| this.send(Action::SetTheme(ThemeChoice::System), cx)))
            .on_action(cx.listener(|this, _: &ThemeDark, _, cx| this.send(Action::SetTheme(ThemeChoice::Dark), cx)))
            .on_action(cx.listener(|this, _: &ThemeLight, _, cx| this.send(Action::SetTheme(ThemeChoice::Light), cx)))
            .on_action(cx.listener(|_, _: &Minimize, w, _| w.minimize_window()))
            .on_action(cx.listener(|_, _: &Zoom, w, _| w.zoom_window()))
            // ⌘A outside a text field selects every listed file.
            .on_action(cx.listener(|this, _: &gpui_component::input::SelectAll, _, cx| {
                this.model.update(cx, |m, cx| m.select_all_files(cx))
            }))
            .on_action(cx.listener(|this, _: &Back, w, cx| {
                if in_terminal(w) || this.model.read(cx).commit_view.is_none() {
                    cx.propagate();
                } else {
                    this.send(Action::CloseCommit, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &GoToFile, w, cx| this.open_search(Mode::GoToFile, w, cx)))
            // Open File…: the system's file dialog; on a remote machine, which it cannot show,
            // the project's files to pick from.
            .on_action(cx.listener(|this, _: &menus::OpenFile, w, cx| {
                if crate::remote::is_remote(cx) {
                    this.open_search(Mode::GoToFile, w, cx);
                } else {
                    this.send(Action::PickFiles, cx);
                }
            }))
            .on_action(
                cx.listener(|this, _: &crate::menus::RecentFiles, w, cx| this.open_search(Mode::RecentFiles, w, cx)),
            )
            .on_action(cx.listener(|this, _: &crate::menus::NewFile, w, cx| {
                this.new_untitled(w, cx);
            }))
            .on_action(
                cx.listener(|this, _: &crate::menus::NewProjectFile, w, cx| this.open_search(Mode::NewFile, w, cx)),
            )
            .on_action(cx.listener(|this, a: &crate::menus::CloseEditorTab, w, cx| this.close_editor(a.0, w, cx)))
            .on_action(cx.listener(|this, _: &GoToClass, w, cx| this.open_classes(w, cx)))
            .on_action(cx.listener(|this, _: &SearchEverywhere, w, cx| this.search_everywhere(w, cx)))
            .on_action(cx.listener(|this, _: &OpenSettings, w, cx| this.open_settings(w, cx)))
            // Project Settings, for a project: with a plain folder open, its menu item is off.
            .when(is_project, |d| {
                d.on_action(
                    cx.listener(|this, _: &crate::menus::ProjectStructure, w, cx| this.open_project_structure(w, cx)),
                )
            })
            .on_action(cx.listener(|this, _: &crate::menus::OpenSettingsJson, w, cx| {
                this.open_settings_json(crate::settings_json::Which::User, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::menus::OpenProjectSettingsJson, w, cx| {
                this.open_settings_json(crate::settings_json::Which::Project, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::claude_ide::AcceptAllClaude, w, cx| {
                crate::claude_ide::bridge::accept_all(this, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::claude_ide::RevertAllClaude, w, cx| {
                crate::claude_ide::bridge::revert_all(this, w, cx)
            }))
            // Annotate with Git Blame (and with Agents) from the menu bar, the keyboard elsewhere:
            // the editor in front.
            .on_action(cx.listener(|this, _: &crate::editor::AnnotateWithGitBlame, w, cx| {
                if let Some(e) = this.active_editor(w, cx) {
                    e.update(cx, |e, cx| e.toggle_blame(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &crate::claude_ide::AnnotateWithAgents, w, cx| {
                if let Some(e) = this.active_editor(w, cx) {
                    e.update(cx, |e, cx| e.toggle_annotate(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &crate::claude_ide::ShowAgentChanges, w, cx| {
                this.show_tool(crate::workspace::Tool::ClaudeChanges, w, cx)
            }))
            .on_action(cx.listener(|this, _: &NewProject, w, cx| this.open_new_project(w, cx)))
            .on_action(cx.listener(|this, _: &ConnectSsh, w, cx| this.open_connect(w, cx)))
            .on_action(cx.listener(|this, a: &OpenRemoteRecent, w, cx| this.open_remote_recent(a.0.clone(), w, cx)))
            .on_action(cx.listener(|this, a: &OpenLocalRecent, w, cx| this.open_local_recent(a.0.clone(), w, cx)))
            .on_action(cx.listener(|this, a: &crate::menus::ConnectHost, w, cx| this.connect_host(a.0.clone(), w, cx)))
            // Greyed out without a connection.
            .when(crate::remote::is_remote(cx), |d| {
                d.on_action(cx.listener(|this, _: &CloseRemote, w, cx| this.close_remote(w, cx)))
            })
            .on_action(cx.listener(|this, a: &HideToolWindow, w, cx| {
                let place = this.dock_of_panel_named(a.0, cx).unwrap_or(DockPlacement::Bottom);
                this.hide_dock(place, w, cx)
            }))
            .on_action(cx.listener(|this, a: &crate::menus::MoveToolWindow, w, cx| this.move_tool(a.0, a.1, w, cx)))
            .on_action(cx.listener(|this, _: &HideSide, w, cx| this.hide_dock(DockPlacement::Left, w, cx)))
            .on_action(cx.listener(|this, _: &LocateFile, _, cx| {
                let path = this.status.read(cx).editor().map(|e| e.read(cx).path.clone());
                let files = this.side.read(cx).files.clone();
                files.update(cx, |f, cx| f.reveal(path.clone(), cx));
                if let Some(path) = path {
                    let project = this.side.read(cx).project.clone();
                    project.update(cx, |v, cx| v.reveal(&path, cx));
                }
            }))
            .on_action(cx.listener(|this, _: &ReloadFromDisk, w, cx| this.reload_from_disk(w, cx)))
            .on_action(cx.listener(|this, _: &CollapseAll, _, cx| {
                let (files, project) = (this.side.read(cx).files.clone(), this.side.read(cx).project.clone());
                files.update(cx, |f, cx| {
                    f.expanded.clear();
                    cx.notify();
                });
                project.update(cx, |v, cx| v.collapse_all(cx));
            }))
            .on_action(cx.listener(|this, _: &CollapseGradle, _, cx| {
                this.gradle.update(cx, |g, cx| g.collapse_all(cx));
            }))
            .on_action(cx.listener(|this, _: &CollapseMaven, _, cx| {
                this.maven.update(cx, |g, cx| g.collapse_all(cx));
            }))
            .on_action(cx.listener(|this, _: &RefreshMaven, _, cx| {
                this.runs.update(cx, |r, cx| r.load_maven_goals(true, cx));
            }))
            .on_action(cx.listener(|this, _: &CollapseSpring, _, cx| {
                this.spring_window.update(cx, |w, cx| w.collapse_all(cx));
            }))
            .on_action(cx.listener(|this, _: &RefreshSpring, _, cx| {
                this.spring.update(cx, |s, cx| s.reload(cx));
            }))
            .on_action(cx.listener(|this, _: &ShowSpring, w, cx| {
                if !this.tool_open(Tool::Spring, cx) {
                    this.toggle_tool(Tool::Spring, w, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &crate::menus::ShowTerminal, w, cx| this.show_tool(Tool::Terminal, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ShowBuild, w, cx| this.show_tool(Tool::Build, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ShowOutput, w, cx| this.show_tool(Tool::Output, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ShowGradle, w, cx| this.show_tool(Tool::Gradle, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ShowMaven, w, cx| this.show_tool(Tool::Maven, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::BuildProject, w, cx| this.build_project(false, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::RebuildProject, w, cx| this.build_project(true, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::RunMavenGoals, w, cx| this.open_goal_picker(w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::SettingsKeymap, w, cx| {
                this.open_settings_at(crate::settings_view::Page::Keymap, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::menus::SettingsTerminal, w, cx| {
                this.open_settings_at(crate::settings_view::Page::Terminal, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::menus::SettingsAgents, w, cx| {
                this.open_settings_at(crate::settings_view::Page::ClaudeCode, w, cx)
            }))
            .on_action(cx.listener(|this, _: &crate::menus::SettingsBuildTools, w, cx| {
                this.open_settings_at(crate::settings_view::Page::Gradle, w, cx)
            }))
            .on_action(cx.listener(|this, _: &ShowProcesses, w, cx| {
                if !this.tool_open(Tool::Processes, cx) {
                    this.toggle_tool(Tool::Processes, w, cx);
                }
                this.processes.update(cx, |p, cx| p.look(cx));
            }))
            .on_action(cx.listener(|this, _: &ShowAgentLog, w, cx| this.show_tool(Tool::AgentLog, w, cx)))
            .on_action(cx.listener(|this, _: &StopIdleProcesses, _, cx| {
                this.processes.update(cx, |p, cx| {
                    p.stop_idle(cx);
                });
            }))
            .on_action(cx.listener(|this, _: &RestartJava, _, cx| this.restart_java(cx)))
            .on_action(cx.listener(|this, _: &EditConfigurations, w, cx| this.open_config_dialog(w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::EditEnvironments, w, cx| this.open_env_dialog(w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ShowTests, w, cx| this.show_tool(Tool::Tests, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ShowCypress, w, cx| this.show_tool(Tool::Cypress, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ShowBrowser, w, cx| this.show_tool(Tool::Browser, w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::RefreshCypress, _, cx| {
                this.cypress.update(cx, |c, cx| c.refresh(cx));
            }))
            .on_action(cx.listener(|this, _: &crate::menus::RecordAtCursor, w, cx| this.record_at_cursor(w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::PickLocator, w, cx| this.pick_locator(w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::StopRecording, _, cx| this.stop_recording(cx)))
            .on_action(cx.listener(|this, _: &crate::menus::OpenUiMode, _, cx| this.open_ui_mode(cx)))
            .on_action(cx.listener(|this, _: &RunSelected, w, cx| this.run_selected(false, w, cx)))
            .on_action(cx.listener(|this, _: &DebugSelected, w, cx| this.run_selected(true, w, cx)))
            .on_action(cx.listener(|this, _: &RunContext, w, cx| this.run_context(false, w, cx)))
            .on_action(cx.listener(|this, _: &DebugContext, w, cx| this.run_context(true, w, cx)))
            .on_action(cx.listener(|this, _: &StopRuns, _, cx| this.stop_runs(cx)))
            .on_action(cx.listener(|this, _: &StepOver, _, cx| this.debug_step("next", cx)))
            .on_action(cx.listener(|this, _: &StepInto, _, cx| this.debug_step("stepIn", cx)))
            .on_action(cx.listener(|this, _: &StepOut, _, cx| this.debug_step("stepOut", cx)))
            .on_action(cx.listener(|this, _: &Resume, _, cx| this.debug_step("continue", cx)))
            .on_action(cx.listener(|this, _: &PauseProgram, _, cx| this.pause_program(cx)))
            .on_action(cx.listener(|this, _: &RunToCursor, w, cx| this.run_to_cursor(w, cx)))
            .on_action(cx.listener(|this, _: &EvaluateExpression, w, cx| this.open_evaluate(w, cx)))
            .on_action(cx.listener(|this, _: &ToggleBreakpoint, w, cx| this.toggle_breakpoint_at_caret(w, cx)))
            .on_action(
                cx.listener(|this, _: &ToggleBreakpointEnabled, w, cx| this.toggle_breakpoint_enabled_at_caret(w, cx)),
            )
            .on_action(cx.listener(|this, _: &EditBreakpointCondition, w, cx| this.edit_breakpoint_condition(w, cx)))
            .on_action(cx.listener(|this, _: &ViewBreakpoints, w, cx| this.open_breakpoints(w, cx)))
            .on_action(cx.listener(|this, _: &SpringAtCaret, w, cx| this.spring_at_caret(w, cx)))
            .on_action(cx.listener(|this, _: &SpringProfiles, w, cx| this.open_profile_picker(w, cx)))
            .on_action(cx.listener(|this, a: &SetSpringProfiles, _, cx| {
                let mode = a.0.clone();
                this.spring.update(cx, |s, cx| s.set_profile_mode(mode, cx));
            }))
            .on_action(cx.listener(|this, _: &Rerun, _, cx| this.rerun_last(cx)))
            .on_action(cx.listener(|this, _: &RerunFailedTests, _, cx| this.rerun_failed_tests(cx)))
            .on_action(cx.listener(|this, _: &RunGradleTask, w, cx| this.open_task_picker(w, cx)))
            .on_action(cx.listener(|this, a: &RunTask, _, cx| this.run_task(a.build.clone(), a.task.clone(), cx)))
            .on_action(cx.listener(|this, a: &RunMavenGoal, _, cx| {
                let launch = crate::run::Launch::Maven {
                    build: a.build.clone(),
                    project: a.project.clone(),
                    module: a.module.clone(),
                    goals: a.goals.clone(),
                };
                this.runs.update(cx, |r, cx| {
                    r.start(launch, cx);
                });
            }))
            .on_action(cx.listener(|this, _: &SortStructure, _, cx| {
                this.structure.update(cx, |s, cx| {
                    use crate::lang::symbols::Sort;
                    let next = if s.sort == Sort::Name { Sort::Position } else { Sort::Name };
                    s.set_sort(next, cx)
                })
            }))
            .on_action(cx.listener(|_, _: &SyncGradle, _, cx| {
                if let Some(store) = crate::project_model::store(cx) {
                    store.update(cx, |s, cx| s.sync(cx));
                }
            }))
            .on_action(cx.listener(|this, _: &RefreshGradle, _, cx| {
                this.runs.update(cx, |r, cx| r.load_gradle_tasks(true, cx));
            }))
            .on_action(cx.listener(|this, _: &ClearOutput, _, cx| {
                this.model.update(cx, |m, cx| {
                    m.output.clear();
                    cx.notify();
                })
            }))
            .on_action(cx.listener(|this, _: &FindInFiles, w, cx| this.open_find_in_files(false, w, cx)))
            .on_action(cx.listener(|this, _: &ReplaceInFiles, w, cx| this.open_find_in_files(true, w, cx)))
            .on_action(cx.listener(|this, _: &UndoReplaceInFiles, w, cx| crate::find_in_files::undo(this, w, cx)))
            .on_action(cx.listener(|this, _: &GoToLine, w, cx| this.open_search(Mode::GoToLine, w, cx)))
            // Back and Forward only while there is somewhere to go (else greyed out).
            .when(self.history.can_go_back(), |d| {
                d.on_action(cx.listener(|this, _: &NavigateBack, w, cx| this.navigate_back(w, cx)))
            })
            .when(self.history.can_go_forward(), |d| {
                d.on_action(cx.listener(|this, _: &NavigateForward, w, cx| this.navigate_forward(w, cx)))
            })
            .on_action(cx.listener(|this, _: &CommandPalette, w, cx| this.open_palette(w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::TakeTour, w, cx| this.start_tour(w, cx)))
            .on_action(cx.listener(|this, _: &SplitRight, w, cx| this.split_right(w, cx)))
            .on_action(cx.listener(|this, _: &CloseProject, w, cx| this.close_project(w, cx)))
            .on_action(cx.listener(|this, _: &GoToSymbol, w, cx| this.open_symbols(false, w, cx)))
            .on_action(cx.listener(|this, _: &GoToSymbolInFile, w, cx| this.open_symbols(true, w, cx)))
            .on_action(cx.listener(|this, _: &ShowProblems, w, cx| this.show_problems(w, cx)))
            .on_action(cx.listener(|this, _: &ShowStructure, w, cx| this.toggle_tool(Tool::Structure, w, cx)))
            .on_action(cx.listener(|this, _: &FileStructure, w, cx| this.open_file_structure(w, cx)))
            .on_action(cx.listener(|this, _: &ShowHierarchy, w, cx| this.toggle_tool(Tool::Hierarchy, w, cx)))
            .on_action(cx.listener(|this, _: &TypeHierarchy, w, cx| {
                this.show_hierarchy(crate::lang::hierarchy::Mode::Subtypes, w, cx)
            }))
            .on_action(cx.listener(|this, _: &CallHierarchy, w, cx| {
                this.show_hierarchy(crate::lang::hierarchy::Mode::Callers, w, cx)
            }))
            .on_action(cx.listener(|this, _: &ToggleParamHints, w, cx| {
                let mut next = this.model.read(cx).settings.clone();
                next.param_hints = !next.param_hints;
                this.apply_settings(next, w, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleAutoSave, w, cx| {
                let mut next = this.model.read(cx).settings.clone();
                next.auto_save = next.auto_save.toggled();
                this.apply_settings(next, w, cx);
            }))
            .on_action(cx.listener(|this, _: &ClearRecent, _, cx| this.send(Action::ClearRecent, cx)))
            .on_action(
                cx.listener(|this, a: &OpenInTerminalAt, _, cx| this.send(Action::OpenInTerminal(a.0.clone()), cx)),
            )
            .on_action(cx.listener(|this, a: &OpenRecent, _, cx| this.send(Action::OpenRepo(a.0.clone()), cx)))
            .on_action(
                cx.listener(|this, a: &OpenRecentFile, _, cx| this.send(Action::OpenFile(a.0.clone(), None), cx)),
            )
            .on_action(cx.listener(|this, _: &ClearRecentFiles, _, cx| {
                this.model.update(cx, |m, cx| {
                    m.clear_recent_files(cx);
                    m.persist();
                });
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomIn, _, cx| this.zoom(Some(1.), cx)))
            .on_action(cx.listener(|this, _: &ZoomOut, _, cx| this.zoom(Some(-1.), cx)))
            .on_action(cx.listener(|this, _: &ZoomReset, _, cx| this.zoom(None, cx)))
            .on_action(cx.listener(|this, _: &CloseTab, w, cx| this.close_tab(w, cx)))
            .on_action(cx.listener(|this, _: &crate::menus::ReopenClosedTab, w, cx| this.reopen_closed_tab(w, cx)))
            .on_action(cx.listener(|this, _: &crate::editor::SendToClaude, w, cx| {
                crate::claude_ide::bridge::send_selection(this, w, cx)
            }))
            .on_action(cx.listener(|this, _: &Quit, w, cx| this.request_quit(w, cx)))
            .on_action(cx.listener(|this, _: &PrevCommit, w, cx| this.step_commit(true, w, cx)))
            .on_action(cx.listener(|this, _: &NextCommit, w, cx| this.step_commit(false, w, cx)));
        let root = act!(root, Open, free, |_| Action::PickFolder);
        let root = act!(root, FindRepos, free, |_| Action::PickScanFolder);
        let root = act!(root, CloneRepo, free, |_| Action::ShowClone);
        let root = act!(root, NewGroup, free, |_| Action::ShowNewGroup(None));
        let root = act!(root, Refresh, free && has_repo, |_| Action::Refresh);
        let root = act!(root, Checkout, free && has_repo, |_| Action::ShowCheckout);
        let root = act!(root, NewBranch, free && has_repo, |_| Action::ShowNewBranch(None));
        let root = act!(root, Pull, free && has_repo && idle, |_| Action::Pull(PullMode::Default));
        let root = act!(root, Fetch, free && has_repo && idle, |_| Action::Fetch);
        let root = act!(root, Push, free && has_repo && idle, |_| Action::Push);
        let root = act!(root, Commit, free && can_commit, |_| Action::Commit);
        let root = act!(root, Draft, free && can_draft, |_| Action::DraftMessage);
        let root = act!(root, Stage, free && stage, |e: Vec<FileEntry>| Action::Stage(stage_paths(&e)));
        let root = act!(root, Unstage, free && unstage, |e: Vec<FileEntry>| Action::Unstage(unstage_paths(&e)));
        let root = act!(root, Discard, free && discard, Action::AskDiscard);
        let root = act!(root, Trash, free && trash, Action::AskDeleteFiles);
        let root = act!(root, Github, has_github, |_| Action::OpenGithub);
        let root = root.when(free && project_open, |d| {
            d.on_action(cx.listener(|this, _: &Reveal, _, cx| {
                if let Some(root) = this.model.read(cx).project_root() {
                    this.send(Action::Reveal(root), cx);
                }
            }))
            // Show History of the file in front.
            .on_action(cx.listener(|this, _: &ShowFileHistory, window, cx| {
                if let Some(path) = this.active_editor(window, cx).map(|e| e.read(cx).path.clone()) {
                    this.send(Action::ShowHistory(path), cx);
                }
            }))
            // The external terminal at the file in front's folder, else the project's.
            .on_action(cx.listener(|this, _: &OpenInTerminal, window, cx| {
                let file = this.active_editor(window, cx).map(|e| e.read(cx).path.clone());
                if let Some(path) = file.or_else(|| this.model.read(cx).project_root()) {
                    this.send(Action::OpenInTerminal(path), cx);
                }
            }))
        });

        // Folders dropped from Finder open; while they hover, the window says so.
        let root = root.relative().on_drop(cx.listener(|this, paths: &ExternalPaths, _, cx| {
            for path in paths.paths() {
                this.send(Action::OpenPath(path.clone()), cx);
            }
        }));
        let (veil, on_veil) = (p.panel.opacity(0.9), p.fg);
        let drop_hint = div()
            .id("drop-hint")
            .absolute()
            .inset_0()
            .flex()
            .items_center()
            .justify_center()
            .text_size(px(24.))
            .bg(veil)
            .text_color(on_veil)
            // Opacity, not colour: gpui applies drag-over styles only after the text is laid out.
            .opacity(0.)
            .drag_over::<ExternalPaths>(|s, _, _, _| s.opacity(1.))
            .child(crate::look::label(ts!("workspace-drop-a-folder-to-open-it")));

        let git = self.side.read(cx).activity == Activity::Git;
        if self.status.read(cx).git != git {
            self.status.update(cx, |s, cx| {
                s.git = git;
                cx.notify();
            });
        }
        let main = if git {
            self.git.clone().into_any_element()
        } else {
            div()
                .size_full()
                .flex()
                .flex_col()
                .children(self.jdk_bar(cx))
                .children(self.node_bar(cx))
                .children(self.playwright_bar(cx))
                .children(self.gradle_bar(cx))
                .child(self.dock_area(cx))
                .into_any_element()
        };
        let title = self.title_bar(window, cx);
        root.child(title)
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .flex()
                    .child(self.left_stripe(cx))
                    .child(div().flex_1().min_w_0().h_full().child(main))
                    .child(self.right_stripe(cx)),
            )
            .child(self.status.clone())
            .child(self.update_toast.clone())
            .child(self.claude_changes.read(cx).indicator.clone())
            .child(drop_hint)
            .children(self.settings_sheet.clone().map(|sheet| {
                div()
                    .id("settings-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .on_drop(sheet::persist_on_drop(self.model.clone()))
                    .child(sheet::resizable(sheet::SETTINGS, sheet, &self.model, window, cx))
            }))
            .children(self.project_structure.clone().map(|view| {
                div()
                    .id("project-structure-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .on_drop(sheet::persist_on_drop(self.model.clone()))
                    .child(sheet::resizable(sheet::PROJECT_STRUCTURE, view, &self.model, window, cx))
            }))
            .children(self.connect_dialog.clone().map(|dialog| {
                div()
                    .id("connect-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .child(dialog)
            }))
            .children(self.remote_picker.clone().map(|picker| {
                div()
                    .id("remote-picker-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .child(picker)
            }))
            .children(self.new_project.clone().map(|dialog| {
                div()
                    .id("new-project-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .on_drop(sheet::persist_on_drop(self.model.clone()))
                    .child(sheet::resizable(sheet::NEW_PROJECT, dialog, &self.model, window, cx))
            }))
            .children(self.breakpoints_dialog.clone().map(|dialog| {
                div()
                    .id("breakpoints-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .child(dialog)
            }))
            .children(self.evaluate_dialog.clone().map(|dialog| {
                div()
                    .id("evaluate-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_start()
                    .justify_center()
                    .pt(px(TITLE_H + 60.))
                    .bg(p.scrim)
                    .occlude()
                    .child(dialog)
            }))
            .children(self.env_dialog.clone().map(|dialog| {
                div()
                    .id("env-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .child(dialog)
            }))
            .children(self.config_dialog.clone().map(|dialog| {
                div()
                    .id("config-backdrop")
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .bg(p.scrim)
                    .occlude()
                    .child(dialog)
            }))
            .children(self.find_in_files.clone().map(|view| {
                div().absolute().top(px(TITLE_H + 24.)).left_0().right_0().flex().justify_center().child(view)
            }))
            .children(self.search.clone().map(|view| {
                div().absolute().top(px(TITLE_H + 24.)).left_0().right_0().flex().justify_center().child(view)
            }))
            .children(self.tour.clone())
    }
}

/// What GPUI Kit's dock keeps of a closed bottom dock (a strip for its tab bar). The
/// stripes reopen it here, so the strip is cut off below the window's view.
pub(crate) const CLOSED_BOTTOM_STRIP: f32 = 29.;

impl Workspace {
    /// Starts the quick tour (Help ▸ Take a Quick Tour, and the first project's window).
    pub fn start_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tour.is_none() {
            self.show_activity(Activity::Project, window, cx);
            self.tour = Some(crate::tour::start(window, cx));
            cx.notify();
        }
    }

    /// The tour is done or skipped: it goes, the keyboard comes back to the window, and it does
    /// not start by itself again.
    pub fn end_tour(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.tour = None;
        window.focus(&self.focus, cx);
        self.model.update(cx, |m, _| {
            if !m.settings.tour_seen {
                m.settings.tour_seen = true;
                m.persist();
            }
        });
        cx.notify();
    }

    /// The tour, while it runs (for the tests).
    pub fn tour(&self) -> Option<&Entity<crate::tour::Tour>> {
        self.tour.as_ref()
    }

    fn dock_area(&self, cx: &App) -> gpui::AnyElement {
        let closed = !self.dock.read(cx).is_dock_open(DockPlacement::Bottom);
        crate::tabs::BOTTOM_CLOSED.set(closed);
        div()
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .child(
                div()
                    .absolute()
                    .top_0()
                    .left_0()
                    .right_0()
                    .bottom(px(if closed { -CLOSED_BOTTOM_STRIP } else { 0. }))
                    .child(self.dock.clone()),
            )
            .into_any_element()
    }
}

/// Whether a terminal has the keyboard: then Esc and the arrows are its own.
fn in_terminal(window: &Window) -> bool {
    window.context_stack().iter().any(|c| c.contains("Terminal"))
}

/// Actions every window answers, whatever has focus.
pub fn app_actions(cx: &mut App) {
    cx.on_action(|_: &Quit, cx| quit::quit_requested(cx));
    cx.on_action(|_: &Source, cx| cx.open_url(SOURCE_URL));
    cx.on_action(|_: &Issues, cx| cx.open_url(ISSUES_URL));
    cx.on_action(|_: &Website, cx| cx.open_url(WEBSITE_URL));
    crate::updates::app_actions(cx);
}

/// Save every tab on its own before a run, when autosave is on: the writes to wait for.
pub fn autosave_all(cx: &mut App) -> Vec<Task<()>> {
    let Some(ws) = cx.try_global::<quit::CurrentWorkspace>().and_then(|w| w.0.upgrade()) else { return Vec::new() };
    ws.update(cx, |ws, cx| {
        let editors = ws.editors(cx);
        ws.autosave_tasks(&editors, cx)
    })
}
