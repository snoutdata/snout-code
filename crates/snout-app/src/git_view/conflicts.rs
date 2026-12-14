//! Conflicts in the Git view: the bar over Files while Git is stopped on them (or in the
//! middle of a merge, a rebase, a cherry-pick or a revert), and the conflict solver, a
//! window of its own. The solver shows a conflicted file in three columns, yours, the
//! result and incoming, and each clash with what to take: yours, incoming, or both in either
//! order. Once every clash is picked, Save writes the result and marks the file resolved.
//! A file that cannot be combined a line at a time (binary, or deleted on one side) keeps
//! one side whole. One such window; Esc closes it.

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AnyWindowHandle, App, AppContext as _, Bounds, ClickEvent, Context, Entity, FocusHandle, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Render, SharedString, StatefulInteractiveElement as _,
    Styled as _, Subscription, Task, WeakEntity, Window, WindowBounds, WindowOptions, div, px, size, uniform_list,
};
use gpui_component::tooltip::Tooltip;
use snout_core::{Chunk, ConflictFile, Merged, Operation, Pick, Side};

use super::{DIFF_ROW, GitView, cell};
use crate::components::{Button, IconName, Tone};
use crate::look::{self, MONO_SIZE};
use crate::model::Action;
use crate::theme::{Palette, mix, palette};

/// The solver's list id, for its scroll.
const LIST: &str = "conflict-solver";
const DEFAULT_SIZE: (f32, f32) = (1440., 900.);
const LEAST: (f32, f32) = (720., 420.);
const SIZE_KEY: &str = "git-conflict-window";
/// The list of conflicted files beside the columns.
const FILES_W: f32 = 230.;

/// A screen line of the solver.
#[derive(Clone, Debug, PartialEq)]
pub enum SolverLine {
    /// A line both sides agree on, with its number in yours, the result and incoming.
    Same { text: String, n: [u32; 3] },
    /// The bar over clash `k`, with what to take.
    Bar(usize),
    /// A line of clash `k`: each column's line (number and text) this far down, if it has
    /// one. The result has none while the clash is not resolved.
    Clash { k: usize, yours: Option<(u32, String)>, result: Option<(u32, String)>, incoming: Option<(u32, String)> },
    /// Clash `k` is not resolved yet: the result column says so.
    Open(usize),
}

/// The lines of `text`, without their endings.
fn lines(text: &str) -> Vec<String> {
    text.split_inclusive('\n').map(|l| l.trim_end_matches(['\n', '\r']).to_owned()).collect()
}

/// Lay `merged` out as screen lines, its clashes resolved as `picks` says.
pub fn solver_lines(merged: &Merged, picks: &[Option<Pick>]) -> Vec<SolverLine> {
    let mut out = Vec::new();
    // The next line's number in yours, the result and incoming.
    let mut n = [1u32; 3];
    let mut k = 0;
    for chunk in &merged.chunks {
        match chunk {
            Chunk::Same(text) => {
                for line in lines(text) {
                    out.push(SolverLine::Same { text: line, n });
                    n = n.map(|x| x + 1);
                }
            }
            Chunk::Clash(c) => {
                out.push(SolverLine::Bar(k));
                let pick = picks.get(k).copied().flatten();
                let (yours, incoming) = (lines(&c.yours), lines(&c.incoming));
                let result = pick.map(|p| lines(&c.resolved(p))).unwrap_or_default();
                let rows = yours.len().max(incoming.len()).max(result.len()).max(1);
                for i in 0..rows {
                    let at =
                        |side: &[String], col: usize, n: &[u32; 3]| side.get(i).map(|t| (n[col] + i as u32, t.clone()));
                    let line = SolverLine::Clash {
                        k,
                        yours: at(&yours, 0, &n),
                        result: at(&result, 1, &n),
                        incoming: at(&incoming, 2, &n),
                    };
                    if i == 0 && pick.is_none() {
                        out.push(SolverLine::Open(k));
                    }
                    if !matches!(line, SolverLine::Clash { yours: None, result: None, incoming: None, .. }) {
                        out.push(line);
                    }
                }
                n[0] += yours.len() as u32;
                n[1] += result.len() as u32;
                n[2] += incoming.len() as u32;
                k += 1;
            }
        }
    }
    out
}

/// The solver: the file it shows, read, and how its clashes are picked.
pub struct ConflictWindow {
    /// The file shown (relative to the root); none when no file is conflicted.
    pub path: Option<String>,
    pub file: Option<Result<ConflictFile, String>>,
    pub picks: Vec<Option<Pick>>,
    /// The clash last gone to.
    pub at: Option<usize>,
    /// Go to the first clash once the file is in.
    first: bool,
    /// The repository read the file is of ([`crate::model::Model::snapshots`]).
    seen: u64,
    pub focus: FocusHandle,
    scroll: gpui::UniformListScrollHandle,
    pub handle: Option<AnyWindowHandle>,
    main: AnyWindowHandle,
    _read: Option<Task<()>>,
}

/// The window's root: what the Git view draws for it.
pub struct ConflictWindowView {
    git: WeakEntity<GitView>,
    title: String,
    _subscriptions: Vec<Subscription>,
}

impl ConflictWindowView {
    fn new(git: Entity<GitView>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let model = git.read(cx).model.clone();
        let subscriptions = vec![
            cx.observe(&git, |_, _, cx| cx.notify()),
            cx.observe(&model, |_, _, cx| cx.notify()),
            cx.observe_release_in(&git, window, |_, _, window, _| window.remove_window()),
            cx.observe_window_bounds(window, move |this, window, cx| {
                if window.is_maximized() || window.is_fullscreen() {
                    return;
                }
                let b = window.bounds().size;
                let Some(git) = this.git.upgrade() else { return };
                let model = git.read(cx).model.clone();
                model.update(cx, |m, _| {
                    m.settings.dialog_sizes.insert(SIZE_KEY.into(), [f32::from(b.width), f32::from(b.height)]);
                });
            }),
            cx.on_release({
                let git = git.downgrade();
                move |_, cx| {
                    let _ = git.update(cx, |g, cx| {
                        g.conflict_window = None;
                        g.model.update(cx, |m, _| m.persist());
                        cx.notify();
                    });
                }
            }),
        ];
        Self { git: git.downgrade(), title: String::new(), _subscriptions: subscriptions }
    }
}

impl Render for ConflictWindowView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let Some(git) = self.git.upgrade() else { return div().size_full().bg(p.panel) };
        let title = git.read(cx).conflict_window.as_ref().map(|w| match &w.path {
            Some(path) => format!("{} ({})", path.rsplit('/').next().unwrap_or(path), ts!("conflict-solver")),
            None => ts!("conflict-solver").to_owned(),
        });
        if let Some(title) = title.filter(|t| *t != self.title) {
            window.set_window_title(&title);
            self.title = title;
        }
        let body = git.update(cx, |g, cx| g.conflict_window_view(cx));
        div().size_full().bg(p.panel).children(body)
    }
}

/// A small button on a clash's bar, inside a line's height: the list's rows must all be
/// as tall as one another.
fn bar_button(
    id: impl Into<SharedString>,
    ico: IconName,
    text: impl Into<SharedString>,
    p: &Palette,
) -> gpui::Stateful<gpui::Div> {
    let id: SharedString = id.into();
    let (hover, pressed) = (p.button_hover, p.active);
    let selector = id.to_string();
    div()
        .id(id)
        .debug_selector(move || selector.clone())
        .flex_none()
        .h(px(DIFF_ROW - 2.))
        .px(px(6.))
        .flex()
        .items_center()
        .gap(px(4.))
        .rounded(px(4.))
        .bg(p.button)
        .border_1()
        .border_color(mix(p.fg, 0.1, p.button))
        .text_size(px(11.))
        .whitespace_nowrap()
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .child(crate::components::icon(ico, 12., p.fg))
        .child(text.into())
}

/// The tints of yours, the result and incoming in a clash.
fn tints(p: &Palette) -> (Hsla, Hsla, Hsla) {
    (mix(p.accent, 0.16, p.panel), p.diff_add(), mix(p.modified, 0.2, p.panel))
}

impl GitView {
    /// The bar over Files while Git is stopped on conflicts or in the middle of something.
    pub(super) fn conflict_bar(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let p = palette(cx);
        let m = self.model.read(cx);
        let conflicted = m.status.files.iter().filter(|f| f.conflicted).count();
        let op = m.operation.clone();
        if op.is_none() && conflicted == 0 {
            return None;
        }
        let head = m.status.branch.head.clone().unwrap_or_else(|| "HEAD".into());
        let busy = m.job.is_some();
        let agent = crate::agents::console_agent(cx);
        let title = crate::core_text::operation_title(op.as_ref(), &head);
        let detail = if conflicted > 0 {
            t!("conflict-files-left", count = conflicted)
        } else {
            ts!("conflict-all-resolved").to_owned()
        };
        let tone = if conflicted > 0 { Tone::Warning } else { Tone::Success };
        let color = tone.color(&p);
        let send = |a: Action| {
            let model = self.model.clone();
            move |_: &ClickEvent, _: &mut Window, cx: &mut App| model.update(cx, |m, cx| m.handle(a.clone(), cx))
        };
        let mut buttons: Vec<AnyElement> = Vec::new();
        if conflicted > 0 {
            buttons.push(
                Button::new("conflict-resolve", IconName::GitMerge)
                    .debug_selector("conflict-resolve")
                    .compact()
                    .primary()
                    .label(ts!("conflict-resolve"))
                    .on_click(send(Action::ResolveConflicts(None)))
                    .into_any_element(),
            );
            buttons.push(
                Button::new("conflict-agent", agent.icon)
                    .debug_selector("conflict-agent")
                    .compact()
                    .label(ts!("conflict-resolve-with-ai"))
                    .tooltip(t!("conflict-resolve-with-tip", agent = agent.name.to_string()))
                    .on_click(send(Action::ResolveWithAgent))
                    .into_any_element(),
            );
        }
        if let Some(op) = &op {
            let finish = if matches!(op, Operation::Merge { .. }) {
                ts!("conflict-commit-merge")
            } else {
                ts!("conflict-continue")
            };
            let ready = conflicted == 0 && !busy;
            let b = Button::new("conflict-continue", IconName::CircleCheck)
                .debug_selector("conflict-continue")
                .compact()
                .label(finish)
                .disabled(!ready)
                .on_click(send(Action::ContinueOperation));
            buttons.push(if conflicted == 0 { b.primary() } else { b }.into_any_element());
            if matches!(op, Operation::Rebase { .. } | Operation::CherryPick) {
                buttons.push(
                    Button::new("conflict-skip", IconName::ArrowRight)
                        .debug_selector("conflict-skip")
                        .compact()
                        .ghost()
                        .label(ts!("conflict-skip-commit"))
                        .disabled(busy)
                        .on_click(send(Action::SkipCommit))
                        .into_any_element(),
                );
            }
            buttons.push(
                Button::new("conflict-abort", IconName::CircleX)
                    .debug_selector("conflict-abort")
                    .compact()
                    .ghost()
                    .label(ts!("conflict-abort"))
                    .tooltip(ts!("conflict-abort-tip"))
                    .disabled(busy)
                    .on_click(send(Action::AbortOperation))
                    .into_any_element(),
            );
        }
        Some(
            div()
                .id("conflict-bar")
                .debug_selector(|| "conflict-bar".into())
                .flex_none()
                .mx(px(3.))
                .mt(px(3.))
                .px(px(12.))
                .py(px(7.))
                .flex()
                .items_center()
                .gap(px(10.))
                .rounded(px(8.))
                .bg(mix(color, 0.14, p.card))
                .border_1()
                .border_color(mix(color, 0.32, p.card))
                .child(crate::components::icon(
                    if conflicted > 0 { IconName::GitMerge } else { IconName::CircleCheck },
                    16.,
                    color,
                ))
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .child(
                            div()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(title),
                        )
                        .child(div().text_color(p.fg_dim).whitespace_nowrap().child(detail)),
                )
                .child(div().flex_none().flex().items_center().gap(px(6.)).children(buttons))
                .into_any_element(),
        )
    }

    /// Open the solver on `path` (relative to the root), or the first conflicted file.
    pub fn open_conflict_window(&mut self, path: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        let m = self.model.read(cx);
        let conflicted: Vec<String> = m.status.files.iter().filter(|f| f.conflicted).map(|f| f.path.clone()).collect();
        let asked = path.clone();
        let path = path.filter(|p| conflicted.contains(p)).or_else(|| conflicted.first().cloned());
        // Open on this file already, or on any when none is asked for: it comes forward as
        // it is, its picks kept.
        let shown = self.conflict_window.as_ref().filter(|w| w.path.is_some() && (asked.is_none() || w.path == path));
        if let Some(handle) = shown.and_then(|w| w.handle) {
            let focus = shown.map(|w| w.focus.clone()).unwrap_or_else(|| cx.focus_handle());
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    window.activate_window();
                    window.focus(&focus, cx);
                });
            });
            return;
        }
        let kept = m.settings.dialog_sizes.get(SIZE_KEY).map(|[w, h]| (*w, *h));
        let seen = m.snapshots;
        let (handle, focus, scroll) = match self.conflict_window.take() {
            Some(w) => (w.handle, w.focus, w.scroll),
            None => (None, cx.focus_handle(), gpui::UniformListScrollHandle::new()),
        };
        self.conflict_window = Some(ConflictWindow {
            path,
            file: None,
            picks: Vec::new(),
            at: None,
            first: true,
            seen,
            focus: focus.clone(),
            scroll,
            handle,
            main: window.window_handle(),
            _read: None,
        });
        self.read_conflict(cx);
        cx.notify();
        let git = cx.entity();
        cx.defer(move |cx| match handle {
            Some(handle) => {
                let _ = handle.update(cx, |_, window, cx| {
                    window.activate_window();
                    window.focus(&focus, cx);
                });
            }
            None => open_os_window(git, focus, kept, cx),
        });
    }

    pub fn close_conflict_window(&mut self, cx: &mut Context<Self>) {
        let Some(handle) = self.conflict_window.as_ref().and_then(|w| w.handle) else {
            self.conflict_window = None;
            return;
        };
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, _| window.remove_window());
        });
    }

    /// Read the solver's file again, off the UI thread. The picks stay while the file reads
    /// the same.
    fn read_conflict(&mut self, cx: &mut Context<Self>) {
        let Some(repo) = self.model.read(cx).repo.clone() else { return };
        let Some(w) = &mut self.conflict_window else { return };
        let Some(path) = w.path.clone() else {
            w.file = None;
            return;
        };
        let read = {
            let path = path.clone();
            cx.background_executor().spawn(async move { repo.conflict_file(&path).map_err(|e| e.to_string()) })
        };
        w._read = Some(cx.spawn(async move |this, cx| {
            let file = read.await;
            let _ = this.update(cx, |this, cx| {
                let Some(w) = this.conflict_window.as_mut().filter(|w| w.path.as_deref() == Some(&path)) else {
                    return;
                };
                let same = matches!((&w.file, &file), (Some(Ok(a)), Ok(b)) if a == b);
                if !same {
                    let clashes = file.as_ref().ok().and_then(|f| f.merged.as_ref()).map_or(0, Merged::clashes);
                    w.picks = vec![None; clashes];
                    w.at = None;
                }
                w.file = Some(file);
                if std::mem::take(&mut w.first) {
                    this.step_clash(true, cx);
                }
                cx.notify();
            });
        }));
    }

    /// Show another conflicted file.
    fn show_conflict(&mut self, path: String, cx: &mut Context<Self>) {
        let Some(w) = &mut self.conflict_window else { return };
        if w.path.as_deref() == Some(&path) {
            return;
        }
        w.path = Some(path);
        w.file = None;
        w.picks.clear();
        w.at = None;
        w.first = true;
        self.read_conflict(cx);
        cx.notify();
    }

    /// The repository was read again: the file shown is still conflicted, and read again,
    /// or the next one is shown.
    fn follow_conflicts(&mut self, cx: &mut Context<Self>) {
        let m = self.model.read(cx);
        let Some(w) = &self.conflict_window else { return };
        if w.seen == m.snapshots {
            return;
        }
        let snapshots = m.snapshots;
        let conflicted: Vec<String> = m.status.files.iter().filter(|f| f.conflicted).map(|f| f.path.clone()).collect();
        let Some(w) = &mut self.conflict_window else { return };
        w.seen = snapshots;
        match w.path.clone() {
            Some(path) if conflicted.contains(&path) => self.read_conflict(cx),
            _ => {
                w.path = None;
                w.file = None;
                if let Some(next) = conflicted.first().cloned() {
                    self.show_conflict(next, cx);
                }
            }
        }
    }

    /// Pick how clash `k` is resolved (none: not yet), and go on to the next one open.
    pub fn pick(&mut self, k: usize, pick: Option<Pick>, cx: &mut Context<Self>) {
        let Some(w) = &mut self.conflict_window else { return };
        if let Some(slot) = w.picks.get_mut(k) {
            *slot = pick;
        }
        w.at = Some(k);
        let next = w.picks.iter().skip(k + 1).position(Option::is_none).map(|i| k + 1 + i);
        if let Some(next) = next.filter(|_| pick.is_some()) {
            self.go_to_clash(next, cx);
        }
        cx.notify();
    }

    /// Go to clash `k`: it is the one shown, scrolled to the middle.
    fn go_to_clash(&mut self, k: usize, cx: &mut Context<Self>) {
        let Some(w) = &mut self.conflict_window else { return };
        let Some(Ok(file)) = &w.file else { return };
        let Some(merged) = &file.merged else { return };
        w.at = Some(k);
        let lines = solver_lines(merged, &w.picks);
        if let Some(i) = lines.iter().position(|l| *l == SolverLine::Bar(k)) {
            w.scroll.scroll_to_item(i, gpui::ScrollStrategy::Center);
        }
        cx.notify();
    }

    /// Every clash picked the same way.
    fn pick_all(&mut self, pick: Pick, cx: &mut Context<Self>) {
        let Some(w) = &mut self.conflict_window else { return };
        w.picks.iter_mut().for_each(|p| *p = Some(pick));
        cx.notify();
    }

    /// Go to the next clash (`forward`) or the one before.
    pub fn step_clash(&mut self, forward: bool, cx: &mut Context<Self>) {
        let Some(w) = &mut self.conflict_window else { return };
        let Some(Ok(file)) = &w.file else { return };
        let Some(merged) = &file.merged else { return };
        let count = merged.clashes();
        if count == 0 {
            return;
        }
        let next = match (w.at, forward) {
            (None, _) => w.picks.iter().position(Option::is_none).unwrap_or(0),
            (Some(c), true) => (c + 1).min(count - 1),
            (Some(c), false) => c.saturating_sub(1),
        };
        self.go_to_clash(next, cx);
    }

    fn send_resolve(&mut self, action: Action, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| m.handle(action, cx));
    }

    /// The solver's content: its bar, the conflicted files, then the three columns.
    pub fn conflict_window_view(&mut self, cx: &mut Context<Self>) -> Option<AnyElement> {
        self.follow_conflicts(cx);
        let w = self.conflict_window.as_ref()?;
        let p = palette(cx);
        let m = self.model.read(cx);
        let head = m.status.branch.head.clone().unwrap_or_else(|| "HEAD".into());
        let op = m.operation.clone();
        let busy = m.job.is_some();
        let conflicted: Vec<String> = m.status.files.iter().filter(|f| f.conflicted).map(|f| f.path.clone()).collect();
        let root = m.repo.as_ref().map(|r| r.root().to_owned());
        let agent = crate::agents::console_agent(cx);
        let (path, file, picks, at, focus, main) =
            (w.path.clone(), w.file.clone(), w.picks.clone(), w.at, w.focus.clone(), w.main);
        let scroll = w.scroll.clone();
        let this = cx.entity().downgrade();
        let (yours_name, incoming_name) = crate::core_text::conflict_sides(op.as_ref(), &head);
        let tip = |text: String| move |w: &mut Window, cx: &mut App| Tooltip::new(text.clone()).build(w, cx);

        let merged =
            file.as_ref().and_then(|f| f.as_ref().ok()).and_then(|f| f.merged.clone()).filter(|m| m.clashes() > 0);
        let count = merged.as_ref().map_or(0, Merged::clashes);
        let open = picks.iter().filter(|p| p.is_none()).count();
        let result = merged.as_ref().and_then(|m| m.resolved(&picks));

        let step = |id: &'static str, ico: IconName, forward: bool, text: &str| {
            let this = this.clone();
            look::icon_toggle(id, ico, false, &p)
                .debug_selector(move || id.to_owned())
                .tooltip(tip(crate::keymap::shown(text)))
                .on_click(move |_, _, cx| {
                    let _ = this.update(cx, |g, cx| g.step_clash(forward, cx));
                })
        };
        let where_ = match (at, count) {
            (_, 0) => String::new(),
            (Some(c), n) => t!("conflict-n-of", n = (c + 1).to_string(), count = n.to_string()),
            (None, n) => t!("conflict-count", count = n.to_string()),
        };
        let all = |id: &'static str, ico: IconName, text: &'static str, pick: Pick| {
            let this = this.clone();
            look::small_button(id, ico, text, &p).debug_selector(move || id.to_owned()).when(count > 0, |b| {
                b.on_click(move |_, _, cx| {
                    let _ = this.update(cx, |g, cx| g.pick_all(pick, cx));
                })
            })
        };
        // The file in the main window's editor, that window brought forward; this one stays.
        let open_in_editor = {
            let model = self.model.clone();
            let full = root.as_ref().zip(path.as_ref()).map(|(r, p)| r.join(p));
            look::small_button("conflict-open", IconName::SquarePen, ts!("git-open-in-editor"), &p)
                .debug_selector(|| "conflict-open".into())
                .when_some(full.filter(|_| merged.is_some()), |b, full| {
                    b.on_click(move |_, _, cx| {
                        model.update(cx, |m, cx| m.handle(Action::OpenFile(full.clone(), None), cx));
                        cx.defer(move |cx| {
                            let _ = main.update(cx, |_, window, _| window.activate_window());
                        });
                    })
                })
        };
        let ask_agent = {
            let model = self.model.clone();
            look::small_button("conflict-window-agent", agent.icon, ts!("conflict-resolve-with-ai"), &p)
                .debug_selector(|| "conflict-window-agent".into())
                .tooltip(tip(t!("conflict-resolve-with-tip", agent = agent.name.to_string())))
                .when(!conflicted.is_empty(), |b| {
                    b.on_click(move |_, _, cx| {
                        model.update(cx, |m, cx| m.handle(Action::ResolveWithAgent, cx));
                        cx.defer(move |cx| {
                            let _ = main.update(cx, |_, window, _| window.activate_window());
                        });
                    })
                })
        };
        let save = {
            let this = this.clone();
            let ready = result.is_some() && !busy;
            let (path, result) = (path.clone(), result.clone());
            Button::new("conflict-save", IconName::Check)
                .debug_selector("conflict-save")
                .compact()
                .primary()
                .label(ts!("conflict-save"))
                .disabled(!ready)
                .tooltip(if ready { ts!("conflict-save-tip") } else { ts!("conflict-save-not-yet") })
                .on_click(move |_, _, cx| {
                    let (Some(path), Some(text)) = (path.clone(), result.clone()) else { return };
                    let _ = this.update(cx, |g, cx| g.send_resolve(Action::ResolveWith { path, text }, cx));
                })
        };
        let file_name = path.as_deref().map(|p| p.rsplit('/').next().unwrap_or(p).to_owned()).unwrap_or_default();
        let bar = div()
            .flex_none()
            .h(px(44.))
            .px(px(12.))
            .flex()
            .items_center()
            .gap(px(8.))
            .child(div().flex_none().font_weight(gpui::FontWeight::SEMIBOLD).child(file_name))
            .when(count > 0, |d| {
                let left =
                    if open == 0 { ts!("conflict-all-picked").to_owned() } else { t!("conflict-left", count = open) };
                d.child(look::weak(left, &p))
            })
            .child(div().flex_1())
            .when(count > 0, |d| {
                d.child(step("conflict-previous", IconName::ChevronUp, false, ts!("conflict-previous")))
                    .child(step("conflict-next", IconName::ChevronDown, true, ts!("conflict-next")))
                    .when(!where_.is_empty(), |d| d.child(look::weak(where_, &p)))
                    .child(look::vseparator(&p))
                    .child(all("conflict-all-yours", IconName::ArrowRight, ts!("conflict-all-yours"), Pick::Yours))
                    .child(all(
                        "conflict-all-incoming",
                        IconName::ArrowLeft,
                        ts!("conflict-all-incoming"),
                        Pick::Incoming,
                    ))
                    .child(look::vseparator(&p))
            })
            .child(open_in_editor)
            .child(ask_agent)
            .when(count > 0, |d| d.child(save));

        // The conflicted files, the one shown picked.
        let files = div()
            .flex_none()
            .w(px(FILES_W))
            .h_full()
            .flex()
            .flex_col()
            .border_r_1()
            .border_color(p.border)
            .child(div().flex_none().px(px(10.)).py(px(6.)).text_color(p.weak()).child(ts!("conflict-files")))
            .children(conflicted.iter().enumerate().map(|(i, f)| {
                let picked = path.as_deref() == Some(f.as_str());
                let (name, dir) = match f.rsplit_once('/') {
                    Some((d, n)) => (n.to_owned(), d.to_owned()),
                    None => (f.clone(), String::new()),
                };
                let (this, f) = (this.clone(), f.clone());
                let full = f.clone();
                div()
                    .id(("conflict-file", i))
                    .debug_selector(move || format!("conflict-file-{i}"))
                    .flex_none()
                    .mx(px(4.))
                    .px(px(8.))
                    .py(px(4.))
                    .rounded(px(5.))
                    .flex()
                    .flex_col()
                    .cursor_pointer()
                    .when(picked, |d| d.bg(p.selection()))
                    .when(!picked, |d| d.hover(|s| s.bg(p.button_hover)))
                    .tooltip(move |w, cx| Tooltip::new(full.clone()).build(w, cx))
                    .child(div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(name))
                    .when(!dir.is_empty(), |d| {
                        d.child(
                            div()
                                .text_color(p.weak())
                                .text_size(px(11.5))
                                .whitespace_nowrap()
                                .overflow_hidden()
                                .text_ellipsis()
                                .child(dir),
                        )
                    })
                    .on_click(move |_, _, cx| {
                        let _ = this.update(cx, |g, cx| g.show_conflict(f.clone(), cx));
                    })
            }));

        let body = match (&path, &file) {
            (None, _) => self.no_conflicts_left(op.as_ref(), busy, cx),
            (Some(_), None) => div().flex_1().into_any_element(),
            (Some(_), Some(Err(e))) => {
                look::art_note(snout_core::art::spots::warning(), ts!("git-no-diff"), e.clone(), cx)
            }
            (Some(path), Some(Ok(f))) => match &merged {
                Some(merged) => self.solver_columns(merged, &picks, at, &yours_name, &incoming_name, &scroll, cx),
                None => self.whole_file(path, f, &yours_name, &incoming_name, busy, cx),
            },
        };

        Some(
            div()
                .id("git-conflict-window")
                .debug_selector(|| "git-conflict-window".into())
                .key_context("GitConflictWindow")
                .track_focus(&focus)
                .on_action(cx.listener(|g, _: &crate::search::SearchClose, _, cx| g.close_conflict_window(cx)))
                .on_action(cx.listener(|g, _: &super::NextChange, _, cx| g.step_clash(true, cx)))
                .on_action(cx.listener(|g, _: &super::PreviousChange, _, cx| g.step_clash(false, cx)))
                .size_full()
                .flex()
                .flex_col()
                .bg(p.panel)
                .overflow_hidden()
                .text_size(px(look::BODY))
                .text_color(p.fg)
                .font_family(look::ui_font(cx))
                .child(bar)
                .child(look::separator(&p))
                .child(
                    div()
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .child(files)
                        .child(div().flex_1().min_w_0().p(px(8.)).flex().flex_col().child(body)),
                )
                .into_any_element(),
        )
    }

    /// The three columns: yours, the result, incoming, each clash with its bar.
    #[allow(clippy::too_many_arguments)]
    fn solver_columns(
        &mut self,
        merged: &Merged,
        picks: &[Option<Pick>],
        at: Option<usize>,
        yours_name: &str,
        incoming_name: &str,
        scroll: &gpui::UniformListScrollHandle,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let lines = std::rc::Rc::new(solver_lines(merged, picks));
        let digits = lines
            .iter()
            .filter_map(|l| match l {
                SolverLine::Same { n, .. } => n.iter().max().copied(),
                _ => None,
            })
            .max()
            .unwrap_or(1)
            .to_string()
            .len()
            .max(3);
        let picks = picks.to_vec();
        let this = cx.entity().downgrade();
        let (yours_bg, result_bg, incoming_bg) = tints(&p);
        let sep = move |p: &Palette| {
            div().flex_none().w(px(2.)).h_full().flex().justify_center().child(div().w(px(1.)).h_full().bg(p.border))
        };
        let count = lines.len();
        let ui = look::ui_font(cx);
        let list = uniform_list(LIST, count, move |range, _, _| {
            range
                .map(|i| {
                    let line = div().h(px(DIFF_ROW)).w_full().flex();
                    match &lines[i] {
                        SolverLine::Same { text, n } => line
                            .child(cell(None, &[Some(n[0])], "", Some(text), digits, None, &p))
                            .child(sep(&p))
                            .child(cell(None, &[Some(n[1])], "", Some(text), digits, None, &p))
                            .child(sep(&p))
                            .child(cell(None, &[Some(n[2])], "", Some(text), digits, None, &p))
                            .into_any_element(),
                        SolverLine::Clash { yours, result, incoming, .. } => {
                            let side = |l: &Option<(u32, String)>, bg: Hsla| {
                                let bg = if l.is_some() { bg } else { p.stripe };
                                cell(
                                    Some(bg),
                                    &[l.as_ref().map(|l| l.0)],
                                    "",
                                    l.as_ref().map(|l| l.1.as_str()),
                                    digits,
                                    None,
                                    &p,
                                )
                            };
                            line.child(side(yours, yours_bg))
                                .child(sep(&p))
                                .child(side(result, result_bg))
                                .child(sep(&p))
                                .child(side(incoming, incoming_bg))
                                .into_any_element()
                        }
                        SolverLine::Open(_) => {
                            let warn = mix(p.warn, 0.16, p.panel);
                            line.child(cell(Some(p.stripe), &[None], "", None, digits, None, &p))
                                .child(sep(&p))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .h_full()
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .bg(warn)
                                        .text_color(p.warn)
                                        .font_family(ui.clone())
                                        .text_size(px(11.5))
                                        .child(ts!("conflict-unresolved")),
                                )
                                .child(sep(&p))
                                .child(cell(Some(p.stripe), &[None], "", None, digits, None, &p))
                                .into_any_element()
                        }
                        SolverLine::Bar(k) => {
                            let k = *k;
                            let pick = picks.get(k).copied().flatten();
                            let here = at == Some(k);
                            let on = |pick: Option<Pick>| {
                                let this = this.clone();
                                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                                    let _ = this.update(cx, |g, cx| g.pick(k, pick, cx));
                                }
                            };
                            let chosen = |label: &'static str| {
                                div().text_color(p.ok).text_size(px(11.5)).whitespace_nowrap().child(label)
                            };
                            let ground =
                                mix(if pick.is_some() { p.ok } else { p.warn }, if here { 0.2 } else { 0.1 }, p.panel);
                            let label = t!("conflict-number", n = (k + 1).to_string());
                            div()
                                .h(px(DIFF_ROW))
                                .w_full()
                                .flex()
                                .items_center()
                                .bg(ground)
                                .font_family(ui.clone())
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .gap(px(6.))
                                        .child(
                                            div()
                                                .text_size(px(11.5))
                                                .text_color(p.fg_dim)
                                                .whitespace_nowrap()
                                                .child(label),
                                        )
                                        .child(div().flex_1())
                                        .child(
                                            bar_button(
                                                format!("conflict-take-yours-{k}"),
                                                IconName::ArrowRight,
                                                ts!("conflict-take-yours"),
                                                &p,
                                            )
                                            .on_click(on(Some(Pick::Yours))),
                                        ),
                                )
                                .child(div().flex_none().w(px(2.)))
                                .child(
                                    div()
                                        .flex_1()
                                        .min_w_0()
                                        .px(px(6.))
                                        .flex()
                                        .items_center()
                                        .justify_center()
                                        .gap(px(6.))
                                        .overflow_hidden()
                                        .map(|d| match pick {
                                            Some(pick) => d
                                                .child(chosen(match pick {
                                                    Pick::Yours => ts!("conflict-took-yours"),
                                                    Pick::Incoming => ts!("conflict-took-incoming"),
                                                    Pick::YoursThenIncoming => ts!("conflict-took-both-yours-first"),
                                                    Pick::IncomingThenYours => ts!("conflict-took-both-incoming-first"),
                                                }))
                                                .child(
                                                    bar_button(
                                                        format!("conflict-undo-{k}"),
                                                        IconName::Undo2,
                                                        ts!("conflict-undo"),
                                                        &p,
                                                    )
                                                    .on_click(on(None)),
                                                ),
                                            None => d
                                                .child(
                                                    bar_button(
                                                        format!("conflict-both-yours-{k}"),
                                                        IconName::ArrowDown,
                                                        ts!("conflict-both-yours-first"),
                                                        &p,
                                                    )
                                                    .on_click(on(Some(Pick::YoursThenIncoming))),
                                                )
                                                .child(
                                                    bar_button(
                                                        format!("conflict-both-incoming-{k}"),
                                                        IconName::ArrowDown,
                                                        ts!("conflict-both-incoming-first"),
                                                        &p,
                                                    )
                                                    .on_click(on(Some(Pick::IncomingThenYours))),
                                                ),
                                        }),
                                )
                                .child(div().flex_none().w(px(2.)))
                                .child(
                                    div().flex_1().min_w_0().px(px(6.)).flex().items_center().child(
                                        bar_button(
                                            format!("conflict-take-incoming-{k}"),
                                            IconName::ArrowLeft,
                                            ts!("conflict-take-incoming"),
                                            &p,
                                        )
                                        .on_click(on(Some(Pick::Incoming))),
                                    ),
                                )
                                .into_any_element()
                        }
                    }
                })
                .collect()
        })
        .track_scroll(scroll)
        .flex_1()
        .font_family(look::mono_font(cx))
        .text_size(px(MONO_SIZE));
        let list = crate::components::scrolled(LIST, list, scroll);
        let heading = |text: &str, color: Hsla| {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .items_center()
                .gap(px(6.))
                .child(div().flex_none().size(px(8.)).rounded(px(2.)).bg(color))
                .child(div().whitespace_nowrap().overflow_hidden().text_ellipsis().child(text.to_owned()))
        };
        let (y, r, i) = (mix(p.accent, 0.6, p.panel), p.ok, mix(p.modified, 0.7, p.panel));
        div()
            .flex_1()
            .min_h_0()
            .flex()
            .flex_col()
            .child(
                div()
                    .flex_none()
                    .h(px(18.))
                    .mb(px(5.))
                    .flex()
                    .items_center()
                    .gap(px(8.))
                    .text_color(p.fg_dim)
                    .child(heading(yours_name, y))
                    .child(heading(ts!("conflict-result"), r))
                    .child(heading(incoming_name, i)),
            )
            .child(list)
            .into_any_element()
    }

    /// A file that cannot be combined a line at a time: keep one side whole, or mark it
    /// resolved as it is (once its markers are gone).
    fn whole_file(
        &mut self,
        path: &str,
        f: &ConflictFile,
        yours_name: &str,
        incoming_name: &str,
        busy: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let this = cx.entity().downgrade();
        let side = |id: &'static str, there: bool, name: &str, side: Side| {
            let this = this.clone();
            let path = path.to_owned();
            let state = if there { ts!("conflict-has-the-file") } else { ts!("conflict-deleted-the-file") };
            let label = if there { ts!("conflict-keep-this") } else { ts!("conflict-delete-it") };
            div()
                .flex_1()
                .p(px(14.))
                .flex()
                .flex_col()
                .gap(px(8.))
                .rounded(px(8.))
                .bg(p.card)
                .border_1()
                .border_color(p.border)
                .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(name.to_owned()))
                .child(div().text_color(p.fg_dim).child(state))
                .child(
                    Button::new(id, if there { IconName::Check } else { IconName::Trash })
                        .debug_selector(id)
                        .compact()
                        .label(label)
                        .disabled(busy)
                        .on_click(move |_, _, cx| {
                            let a = Action::ResolveSide { path: path.clone(), side };
                            let _ = this.update(cx, |g, cx| g.send_resolve(a, cx));
                        }),
                )
        };
        // Text with no markers left (edited by hand, or by an agent): it can be marked as it is.
        let as_is = f.merged.is_some() && !f.has_clashes();
        let text = if as_is { ts!("conflict-no-markers") } else { ts!("conflict-whole-file") };
        let mark = {
            let this = this.clone();
            let path = path.to_owned();
            Button::new("conflict-mark", IconName::CircleCheck)
                .debug_selector("conflict-mark")
                .compact()
                .primary()
                .label(ts!("conflict-mark-resolved"))
                .disabled(busy)
                .on_click(move |_, _, cx| {
                    let a = Action::MarkResolved(path.clone());
                    let _ = this.update(cx, |g, cx| g.send_resolve(a, cx));
                })
        };
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(14.))
            .child(div().max_w(px(560.)).child(crate::components::callout(Tone::Warning, text, &p)))
            .child(
                div()
                    .w(px(560.))
                    .flex()
                    .gap(px(12.))
                    .child(side("conflict-keep-yours", f.in_yours, yours_name, Side::Yours))
                    .child(side("conflict-keep-incoming", f.in_incoming, incoming_name, Side::Incoming)),
            )
            .when(as_is, |d| d.child(mark))
            .into_any_element()
    }

    /// No file is conflicted: say so, and offer to finish what is under way.
    fn no_conflicts_left(&mut self, op: Option<&Operation>, busy: bool, cx: &mut Context<Self>) -> AnyElement {
        let note =
            look::art_note(snout_core::art::clean(), ts!("conflict-none-left"), ts!("conflict-none-left-text"), cx);
        let Some(op) = op else { return note };
        let finish =
            if matches!(op, Operation::Merge { .. }) { ts!("conflict-commit-merge") } else { ts!("conflict-continue") };
        let model = self.model.clone();
        div()
            .flex_1()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .child(note)
            .child(
                Button::new("conflict-window-continue", IconName::CircleCheck)
                    .debug_selector("conflict-window-continue")
                    .primary()
                    .label(finish)
                    .disabled(busy)
                    .on_click(move |_, _, cx| model.update(cx, |m, cx| m.handle(Action::ContinueOperation, cx))),
            )
            .into_any_element()
    }
}

/// Open the solver's window at the size kept (or its first), centred.
fn open_os_window(git: Entity<GitView>, focus: FocusHandle, kept: Option<(f32, f32)>, cx: &mut App) {
    let (w, h) = kept.unwrap_or(DEFAULT_SIZE);
    let bounds = Bounds::centered(None, size(px(w.max(LEAST.0)), px(h.max(LEAST.1))), cx);
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(bounds)),
            window_min_size: Some(size(px(LEAST.0), px(LEAST.1))),
            titlebar: Some(gpui::TitlebarOptions { title: Some(ts!("conflict-solver").into()), ..Default::default() }),
            app_id: Some(crate::platform::APP_ID.to_owned()),
            ..Default::default()
        },
        |window, cx| {
            let view = cx.new(|cx| ConflictWindowView::new(git.clone(), window, cx));
            window.focus(&focus, cx);
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        },
    );
    match opened {
        Ok(handle) => git.update(cx, |g, _| {
            if let Some(w) = &mut g.conflict_window {
                w.handle = Some(handle.into());
            }
        }),
        Err(e) => {
            eprintln!("Could not open the conflict solver: {e}");
            git.update(cx, |g, cx| {
                g.conflict_window = None;
                cx.notify();
            });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lays_a_clash_out_beside_its_sides_and_numbers_each_column() {
        let text = "a\n<<<<<<< HEAD\nmine\n=======\ntheirs\nmore\n>>>>>>> x\nb\n";
        let merged = Merged::parse(text, false);
        let open = solver_lines(&merged, &[None]);
        assert_eq!(open[0], SolverLine::Same { text: "a".into(), n: [1, 1, 1] });
        assert_eq!(open[1], SolverLine::Bar(0));
        assert_eq!(open[2], SolverLine::Open(0));
        assert_eq!(
            open[3],
            SolverLine::Clash {
                k: 0,
                yours: Some((2, "mine".into())),
                result: None,
                incoming: Some((2, "theirs".into()))
            }
        );
        assert_eq!(open[4], SolverLine::Clash { k: 0, yours: None, result: None, incoming: Some((3, "more".into())) });
        // Nothing in the result yet: the line after the clash is its line 2 there.
        assert_eq!(open[5], SolverLine::Same { text: "b".into(), n: [3, 2, 4] });

        let both = solver_lines(&merged, &[Some(Pick::YoursThenIncoming)]);
        assert!(!both.contains(&SolverLine::Open(0)));
        let results: Vec<_> = both
            .iter()
            .filter_map(|l| match l {
                SolverLine::Clash { result: Some(r), .. } => Some(r.clone()),
                _ => None,
            })
            .collect();
        assert_eq!(results, [(2, "mine".into()), (3, "theirs".into()), (4, "more".into())]);
        assert_eq!(both.last(), Some(&SolverLine::Same { text: "b".into(), n: [3, 5, 4] }));
    }
}
