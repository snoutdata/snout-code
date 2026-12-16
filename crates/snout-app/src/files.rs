//! The file tree of the open project, in the Project tool window's Files view: folders open and close,
//! a click previews a file in an editor tab and a double click keeps it open. Files carry
//! their Git state in colour (modified, added, untracked, conflicted), what `.gitignore`
//! leaves out is listed dimmed, and indent guides show the nesting. The repository is
//! watched (through the host), so files made or deleted elsewhere show up at once. Folders
//! are read off the UI thread: a folder shows what it held until its new listing is in.

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::time::Duration;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, ClickEvent, Context, Entity, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_component::scroll::ScrollableElement as _;
use snout_core::FileEntry;
use snout_core::art::Glyph;
use snout_host::{Host, HostRef, WalkOptions};

use crate::art::glyph;
use crate::look;
use crate::model::{Action, Model};
use crate::theme::{Palette, mix, palette};

pub const ROW: f32 = crate::components::TREE_ROW_H;
const INDENT: f32 = 12.0;

/// A file or folder in the tree.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Entry {
    pub path: PathBuf,
    pub dir: bool,
    /// `.gitignore` leaves it out (or it sits in a folder that is left out).
    pub ignored: bool,
}

/// The folders and files directly in `dir` on `host`, folders first, each sorted by name.
/// What `.gitignore` leaves out is listed too, marked; the repository's own `.git` is not.
pub fn list_dir(host: &dyn Host, dir: &Path) -> Vec<Entry> {
    let Ok(read) = host.read_dir(dir) else { return Vec::new() };
    let options = WalkOptions { max_depth: Some(1), hidden: true, gitignore: true, ..Default::default() };
    let kept: HashSet<PathBuf> = host.walk(dir, &options).unwrap_or_default().into_iter().map(|e| e.path).collect();
    let mut out: Vec<Entry> = read
        .into_iter()
        .filter(|e| e.file_name() != ".git")
        .map(|e| Entry { ignored: !kept.contains(&e.path), path: e.path, dir: e.is_dir })
        .collect();
    out.sort_by(|a, b| {
        b.dir.cmp(&a.dir).then_with(|| {
            let (x, y) = (a.path.file_name().unwrap_or_default(), b.path.file_name().unwrap_or_default());
            x.to_string_lossy().to_lowercase().cmp(&y.to_string_lossy().to_lowercase())
        })
    });
    out
}

/// A file's Git state as the tree shows it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum GitMark {
    Untracked,
    Added,
    Modified,
    Conflicted,
}

impl GitMark {
    pub fn of(f: &FileEntry) -> Self {
        use snout_core::Change;
        if f.conflicted {
            Self::Conflicted
        } else if f.is_untracked() {
            Self::Untracked
        } else if f.index == Some(Change::Added) && f.worktree.is_none() {
            Self::Added
        } else {
            Self::Modified
        }
    }

    pub fn color(self, p: &Palette) -> Hsla {
        match self {
            Self::Untracked => p.ill_accent,
            Self::Added => p.ok,
            // The light palette's accent is its ink, so modified takes the amber there.
            Self::Modified if p.dark => p.accent,
            Self::Modified => p.warn,
            Self::Conflicted => p.error,
        }
    }

    pub fn letter(self) -> &'static str {
        match self {
            Self::Untracked => "U",
            Self::Added => "A",
            Self::Modified => "M",
            Self::Conflicted => "C",
        }
    }
}

/// The Git state of every changed file, and of every folder holding one (the strongest
/// state below it), keyed by full path.
pub fn git_marks(root: &Path, files: &[FileEntry]) -> HashMap<PathBuf, GitMark> {
    let mut marks: HashMap<PathBuf, GitMark> = HashMap::new();
    for f in files {
        if f.worktree == Some(snout_core::Change::Deleted) || f.index == Some(snout_core::Change::Deleted) {
            continue;
        }
        let mark = GitMark::of(f);
        let path = f.path.trim_end_matches('/');
        marks.insert(root.join(path), mark);
        let mut end = path.len();
        while let Some(slash) = path[..end].rfind('/') {
            let dir = root.join(&path[..slash]);
            let m = marks.entry(dir).or_insert(mark);
            *m = (*m).max(mark);
            end = slash;
        }
    }
    marks
}

pub struct FileTree {
    model: Entity<Model>,
    root: Option<PathBuf>,
    /// The folders open.
    pub expanded: HashSet<PathBuf>,
    /// The project's own row is closed.
    pub root_closed: bool,
    /// The Node packages of the project (folders with a `package.json`), drawn as modules.
    packages: HashSet<PathBuf>,
    /// The file of the editor tab in front, shown selected.
    pub active: Option<PathBuf>,
    /// What each folder read holds; shown, while it is read again, after the watcher says it
    /// changed.
    listing: HashMap<PathBuf, Vec<Entry>>,
    /// Folders whose listing is old, and folders being read.
    stale: HashSet<PathBuf>,
    reading: HashSet<PathBuf>,
    watcher: Option<snout_host::Watcher>,
    host: HostRef,
    /// The remote connection's state when last seen, to read every folder again once it is back.
    connection: Option<snout_remote::Status>,
    _watch: Option<gpui::Task<()>>,
}

impl FileTree {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |this, model, cx| {
            let root = model.read(cx).project_root();
            if root != this.root {
                this.set_root(root, cx);
            }
            cx.notify();
        })
        .detach();
        cx.observe_global::<crate::claude_ide::AgentFiles>(|_, cx| cx.notify()).detach();
        cx.observe_global::<crate::remote::Remote>(|this, cx| this.follow_connection(cx)).detach();
        // The watcher runs on its own thread; look for what it saw on a short timer.
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(150)).await;
                if this.update(cx, |this, cx| this.take_events(cx)).is_err() {
                    return;
                }
            }
        })
        .detach();
        let root = model.read(cx).project_root();
        let mut this = Self {
            model,
            root: None,
            expanded: HashSet::new(),
            root_closed: false,
            packages: HashSet::new(),
            active: None,
            listing: HashMap::new(),
            stale: HashSet::new(),
            reading: HashSet::new(),
            watcher: None,
            host: crate::host::host(cx),
            connection: crate::remote::connection(cx).map(|(_, s)| s),
            _watch: None,
        };
        this.set_root(root, cx);
        this
    }

    fn set_root(&mut self, root: Option<PathBuf>, cx: &mut Context<Self>) {
        self.listing.clear();
        self.stale.clear();
        self.reading.clear();
        self.expanded.clear();
        self.root_closed = false;
        self.packages.clear();
        self.watcher = None;
        self.root = root.clone();
        let Some(root) = root else {
            self._watch = None;
            return;
        };
        self.find_packages(cx);
        let host = self.host.clone();
        let watch = cx.background_executor().spawn({
            let root = root.clone();
            async move { host.watch(&root).ok() }
        });
        self._watch = Some(cx.spawn(async move |this, cx| {
            let watcher = watch.await;
            let _ = this.update(cx, |this, _| {
                if this.root.as_ref() == Some(&root) {
                    this.watcher = watcher;
                }
            });
        }));
    }

    /// Whether `dir` is a Node package of the project, drawn as a module.
    pub fn is_package(&self, dir: &Path) -> bool {
        self.packages.contains(dir)
    }

    /// Look for the project's Node packages off the UI thread.
    fn find_packages(&mut self, cx: &mut Context<Self>) {
        let Some(root) = self.root.clone() else { return };
        let host = self.host.clone();
        let found = cx.background_executor().spawn({
            let root = root.clone();
            async move { crate::run::node_run::packages(&*host, &root) }
        });
        cx.spawn(async move |this, cx| {
            let found: HashSet<PathBuf> = found.await.into_iter().collect();
            let _ = this.update(cx, |this, cx| {
                if this.root.as_ref() == Some(&root) && this.packages != found {
                    this.packages = found;
                    cx.notify();
                }
            });
        })
        .detach();
    }

    /// Mark the listings of the folders the watcher saw change as old.
    fn take_events(&mut self, cx: &mut Context<Self>) {
        let Some(w) = &self.watcher else { return };
        let mut changed = false;
        let mut all = false;
        let paths: Vec<PathBuf> = w.events.try_iter().flat_map(|e| e.paths).collect();
        let packages = paths
            .iter()
            .any(|p| p.ends_with("package.json") && !p.components().any(|c| c.as_os_str() == "node_modules"));
        for path in paths {
            if path.components().any(|c| c.as_os_str() == ".git") {
                // A .gitignore or the index changed: what is ignored may have too.
                all |= path.ends_with(".git/index") && !self.listing.is_empty();
                continue;
            }
            if path.ends_with(".gitignore") {
                all = true;
            }
            if let Some(parent) = path.parent().filter(|p| self.listing.contains_key(*p)) {
                changed |= self.stale.insert(parent.to_owned());
            }
            if self.listing.contains_key(&path) {
                changed |= self.stale.insert(path);
            }
        }
        if all {
            self.stale.extend(self.listing.keys().cloned());
            changed = true;
        }
        if changed {
            cx.notify();
        }
        if packages {
            self.find_packages(cx);
        }
    }

    /// A remote connection back from a drop: folders read meanwhile may have failed (and show
    /// empty), and changes were missed, so read every folder again.
    fn follow_connection(&mut self, cx: &mut Context<Self>) {
        use snout_remote::Status;
        let now = crate::remote::connection(cx).map(|(_, s)| s);
        if now == self.connection {
            return;
        }
        let was = std::mem::replace(&mut self.connection, now);
        if self.connection == Some(Status::Connected)
            && matches!(was, Some(Status::Lost(_) | Status::Reconnecting { .. }))
        {
            self.reload(cx);
        }
    }

    /// Read every folder again.
    pub fn reload(&mut self, cx: &mut Context<Self>) {
        self.stale.extend(self.listing.keys().cloned());
        cx.notify();
    }

    /// What `dir` holds as far as it is known; one not read yet (or old) is read off the UI
    /// thread, and the tree shows it once it is in.
    pub fn children(&mut self, dir: &Path, cx: &mut Context<Self>) -> Vec<Entry> {
        let known = self.listing.get(dir);
        if (known.is_none() || self.stale.contains(dir)) && self.reading.insert(dir.to_owned()) {
            self.stale.remove(dir);
            let (host, root, dir) = (self.host.clone(), self.root.clone(), dir.to_owned());
            let read = cx.background_executor().spawn({
                let dir = dir.clone();
                async move { list_dir(&*host, &dir) }
            });
            cx.spawn(async move |this, cx| {
                let entries = read.await;
                let _ = this.update(cx, |this, cx| {
                    if this.root != root || !this.reading.remove(&dir) {
                        return;
                    }
                    if this.listing.get(&dir) != Some(&entries) {
                        this.listing.insert(dir, entries);
                        cx.notify();
                    }
                });
            })
            .detach();
        }
        known.cloned().unwrap_or_default()
    }

    /// Stop following the disk, as a watch dead with its connection does.
    #[cfg(test)]
    pub fn drop_watcher(&mut self) {
        self.watcher = None;
    }

    pub fn toggle(&mut self, dir: PathBuf, cx: &mut Context<Self>) {
        if !self.expanded.remove(&dir) {
            self.expanded.insert(dir);
        }
        cx.notify();
    }

    /// Show `path` selected, its folders open.
    pub fn reveal(&mut self, path: Option<PathBuf>, cx: &mut Context<Self>) {
        if self.active == path {
            return;
        }
        if let (Some(path), Some(root)) = (&path, &self.root) {
            self.root_closed &= !path.starts_with(root);
            for dir in path.ancestors().skip(1) {
                if !dir.starts_with(root) || dir == root {
                    break;
                }
                self.expanded.insert(dir.to_owned());
            }
        }
        self.active = path;
        cx.notify();
    }

    /// The rows showing under the project's own row: every entry under an open folder, with
    /// its depth (1 for what the project's folder holds).
    pub fn rows(&mut self, cx: &mut Context<Self>) -> Vec<(Entry, usize)> {
        let Some(root) = self.root.clone() else { return Vec::new() };
        let mut out = Vec::new();
        if !self.root_closed {
            self.walk(&root, 1, false, &mut out, cx);
        }
        out
    }

    fn walk(&mut self, dir: &Path, depth: usize, ignored: bool, out: &mut Vec<(Entry, usize)>, cx: &mut Context<Self>) {
        for mut e in self.children(dir, cx) {
            e.ignored |= ignored;
            let open = e.dir && self.expanded.contains(&e.path);
            let (path, ignored) = (e.path.clone(), e.ignored);
            out.push((e, depth));
            if open {
                self.walk(&path, depth + 1, ignored, out, cx);
            }
        }
    }
}

impl FileTree {
    /// The project's folder, as the tree's first row: it opens and closes like a folder,
    /// with where it is beside its name.
    fn root_row(&self, root: &Path, name: String, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let home = self.host.info().home.clone();
        let place = crate::welcome::tilde(root, &home);
        let package = self.packages.contains(root);
        let tip: SharedString = root.display().to_string().into();
        crate::components::list_row_h("file-root", crate::components::RowState::current(false), ROW, p)
            .debug_selector(|| "file-root".into())
            .gap_0()
            .pl(px(2.))
            .pr(px(4.))
            .cursor_pointer()
            .text_color(p.fg)
            .child(div().w(px(14.)).h_full().flex_none().child(look::chevron(!self.root_closed, p.fg_dim)))
            .child(div().w(px(2.)))
            .child(crate::glyphs::icon(
                if package { crate::glyphs::Icon::Module } else { crate::glyphs::Icon::Folder },
                15.,
                p.lanes()[2],
            ))
            .child(
                div()
                    .min_w_0()
                    .ml(px(6.))
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(name),
            )
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .ml(px(8.))
                    .h_full()
                    .flex()
                    .text_size(px(11.5))
                    .child(crate::components::path_text("file-root-place", place, p.fg_dim)),
            )
            .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
            .on_click(cx.listener(|this, _: &ClickEvent, _, cx| {
                this.root_closed = !this.root_closed;
                cx.notify();
            }))
            .context_menu({
                let (model, root) = (self.model.clone(), root.to_owned());
                move |menu, window, cx| root_menu(menu, &model, &root, window, cx)
            })
            .into_any_element()
    }
}

/// The project folder's right-click menu: Project Settings… (for a project, not a plain
/// folder), then what the folders' menus have.
fn root_menu(
    menu: gpui_component::menu::PopupMenu,
    model: &Entity<Model>,
    root: &Path,
    window: &mut Window,
    cx: &mut Context<gpui_component::menu::PopupMenu>,
) -> gpui_component::menu::PopupMenu {
    use crate::components::{IconName, menu_icon};
    let send = |a: Action| {
        let model = model.clone();
        move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
            model.update(cx, |m, cx| m.handle(a.clone(), cx))
        }
    };
    let menu = if window.is_action_available(&crate::menus::ProjectStructure, cx) {
        menu.item(
            PopupMenuItem::new(ts!("cmd-project-structure"))
                .icon(menu_icon(IconName::FolderCog))
                .on_click(|_, window, cx| window.dispatch_action(Box::new(crate::menus::ProjectStructure), cx)),
        )
        .separator()
    } else {
        menu
    };
    menu.item(
        PopupMenuItem::new(crate::platform::reveal())
            .icon(menu_icon(IconName::FolderOpen))
            .on_click(send(Action::Reveal(root.to_owned()))),
    )
    .item(
        PopupMenuItem::new(ts!("cmd-open-in-external-terminal"))
            .icon(menu_icon(IconName::SquareTerminal))
            .on_click(send(Action::OpenInTerminal(root.to_owned()))),
    )
    .item(
        PopupMenuItem::new(ts!("projects-copy-path"))
            .icon(menu_icon(IconName::Copy))
            .on_click(send(Action::Copy(root.display().to_string()))),
    )
}

impl Render for FileTree {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let name = self.root.as_ref().map(|r| Model::dir_name(r));
        let rows = self.rows(cx);
        // Git's paths are relative to the repository, which may be above the project.
        let marks = match self.model.read(cx).project_git() {
            Some((repo, status)) => git_marks(&repo, &status.files),
            None => HashMap::new(),
        };
        let model = self.model.clone();
        let guide = mix(p.fg, 0.1, p.panel);
        let root_row = self.root.clone().zip(name.clone()).map(|(root, name)| self.root_row(&root, name, &p, cx));
        let items: Vec<AnyElement> = rows
            .into_iter()
            .enumerate()
            .map(|(i, (e, depth))| {
                let label = e.path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                let open = self.expanded.contains(&e.path);
                let selected = self.active.as_ref() == Some(&e.path);
                let mark = marks.get(&e.path).copied().filter(|_| !e.ignored);
                let ink = match mark {
                    _ if e.ignored => p.fg_dim.opacity(0.6),
                    Some(m) if e.dir => mix(m.color(&p), 0.8, p.fg),
                    Some(m) => m.color(&p),
                    None => p.fg,
                };
                let path = e.path.clone();
                let is_dir = e.dir;
                let model = model.clone();
                let package = is_dir && self.packages.contains(&e.path);
                let tip: SharedString = if package {
                    t!("files-node-package", path = (e.path.display()).to_string()).into()
                } else {
                    e.path.display().to_string().into()
                };
                let selector = label.clone();
                crate::components::list_row_h(("file-row", i), crate::components::RowState::current(selected), ROW, &p)
                    .debug_selector(move || format!("file-{selector}"))
                    .relative()
                    .gap_0()
                    .pl(px(2. + depth as f32 * INDENT))
                    .pr(px(4.))
                    .cursor_pointer()
                    .text_color(ink)
                    // Indent guides: a hairline under each open folder above this row.
                    .children((0..depth).map(|d| {
                        div().absolute().top_0().bottom_0().left(px(2. + d as f32 * INDENT + 7.)).w(px(1.)).bg(guide)
                    }))
                    .child(
                        div().w(px(14.)).h_full().flex_none().when(e.dir, |d| d.child(look::chevron(open, p.fg_dim))),
                    )
                    .child(div().w(px(2.)))
                    .map(|d| {
                        if package {
                            d.child(crate::glyphs::icon(
                                crate::glyphs::Icon::Module,
                                15.,
                                if e.ignored { ink } else { p.lanes()[2] },
                            ))
                        } else if e.dir {
                            d.child(glyph(
                                Glyph::Folder,
                                15.,
                                if e.ignored {
                                    ink
                                } else if p.tinted {
                                    p.hues[0]
                                } else {
                                    p.ill_ink
                                },
                            ))
                        } else {
                            d.child(
                                div()
                                    .opacity(if e.ignored { 0.55 } else { 1. })
                                    .child(crate::icons::file_icon(&e.path, 14., &p)),
                            )
                        }
                    })
                    .child(
                        div()
                            .flex_1()
                            .min_w_0()
                            .ml(px(6.))
                            .overflow_hidden()
                            .text_ellipsis()
                            .whitespace_nowrap()
                            .when(package, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                            .child(label),
                    )
                    .when_some(
                        crate::project_view::agent_dot((!e.dir).then_some(e.path.as_path()), &p, cx),
                        |d, dot| d.child(dot),
                    )
                    .when_some(mark.filter(|_| !e.dir), |d, m| {
                        d.child(
                            div()
                                .flex_none()
                                .w(px(14.))
                                .text_size(px(11.))
                                .font_family(look::MONO)
                                .text_color(m.color(&p))
                                .child(m.letter()),
                        )
                    })
                    .when(mark.is_some() && e.dir, |d| {
                        d.child(div().flex_none().mr(px(4.)).size(px(5.)).rounded_full().bg(ink.opacity(0.7)))
                    })
                    .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
                    .on_click(cx.listener({
                        let path = path.clone();
                        let dir = e.dir;
                        move |this, e: &ClickEvent, _, cx| {
                            if dir {
                                this.toggle(path.clone(), cx);
                            } else {
                                // One click looks at the file; two keep its tab open.
                                let a = if e.click_count() >= 2 {
                                    Action::OpenFile(path.clone(), None)
                                } else {
                                    Action::PreviewFile(path.clone())
                                };
                                this.model.update(cx, |m, cx| m.handle(a, cx));
                            }
                        }
                    }))
                    .context_menu(move |menu, _, cx| {
                        let dir = is_dir;
                        let is_root = model.read(cx).project_root().as_deref() == Some(path.as_path());
                        let send = |a: Action| {
                            let model = model.clone();
                            move |_: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
                                let a = a.clone();
                                model.update(cx, |m, cx| m.handle(a, cx))
                            }
                        };
                        let menu = if !dir {
                            menu.item(
                                PopupMenuItem::new(ts!("find-open"))
                                    .icon(crate::components::menu_icon(crate::components::IconName::File))
                                    .on_click(send(Action::OpenFile(path.clone(), None))),
                            )
                            .item(
                                PopupMenuItem::new(ts!("cmd-show-history"))
                                    .icon(crate::components::menu_icon(crate::components::IconName::FileClock))
                                    .on_click(send(Action::ShowHistory(path.clone()))),
                            )
                            .separator()
                        } else {
                            menu
                        };
                        menu.item(
                            PopupMenuItem::new(crate::platform::reveal())
                                .icon(crate::components::menu_icon(crate::components::IconName::FolderOpen))
                                .on_click(send(Action::Reveal(path.clone()))),
                        )
                        .item(
                            PopupMenuItem::new(ts!("cmd-open-in-external-terminal"))
                                .icon(crate::components::menu_icon(crate::components::IconName::SquareTerminal))
                                .on_click(send(Action::OpenInTerminal(path.clone()))),
                        )
                        .item(
                            PopupMenuItem::new(ts!("projects-copy-path"))
                                .icon(crate::components::menu_icon(crate::components::IconName::Copy))
                                .on_click(send(Action::Copy(path.display().to_string()))),
                        )
                        .when(!is_root, |m| m.item(delete_item(&model, &path, cx)))
                        .separator()
                        .item(
                            PopupMenuItem::new(ts!("tabs-reload-from-disk"))
                                .icon(crate::components::menu_icon(crate::components::IconName::RefreshCw))
                                .on_click(|_, window, cx| {
                                    window.dispatch_action(Box::new(crate::menus::ReloadFromDisk), cx)
                                }),
                        )
                    })
                    .into_any_element()
            })
            .collect();
        div()
            .size_full()
            .flex()
            .flex_col()
            .when(name.is_none(), |d| {
                use crate::components::{EmptyState, IconName};
                d.child(
                    EmptyState::new(snout_core::art::spots::no_project(), ts!("files-no-project-open"))
                        .hint(ts!("files-open-a-project-to-see-its-files"))
                        .primary_action("files-open", IconName::FolderOpen, ts!("cmd-open-project"), crate::menus::Open)
                        .compact(),
                )
            })
            .map(|d| match crate::remote::connection(cx) {
                Some((host, snout_remote::Status::Lost(_))) => {
                    use crate::components::{EmptyState, IconName};
                    d.child(
                        EmptyState::new(snout_core::art::spots::remote_lost(), ts!("files-the-connection-is-lost"))
                            .hint(t!("files-the-files-on-come-back-when-it-reconnects", host = host.to_string()))
                            .primary("files-reconnect", IconName::RefreshCw, ts!("status-reconnect"), |_, _, cx| {
                                crate::remote::reconnect(cx)
                            })
                            .compact(),
                    )
                }
                _ => d.child(
                    div()
                        .id("file-tree")
                        .flex_1()
                        .min_h_0()
                        .flex()
                        .flex_col()
                        .overflow_y_scrollbar()
                        .children(root_row)
                        .children(items),
                ),
            })
    }
}

/// A tree's Move to Trash entry: it always asks, and while Shift is held it reads (and is)
/// Delete Permanently.
pub(crate) fn delete_item(model: &Entity<Model>, path: &Path, cx: &gpui::App) -> PopupMenuItem {
    let trash = snout_core::can_trash(&*crate::host::host(cx));
    let (model, path) = (model.clone(), path.to_owned());
    PopupMenuItem::element(move |window, _| {
        let label = match (trash, window.modifiers().shift) {
            (true, false) => ts!("cmd-move-to-trash"),
            (true, true) => ts!("cmd-delete-permanently"),
            (false, _) => ts!("projects-delete"),
        };
        div().flex_1().on_modifiers_changed(|_, window, _| window.refresh()).child(label)
    })
    .icon(crate::components::menu_icon(crate::components::IconName::Trash))
    .on_click(move |e: &gpui::ClickEvent, _: &mut Window, cx: &mut gpui::App| {
        let a = Action::AskDeletePath(path.clone(), !e.modifiers().shift);
        model.update(cx, |m, cx| m.handle(a, cx))
    })
}
