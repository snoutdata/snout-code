//! The status bar across the foot of the window. Left: where the file in front sits
//! (project › folders › file), or what the app last did; in the Git view, the branch.
//! Right, for the editor tab in front: the caret's line and column, how much is selected,
//! the line endings, encoding and indentation, what the Java engine is doing, and a lock
//! on a file that cannot be edited.

use gpui::StatefulInteractiveElement as _;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, Styled as _,
    Subscription, WeakEntity, Window, div, px,
};
use gpui_component::Sizable as _;
use gpui_component::input::RopeExt as _;
use gpui_component::spinner::Spinner;

use crate::editor::EditorPanel;
use crate::glyphs::{Icon, icon};
use crate::model::Model;
use crate::theme::palette;

pub struct StatusBar {
    model: Entity<Model>,
    editor: Option<WeakEntity<EditorPanel>>,
    /// The Java engine is not there: Java files get no language features.
    pub java_missing: bool,
    /// The host is being asked whether the engine is there.
    looking: bool,
    /// The note saying why is open.
    pub java_note: bool,
    /// The background tasks' popover is open.
    pub tasks_open: bool,
    /// The language servers, for what Java is doing.
    hub: Option<Entity<crate::lang::LangHub>>,
    /// The Git view shows: the branch takes the breadcrumbs' place.
    pub git: bool,
    _hub_watch: Option<Subscription>,
    _processes_watch: Option<Subscription>,
    _update_watch: Subscription,
    _watch: Vec<Subscription>,
}

/// What the status bar says about an editor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EditorStatus {
    pub position: String,
    pub selection: Option<String>,
    pub indent: String,
    pub endings: &'static str,
    pub encoding: &'static str,
    pub language: &'static str,
    /// The file cannot be edited (a library's class file).
    pub read_only: bool,
}

impl EditorStatus {
    pub fn of(editor: &EditorPanel, cx: &gpui::App) -> Self {
        let state = editor.state.read(cx);
        let pos = state.cursor_position();
        let range = state.selected_range();
        let selection = (!range.is_empty()).then(|| {
            let text = state.text();
            let chars = text.offset_to_char_index(range.end) - text.offset_to_char_index(range.start);
            let lines = text.offset_to_point(range.end).row - text.offset_to_point(range.start).row;
            if lines > 0 {
                t!("status-chars-lines", chars = chars.to_string(), lines = (lines + 1).to_string())
            } else {
                t!("status-selected", chars = chars.to_string())
            }
        });
        Self {
            position: format!("{}:{}", pos.line + 1, pos.character + 1),
            selection,
            indent: editor.info.indent_label(),
            endings: if editor.info.crlf { "CRLF" } else { "LF" },
            encoding: "UTF-8",
            language: crate::icons::FileKind::of(&editor.path).language(),
            read_only: editor.class_file.is_some(),
        }
    }
}

impl StatusBar {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        let watch = vec![
            cx.observe(&model, |_, _, cx| cx.notify()),
            cx.observe_global::<crate::claude_ide::AgentSummary>(|_, cx| cx.notify()),
        ];
        // Whether the engine is there is asked of the host off the UI thread.
        Self::look_for_engine(cx);
        let java_missing = false;
        let updater = crate::updates::updater(cx);
        let update_watch = cx.observe(&updater, |_, _, cx| cx.notify());
        Self {
            model,
            editor: None,
            java_missing,
            looking: true,
            java_note: false,
            hub: None,
            git: false,
            tasks_open: false,
            _hub_watch: None,
            _processes_watch: None,
            _update_watch: update_watch,
            _watch: watch,
        }
    }

    /// Ask the host, off the UI thread, whether the engine distribution is there.
    fn look_for_engine(cx: &mut Context<Self>) {
        let host = crate::host::host(cx);
        let look = cx.background_executor().spawn(async move { crate::lang::java::engine_dist(&*host).is_none() });
        cx.spawn(async move |this, cx| {
            let missing = look.await;
            let _ = this.update(cx, |this, cx| {
                this.looking = false;
                if this.java_missing != missing {
                    this.java_missing = missing;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Show what the language servers are doing.
    pub fn set_hub(&mut self, hub: Entity<crate::lang::LangHub>, cx: &mut Context<Self>) {
        self._hub_watch = Some(cx.observe(&hub, |this, hub, cx| {
            // An engine build that ended, or an engine that started (on a remote host it is
            // installed just before, after this window looked): look for the engine again.
            let hub = hub.read(cx);
            let built = hub.engine_build.as_ref().is_some_and(|b| b.finished())
                || hub.servers.values().any(|s| s.pid().is_some());
            if built && this.java_missing && !this.looking {
                this.looking = true;
                Self::look_for_engine(cx);
            }
            cx.notify()
        }));
        self.hub = Some(hub);
        self._processes_watch = crate::processes::processes(cx).map(|p| cx.observe(&p, |_, _, cx| cx.notify()));
    }

    /// The Java engine the status bar speaks of was stopped, or kept stopping: Restart starts it.
    pub fn java_restartable(&self, cx: &gpui::App) -> bool {
        let Some(hub) = self.hub.as_ref() else { return false };
        let path = self.model.read(cx).project_root();
        hub.read(cx).server_for(path.as_deref()).is_some_and(|s| s.restartable())
    }

    /// The processes item: how much memory SnoutCode's processes take; a click shows them.
    fn processes_item(&self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let processes = crate::processes::processes(cx)?;
        let (count, memory, _) = crate::processes::totals(&processes.read(cx).rows);
        if count == 0 {
            return None;
        }
        let p = palette(cx);
        let hover_bg = p.button_hover;
        let tip: SharedString = t!(
            "status-snoutcodes-processes-running-of-memory-click-to-show",
            count = count.to_string(),
            memory = (crate::processes::bytes(memory)).to_string()
        )
        .into();
        Some(
            div()
                .id("status-processes")
                .debug_selector(|| "status-processes".into())
                .flex_none()
                .h(px(20.))
                .px(px(6.))
                .flex()
                .items_center()
                .gap(px(5.))
                .rounded(px(4.))
                .whitespace_nowrap()
                .cursor_pointer()
                .hover(move |s| s.bg(hover_bg))
                .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                .child(icon(Icon::Gear, 12., p.fg_dim))
                .child(crate::processes::bytes(memory))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::menus::ShowProcesses), cx))
                .into_any_element(),
        )
    }

    /// What the language server of the editor in front (or of the project) is doing, and
    /// whether it is busy: the Java engine's, a TypeScript server's, or a Metals's.
    pub fn java_status(&self, cx: &gpui::App) -> Option<(String, bool)> {
        let hub = self.hub.as_ref()?.read(cx);
        let path = self.editor().map(|e| {
            let e = e.read(cx);
            e.class_file.as_ref().map(|(_, root)| root.clone()).unwrap_or_else(|| e.path.clone())
        });
        let path = path.or_else(|| self.model.read(cx).project_root());
        let ts = || hub.ts_server_for(path.as_deref()).map(|s| (s.status(), s.busy()));
        // A TypeScript file in front speaks of its TypeScript server; anything else of the
        // Java engine, else (a Playwright project) of the TypeScript server.
        // A Scala file speaks of its Metals, once there is one.
        if path.as_deref().is_some_and(crate::lang::scala::is_scala)
            && let Some(s) = hub.scala_server_for(path.as_deref())
        {
            return Some((s.status(), s.busy()));
        }
        if path.as_deref().and_then(crate::lang::typescript::language_id).is_some() {
            return ts().or_else(|| hub.server_for(path.as_deref()).map(|s| (s.status(), s.busy())));
        }
        // A template speaks of its Angular server, any other HTML file of its HTML server,
        // a style sheet of its CSS server.
        let css = path.as_deref().and_then(crate::lang::typescript::css_language_id).is_some();
        if css || path.as_deref().is_some_and(crate::lang::typescript::is_html) {
            use crate::lang::typescript::Flavor;
            let node = |f| {
                hub.node_server_for(f, path.as_deref())
                    .filter(|s| path.as_deref().is_some_and(|p| p.starts_with(&s.root)))
                    // A project without Node: HTML and CSS simply go without, unannounced.
                    .filter(|s| {
                        !(matches!(s.flavor, Flavor::Html | Flavor::Css)
                            && matches!(s.stage, crate::lang::typescript::TsStage::NeedsNode(_)))
                    })
            };
            let found = if css { node(Flavor::Css) } else { node(Flavor::Angular).or_else(|| node(Flavor::Html)) };
            if let Some(s) = found {
                return Some((s.status(), s.busy()));
            }
        }
        hub.server_for(path.as_deref()).map(|s| (s.status(), s.busy())).or_else(ts)
    }

    /// Follow `editor` (the tab in front), or no editor.
    pub fn set_editor(&mut self, editor: Option<&Entity<EditorPanel>>, cx: &mut Context<Self>) {
        let same = match (&self.editor, editor) {
            (Some(a), Some(b)) => a.entity_id() == b.entity_id(),
            (None, None) => true,
            _ => false,
        };
        if same {
            return;
        }
        self._watch.truncate(1);
        self.editor = editor.map(|e| e.downgrade());
        if let Some(e) = editor {
            let state = e.read(cx).state.clone();
            self._watch.push(cx.observe(e, |_, _, cx| cx.notify()));
            self._watch.push(cx.observe(&state, |_, _, cx| cx.notify()));
        }
        cx.notify();
    }

    pub fn editor(&self) -> Option<Entity<EditorPanel>> {
        self.editor.as_ref().and_then(|e| e.upgrade())
    }

    /// Whether to say Java support is missing: the engine is not there, and a Java file is
    /// in front or the project is a Gradle build.
    pub fn shows_java_missing(&self, cx: &gpui::App) -> bool {
        if !self.java_missing {
            return false;
        }
        // An engine build on its way is not missing.
        if self.hub.as_ref().is_some_and(|h| h.read(cx).engine_build.is_some()) {
            return self.hub.as_ref().is_some_and(|h| h.read(cx).engine_build.as_ref().is_some_and(|b| b.finished()));
        }
        let java_file = self.editor().is_some_and(|e| crate::editor::language_for(&e.read(cx).path) == "java");
        let gradle = self.model.read(cx).project_root().is_some_and(|r| {
            crate::project_model::project_is_gradle_root(&r, cx) && crate::project_model::project_is_java(&r, cx)
        });
        java_file || gradle
    }

    /// What it says about the editor in front, if one is.
    pub fn editor_status(&self, cx: &gpui::App) -> Option<EditorStatus> {
        self.editor().map(|e| EditorStatus::of(e.read(cx), cx))
    }
}

impl StatusBar {
    /// Where the file in front sits: the project, its folders, the file with its icon.
    fn breadcrumbs(&self, cx: &gpui::App) -> Option<gpui::AnyElement> {
        let editor = self.editor()?;
        let e = editor.read(cx);
        let p = palette(cx);
        let path = e.path.clone();
        // A new file: its name. A file of its own beside the project: where it is, from the
        // home folder (as the project's files go from the project).
        let crumbs = if e.untitled.is_some() {
            vec![e.tab_name().to_string()]
        } else if crate::model::outside_project(&path) {
            let home = crate::host::host(cx).info().home.clone();
            let shown = crate::welcome::tilde(&path, &home);
            shown.split(['/', '\\']).filter(|s| !s.is_empty()).map(str::to_owned).collect()
        } else {
            e.crumbs()
        };
        let last = crumbs.len().saturating_sub(1);
        Some(
            div()
                .id("breadcrumbs")
                .debug_selector(|| "breadcrumbs".into())
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(3.))
                .overflow_hidden()
                .children(crumbs.into_iter().enumerate().map(move |(i, name)| {
                    div()
                        .flex()
                        .flex_none()
                        .items_center()
                        .gap(px(4.))
                        .when(i == last, |d| d.text_color(p.fg).child(crate::icons::file_icon(&path, 12., &p)))
                        .when(i == 0 && last > 0, |d| d.child(icon(Icon::Folder, 12., p.hue(0))))
                        .child(name)
                        .when(i < last, |d| d.child(icon(Icon::ChevronRight, 10., p.fg_dim)))
                }))
                .into_any_element(),
        )
    }
}

/// A thin progress bar: filled to `percent`, or a segment sliding along while how far is
/// not known.
pub fn progress_bar(percent: Option<u32>, width: f32, p: &crate::theme::Palette) -> gpui::AnyElement {
    let (track, fill) = (crate::theme::mix(p.fg, 0.15, p.ground), p.accent);
    gpui::canvas(
        |_, _, _| {},
        move |b, _, window, cx| {
            window.paint_quad(gpui::fill(b, track).corner_radii(px(1.5)));
            let w = b.size.width;
            let (x, len) = match percent {
                Some(pc) => (px(0.), w * (pc.min(100) as f32 / 100.)),
                None => {
                    let len = w * 0.3;
                    let t = if cx.reduce_motion() {
                        0.35
                    } else {
                        window.request_animation_frame();
                        (crate::status::started().elapsed().as_secs_f32() / 1.4).fract()
                    };
                    ((w + len) * t - len, len)
                }
            };
            let left = (b.origin.x + x).max(b.origin.x);
            let right = (b.origin.x + x + len).min(b.right());
            if right > left {
                let seg = gpui::Bounds::new(gpui::point(left, b.origin.y), gpui::size(right - left, b.size.height));
                window.paint_quad(gpui::fill(seg, fill).corner_radii(px(1.5)));
            }
        },
    )
    .flex_none()
    .w(px(width))
    .h(px(3.))
    .into_any_element()
}

/// The parts of a background task (a Java project's modules), each with its stage: the
/// first ones, with how many more there are.
fn task_parts(parts: &[(String, String, Option<u32>)], p: &crate::theme::Palette) -> gpui::AnyElement {
    const SHOWN: usize = 12;
    let rows = parts.iter().take(SHOWN).enumerate().map(|(i, (name, stage, percent))| {
        let ready = stage == ts!("model-ready");
        div()
            .debug_selector(move || format!("task-part-{i}"))
            .flex()
            .items_center()
            .gap(px(8.))
            .text_size(px(11.5))
            .child(div().flex_none().size(px(6.)).rounded(px(3.)).bg(if ready { p.ok } else { p.accent }))
            .child(div().flex_1().min_w_0().overflow_hidden().text_ellipsis().whitespace_nowrap().child(name.clone()))
            .child(div().flex_none().text_color(p.fg_dim).whitespace_nowrap().child(match percent {
                Some(pc) => format!("{stage} {pc}%"),
                None => stage.clone(),
            }))
    });
    div()
        .id("task-parts")
        .debug_selector(|| "task-parts".into())
        .pt(px(2.))
        .flex()
        .flex_col()
        .gap(px(3.))
        .children(rows)
        .when(parts.len() > SHOWN, |d| {
            d.child(
                div()
                    .text_size(px(11.5))
                    .text_color(p.fg_dim)
                    .child(t!("status-and-more", count = (parts.len() - SHOWN).to_string())),
            )
        })
        .into_any_element()
}

/// A line of a tool's activity, short enough for the status bar: a download names its file
/// rather than its whole address. The Output tool window has the line in full.
pub fn short_activity(line: &str) -> String {
    let line = line.trim();
    match line.split_once(' ') {
        Some((verb, url)) if url.contains("://") => {
            let file = url.trim_end_matches('/').rsplit('/').next().unwrap_or(url);
            format!("{verb} {file}")
        }
        _ => line.to_owned(),
    }
}

/// When the app started, for the sliding progress bars.
pub fn started() -> std::time::Instant {
    static START: std::sync::LazyLock<std::time::Instant> = std::sync::LazyLock::new(std::time::Instant::now);
    *START
}

impl StatusBar {
    /// Everything running in the background now.
    pub fn tasks(&self, cx: &gpui::App) -> Vec<crate::background::BgTask> {
        crate::background::tasks(self.hub.as_ref(), self.model.read(cx), cx)
    }

    /// The compact item of the background tasks: the one in front, its stage and a thin
    /// bar; a click lists them all.
    fn tasks_item(&mut self, cx: &mut Context<Self>) -> Option<gpui::AnyElement> {
        let tasks = self.tasks(cx);
        let Some(first) = tasks.first().cloned() else {
            self.tasks_open = false;
            return None;
        };
        let p = palette(cx);
        let hover_bg = p.button_hover;
        let more = tasks.len() - 1;
        let front = first.compact.clone().unwrap_or_else(|| first.stage.clone());
        let label = if more > 0 { format!("{front} (+{more})") } else { front };
        // What the task in front does this moment, so a long sync is seen to work.
        let activity = first.activity.as_deref().map(short_activity);
        let fg_dim = p.fg_dim;
        Some(
            div()
                .relative()
                .flex_none()
                .child(
                    div()
                        .id("status-tasks")
                        .debug_selector(|| "status-tasks".into())
                        .h(px(20.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(8.))
                        .rounded(px(4.))
                        .cursor_pointer()
                        .whitespace_nowrap()
                        .hover(move |s| s.bg(hover_bg))
                        .child(label)
                        .child(progress_bar(first.percent, 64., &p))
                        .when_some(activity, |d, a| {
                            d.child(
                                div()
                                    .id("status-activity")
                                    .debug_selector(|| "status-activity".into())
                                    .max_w(px(260.))
                                    .overflow_hidden()
                                    .text_ellipsis()
                                    .text_color(fg_dim)
                                    .child(a),
                            )
                        })
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.tasks_open = !this.tasks_open;
                            cx.notify();
                        })),
                )
                .when(self.tasks_open, |d| {
                    d.child(
                        gpui::deferred(
                            gpui::anchored().anchor(gpui::Anchor::BottomRight).child(
                                div()
                                    .id("tasks-popover")
                                    .debug_selector(|| "tasks-popover".into())
                                    .mb(px(30.))
                                    .w(px(340.))
                                    .p(px(12.))
                                    .flex()
                                    .flex_col()
                                    .gap(px(10.))
                                    .rounded(px(8.))
                                    .bg(p.card)
                                    .border_1()
                                    .border_color(p.border)
                                    .shadow_lg()
                                    .text_size(px(12.5))
                                    .text_color(p.fg)
                                    .child(
                                        div()
                                            .flex()
                                            .items_center()
                                            .gap(px(10.))
                                            .child(crate::art::drawing(snout_core::art::building(), 84., 56., None))
                                            .child(
                                                div()
                                                    .flex_1()
                                                    .min_w_0()
                                                    .flex()
                                                    .flex_col()
                                                    .child(
                                                        div()
                                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                                            .child(crate::look::label(ts!("status-in-the-background"))),
                                                    )
                                                    .child(div().text_color(p.fg_dim).child(crate::look::label(ts!(
                                                        "status-the-editor-works-meanwhile"
                                                    )))),
                                            )
                                            // The Output tool window has every line the tools said.
                                            .child(
                                                div()
                                                    .id("tasks-show-log")
                                                    .debug_selector(|| "tasks-show-log".into())
                                                    .flex_none()
                                                    .self_start()
                                                    .px(px(6.))
                                                    .py(px(2.))
                                                    .rounded(px(4.))
                                                    .text_color(p.accent)
                                                    .cursor_pointer()
                                                    .hover(move |s| s.bg(hover_bg))
                                                    .child(ts!("status-show-log"))
                                                    .on_click(cx.listener(|this, _, window, cx| {
                                                        this.tasks_open = false;
                                                        window.dispatch_action(Box::new(crate::menus::ShowOutput), cx);
                                                        cx.notify();
                                                    })),
                                            ),
                                    )
                                    .children(tasks.into_iter().map(|t| {
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap(px(4.))
                                            .child(
                                                div()
                                                    .flex()
                                                    .justify_between()
                                                    .gap(px(8.))
                                                    .child(
                                                        div()
                                                            .font_weight(gpui::FontWeight::MEDIUM)
                                                            .child(crate::look::label(t.title)),
                                                    )
                                                    .when_some(t.percent, |d, pc| {
                                                        d.child(
                                                            div()
                                                                .text_color(p.fg_dim)
                                                                .child(crate::look::label(format!("{pc}%"))),
                                                        )
                                                    }),
                                            )
                                            .child(div().text_color(p.fg_dim).child(crate::look::label(t.stage)))
                                            .child(progress_bar(t.percent, 316., &p))
                                            .when_some(t.activity.as_deref().map(short_activity), |d, a| {
                                                d.child(
                                                    div()
                                                        .debug_selector(|| "task-activity".into())
                                                        .text_size(px(11.5))
                                                        .text_color(p.fg_dim)
                                                        .overflow_hidden()
                                                        .text_ellipsis()
                                                        .whitespace_nowrap()
                                                        .child(a),
                                                )
                                            })
                                            .when(!t.parts.is_empty(), |d| d.child(task_parts(&t.parts, &p)))
                                    }))
                                    .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                        this.tasks_open = false;
                                        cx.notify();
                                    })),
                            ),
                        )
                        .with_priority(1),
                    )
                })
                .into_any_element(),
        )
    }
}

/// The connection to the remote machine, when the window works on one: its name and a dot
/// while it is up; while it comes back, or once it is lost (with Reconnect), saying so.
fn remote_item(cx: &mut Context<StatusBar>) -> Option<gpui::AnyElement> {
    let (host, status) = crate::remote::connection(cx)?;
    let p = palette(cx);
    let (text, dot) = crate::remote::describe_status(&host, &status, &p);
    let up = status == snout_remote::Status::Connected;
    let lost = matches!(status, snout_remote::Status::Lost(_));
    let hover = p.button_hover;
    Some(
        div()
            .id("status-remote")
            .debug_selector(|| "status-remote".into())
            .flex_none()
            .h(px(20.))
            .px(px(6.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(4.))
            .whitespace_nowrap()
            .child(div().flex_none().size(px(7.)).rounded_full().bg(dot))
            .child(if up { host.clone() } else { text })
            .when(!up && !lost, |d| d.child(Spinner::new().xsmall()))
            .when(lost, |d| {
                d.child(
                    div()
                        .id("status-reconnect")
                        .debug_selector(|| "status-reconnect".into())
                        .px(px(6.))
                        .rounded(px(4.))
                        .text_color(p.accent)
                        .cursor_pointer()
                        .hover(move |s| s.bg(hover))
                        .child(ts!("status-reconnect"))
                        .on_click(|_, _, cx| crate::remote::reconnect(cx)),
                )
            })
            .into_any_element(),
    )
}

/// The agents' changes waiting for review: "Claude changed 3 files · Review", in the
/// agent's colour; a click opens the Agent Changes window.
fn agent_item(cx: &gpui::App) -> Option<gpui::AnyElement> {
    let s = cx.try_global::<crate::claude_ide::AgentSummary>()?;
    if s.files == 0 {
        return None;
    }
    let p = palette(cx);
    let what = s.text(|id| crate::agents::by_id(id, cx).short.to_string());
    // One agent: its icon and colour; several: the agents' icon, and the accent.
    let (icon, color) = match s.agents.as_slice() {
        [one] => {
            let agent = crate::agents::by_id(one, cx);
            (agent.icon, agent.color(&p))
        }
        _ => (crate::components::IconName::Bot, p.accent),
    };
    let hover_bg = p.button_hover;
    Some(
        div()
            .id("status-agents")
            .debug_selector(|| "status-agents".into())
            .flex_none()
            .h(px(20.))
            .px(px(7.))
            .mr(px(4.))
            .flex()
            .items_center()
            .gap(px(6.))
            .rounded(px(4.))
            .whitespace_nowrap()
            .cursor_pointer()
            .hover(move |s| s.bg(hover_bg))
            .tooltip(|w, cx| {
                gpui_component::tooltip::Tooltip::new(ts!("status-changes-the-agents-made-that-wait-for-your"))
                    .build(w, cx)
            })
            .child(crate::components::icon(icon, 12., color))
            .child(div().text_color(p.fg).child(what))
            .child(div().child("\u{00b7}"))
            .child(div().text_color(color).font_weight(gpui::FontWeight::MEDIUM).child(ts!("status-review")))
            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::claude_ide::ShowAgentChanges), cx))
            .into_any_element(),
    )
}

impl Render for StatusBar {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let java_item = self.shows_java_missing(cx).then(|| self.java_missing_item(cx));
        let java = self.java_status(cx);
        let restartable = self.java_restartable(cx);
        let processes = self.processes_item(cx);
        let crumbs = if self.git { None } else { self.breadcrumbs(cx) };
        let status = if self.git { None } else { self.editor_status(cx) };
        let m = self.model.read(cx);
        let busy = m.job.is_some();
        let hover_bg = p.button_hover;
        let item = move |id: &'static str, text: SharedString| {
            div()
                .id(id)
                .debug_selector(move || id.to_owned())
                .flex_none()
                .h(px(20.))
                .px(px(6.))
                .flex()
                .items_center()
                .rounded(px(4.))
                .whitespace_nowrap()
                .hover(move |s| s.bg(hover_bg))
                .child(text)
        };
        // Left: what runs (with its spinner), else where the file in front sits, else
        // what the app last did. In the Git view, the branch.
        let left = if busy || crumbs.is_none() {
            div()
                .flex()
                .items_center()
                .gap(px(6.))
                .min_w_0()
                .when(busy, |d| d.child(Spinner::new().xsmall()))
                .when_some(message_icon(m).filter(|_| !busy), |d, (i, c)| {
                    d.child(crate::components::icon(i, 13., c(&p)))
                })
                .child(
                    div()
                        .whitespace_nowrap()
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(crate::look::text(m.message.clone())),
                )
                .when_some(m.branch_summary().filter(|_| self.git), |d, s| {
                    d.child(div().w(px(10.))).child(
                        div()
                            .flex()
                            .items_center()
                            .gap(px(5.))
                            .when(p.tinted, |d| {
                                d.h(px(18.)).px(px(7.)).rounded(px(9.)).bg(p.wash(p.branch())).text_color(if p.dark {
                                    p.branch()
                                } else {
                                    p.fg
                                })
                            })
                            .child(icon(Icon::Branch, 13., if p.tinted { p.branch() } else { p.fg_dim }))
                            .child(div().whitespace_nowrap().child(crate::look::text(s))),
                    )
                })
                .into_any_element()
        } else {
            crumbs.unwrap_or_else(|| div().into_any_element())
        };
        div()
            .id("status-bar")
            .flex()
            .flex_none()
            .items_center()
            .gap(px(2.))
            .pl(px(10.))
            .pr(px(8.))
            .h(px(26.))
            .bg(p.frame())
            .text_size(px(12.))
            .text_color(p.fg_dim)
            .child(div().flex_1().min_w_0().child(left))
            .children(agent_item(cx))
            .children(crate::updates::status_item(cx))
            .when_some(status, |d, s| {
                d.child(item("status-position", s.position.into()).when(p.tinted, |d| {
                    d.h(px(18.))
                        .bg(p.wash(p.accent))
                        .text_color(if p.dark { p.accent } else { p.fg })
                        .rounded(px(9.))
                        .px(px(8.))
                }))
                .when_some(s.selection, |d, sel| d.child(item("status-selection", sel.into())))
                .child(item("status-endings", s.endings.into()))
                .child(item("status-encoding", s.encoding.into()))
                .child(item("status-indent", s.indent.into()))
            })
            .children(java_item)
            .children(self.tasks_item(cx))
            .children(remote_item(cx))
            .when_some(java.filter(|(_, busy)| !busy), |d, (text, busy)| {
                d.child(
                    div()
                        .id("status-java")
                        .debug_selector(|| "status-java".into())
                        .flex_none()
                        .h(px(20.))
                        .px(px(6.))
                        .flex()
                        .items_center()
                        .gap(px(5.))
                        .rounded(px(4.))
                        .whitespace_nowrap()
                        .hover(move |s| s.bg(hover_bg))
                        .when(busy, |d| d.child(Spinner::new().xsmall()))
                        .child(text)
                        .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::menus::ShowProblems), cx)),
                )
                .when(restartable, |d| {
                    d.child(
                        div()
                            .id("status-java-restart")
                            .debug_selector(|| "status-java-restart".into())
                            .flex_none()
                            .h(px(20.))
                            .px(px(6.))
                            .flex()
                            .items_center()
                            .gap(px(4.))
                            .rounded(px(4.))
                            .whitespace_nowrap()
                            .cursor_pointer()
                            .text_color(p.accent)
                            .hover(move |s| s.bg(hover_bg))
                            .child(crate::components::icon(crate::components::IconName::RotateCw, 12., p.accent))
                            .child(ts!("status-restart"))
                            .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::menus::RestartJava), cx)),
                    )
                })
            })
            .children(processes)
            .when(self.editor_status(cx).is_some_and(|s| s.read_only) && !self.git, |d| {
                d.child(
                    div()
                        .id("status-lock")
                        .debug_selector(|| "status-lock".into())
                        .px(px(4.))
                        .tooltip(|w, cx| gpui_component::tooltip::Tooltip::new(ts!("status-read-only")).build(w, cx))
                        .child(icon(Icon::Lock, 13., p.fg_dim)),
                )
            })
    }
}

/// Why Java support is missing, and how to get it.
pub const JAVA_MISSING_NOTE: &str = "Java support needs SnoutCode's Java engine, which is not built. \
Run ./snout.sh again: it builds the engine with JDK 21, and downloads one when none is installed \
(or set SNOUT_JDK21 to a JDK 21 folder). Then restart SnoutCode.";

impl StatusBar {
    /// The quiet "Java support unavailable" item; a click opens the note saying why.
    fn java_missing_item(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let p = palette(cx);
        let hover_bg = p.button_hover;
        div()
            .relative()
            .flex_none()
            .child(
                div()
                    .id("status-java-missing")
                    .debug_selector(|| "status-java-missing".into())
                    .h(px(20.))
                    .px(px(6.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .whitespace_nowrap()
                    .cursor_pointer()
                    .text_color(p.fg_dim)
                    .hover(move |s| s.bg(hover_bg))
                    .child(ts!("status-java-support-unavailable"))
                    .on_click(cx.listener(|this, _, _, cx| {
                        this.java_note = !this.java_note;
                        cx.notify();
                    })),
            )
            .when(self.java_note, |d| {
                d.child(
                    gpui::deferred(
                        gpui::anchored().anchor(gpui::Anchor::BottomRight).child(
                            div()
                                .id("java-missing-note")
                                .debug_selector(|| "java-missing-note".into())
                                .mb(px(26.))
                                .w(px(360.))
                                .p(px(12.))
                                .rounded(px(8.))
                                .bg(p.card)
                                .border_1()
                                .border_color(p.border)
                                .shadow_lg()
                                .text_size(px(12.5))
                                .text_color(p.fg)
                                .child(crate::look::text(JAVA_MISSING_NOTE))
                                .on_mouse_down_out(cx.listener(|this, _, _, cx| {
                                    this.java_note = false;
                                    cx.notify();
                                })),
                        ),
                    )
                    .with_priority(1),
                )
            })
            .into_any_element()
    }
}

/// The icon of the status bar's message: a failure (Git said no) or a job done, as the
/// output's last line has it; nothing for other news.
type Ink = fn(&crate::theme::Palette) -> gpui::Hsla;

fn message_icon(m: &crate::model::Model) -> Option<(crate::components::IconName, Ink)> {
    use crate::components::IconName;
    let last = m.output.last()?;
    if m.message.is_empty() || !last.text.starts_with(m.message.as_str()) {
        return None;
    }
    Some(if last.error {
        (IconName::OctagonAlert, |p: &crate::theme::Palette| p.error)
    } else {
        (IconName::CircleCheck, |p: &crate::theme::Palette| p.ok)
    })
}

#[cfg(test)]
mod activity_tests {
    #[test]
    fn a_download_names_its_file() {
        use super::short_activity;
        assert_eq!(
            short_activity("Download https://repo.maven.apache.org/maven2/org/x/y/1.0/y-1.0.jar"),
            "Download y-1.0.jar"
        );
        assert_eq!(short_activity(" Task :core:compileScala "), "Task :core:compileScala");
        assert_eq!(short_activity("Configure project :app"), "Configure project :app");
    }
}
