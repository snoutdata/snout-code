//! The workspace's side of the language servers: opening the places they point to (files
//! and library class files), applying their edits, the symbol boxes, the Problems and
//! References tabs, and the bar offering to download a JDK.

use std::path::{Path, PathBuf};
use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Context, Entity, InteractiveElement as _, IntoElement, ParentElement as _,
    StatefulInteractiveElement as _, Styled as _, Task, Window, div, px,
};
use gpui_component::dock::{DockPlacement, PanelId, panel_handle};
use lsp_types::{Position, Uri, WorkspaceEdit};
use serde_json::{Value, json};

use super::Workspace;
use crate::editor::EditorPanel;
use crate::lang::edits::{self, Step};
use crate::lang::{HubEvent, LangHub};
use crate::look;
use crate::search::{Item, Mode, SearchEvent, SearchView};
use crate::theme::{mix, palette};

impl Workspace {
    pub(super) fn on_hub_event(
        &mut self,
        _: &Entity<LangHub>,
        e: &HubEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match e {
            HubEvent::Changed => cx.notify(),
            HubEvent::Open { root, uri, at } => self.open_location(root.clone(), uri.clone(), *at, window, cx),
            HubEvent::ApplyEdit { edit, reply } => {
                let applied = self.apply_edit(edit.clone(), window, cx);
                let reply = reply.clone();
                cx.spawn(async move |this, cx| {
                    let applied = applied.await;
                    if let Some((kind, root, id)) = reply {
                        let _ = this.update(cx, |this, cx| this.hub.read(cx).reply_apply(kind, &root, id, applied));
                    }
                })
                .detach();
            }
            HubEvent::Engine { .. } => {}
            HubEvent::References { title, locations } => {
                let (title, locations) = (title.clone(), locations.clone());
                self.references.update(cx, |r, cx| r.show(title, locations, cx));
                self.show_bottom(PanelId::from(self.references.entity_id()), window, cx);
            }
        }
    }

    /// Open the bottom dock on the tab `id`.
    pub fn show_bottom(&mut self, id: PanelId, window: &mut Window, cx: &mut Context<Self>) {
        self.dock.update(cx, |d, cx| {
            if !d.is_dock_open(DockPlacement::Bottom) {
                d.toggle_dock(DockPlacement::Bottom, window, cx);
            }
            d.select_panel(id, window, cx);
        });
    }

    /// The Problems tab, in front.
    pub fn show_problems(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.show_bottom(PanelId::from(self.problems.entity_id()), window, cx);
    }

    /// Start the Java server when the project shown holds Gradle builds.
    pub(super) fn ensure_project_server(&mut self, cx: &mut Context<Self>) {
        if self.side.read(cx).activity != crate::panels::Activity::Project {
            return;
        }
        let Some(root) = self.model.read(cx).project_root() else { return };
        if self.hub.read(cx).servers.contains_key(&root) || !self.hub.read(cx).enabled {
            return;
        }
        if crate::project_model::project_is_java(&root, cx) {
            self.hub.update(cx, |h, cx| h.ensure_server(&root, cx));
        }
    }

    /// Start the open project's Java engine again (Restart, when it was stopped or kept
    /// stopping); any engine when no project is open.
    pub fn restart_java(&mut self, cx: &mut Context<Self>) {
        let project = self.model.read(cx).project_root();
        let hub = self.hub.read(cx);
        let root = project.as_deref().and_then(|p| hub.engine_root(p)).or_else(|| {
            let mut stopped: Vec<_> =
                hub.servers.values().filter(|s| s.restartable()).map(|s| s.root.clone()).collect();
            stopped.sort();
            stopped.into_iter().next()
        });
        if let Some(root) = root {
            self.hub.update(cx, |h, cx| h.restart(&root, cx));
        }
    }

    /// Show a place a server pointed to: a file in its tab, or a library class file in a
    /// read only tab.
    pub fn open_location(
        &mut self,
        root: PathBuf,
        uri: Uri,
        at: Position,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // A jump: Back comes back to where the caret is now.
        self.note_jump(window, cx);
        if let Some(path) = snout_lang::uri::to_path(&uri) {
            self.open_file(path.clone(), None, false, window, cx);
            if let Some(editor) = self.editors(cx).into_iter().find(|e| e.read(cx).path == path) {
                editor.update(cx, |e, cx| e.go_to_lsp(at, window, cx));
            }
            return;
        }
        let open =
            self.editors(cx).into_iter().find(|e| e.read(cx).class_file.as_ref().is_some_and(|(u, _)| *u == uri));
        let editor = match open {
            Some(editor) => {
                self.dock.update(cx, |d, cx| d.select_panel(PanelId::from(editor.entity_id()), window, cx));
                editor.update(cx, |e, cx| e.go_to_lsp(at, window, cx));
                return;
            }
            None => {
                let editor = cx.new(|cx| EditorPanel::open(PathBuf::new(), window, cx));
                let loading = "// Loading the class from the Java server…\n".to_owned();
                editor.update(cx, |e, cx| e.show_class_file(uri.clone(), root.clone(), loading, window, cx));
                self.track_editor(&editor, window, cx);
                let view = panel_handle(editor.clone());
                self.dock.update(cx, |d, cx| d.add_panel_view(view, DockPlacement::Center, None, window, cx));
                self.dock.update(cx, |d, cx| d.select_panel(PanelId::from(editor.entity_id()), window, cx));
                self.set_active_editor(Some(&editor), cx);
                editor
            }
        };
        self.load_class_file(editor, root, uri, Some(at), window, cx);
    }

    /// Fill a class file tab from the server (waiting for it to be ready).
    pub(super) fn load_class_file(
        &mut self,
        editor: Entity<EditorPanel>,
        root: PathBuf,
        uri: Uri,
        at: Option<Position>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let hub = self.hub.clone();
        hub.update(cx, |h, cx| h.ensure_server(&root, cx));
        cx.spawn_in(window, async move |_, cx| {
            // A restored tab may wait for the server to start.
            for _ in 0..1200 {
                let ready = cx.update(|_, cx| hub.read(cx).client(&root).is_some()).unwrap_or(false);
                if ready {
                    break;
                }
                cx.background_executor().timer(std::time::Duration::from_millis(500)).await;
            }
            let Ok(call) = cx.update(|_, cx| hub.read(cx).class_file(&root, &uri)) else { return };
            let text = match call.await {
                Ok(t) if !t.is_empty() => t,
                Ok(_) => "// The Java server has no source or class for this.\n".to_owned(),
                Err(e) => format!("// The Java server could not show this class: {e}\n"),
            };
            let _ = cx.update(|window, cx| {
                editor.update(cx, |e, cx| {
                    e.show_class_file(uri, root, text, window, cx);
                    if let Some(at) = at {
                        e.go_to_lsp(at, window, cx);
                    }
                })
            });
        })
        .detach();
    }

    /// Apply a server's edit: to the tabs that show its files at once, to the other files on
    /// the host off the UI thread, in order. The task says false when a part of it could
    /// not be applied.
    pub fn apply_edit(&mut self, edit: WorkspaceEdit, window: &mut Window, cx: &mut Context<Self>) -> Task<bool> {
        enum HostStep {
            Edit(PathBuf, Vec<lsp_types::TextEdit>),
            Create(PathBuf),
            Rename(PathBuf, PathBuf),
            Delete(PathBuf),
        }
        let mut host_steps = Vec::new();
        // Tabs follow a rename at once; the rename on the host follows.
        let mut moved: Vec<(Entity<EditorPanel>, PathBuf)> = Vec::new();
        for step in edits::steps(edit) {
            match step {
                Step::Edit(path, list) => match self.editors(cx).into_iter().find(|e| e.read(cx).path == path) {
                    Some(editor) => editor.update(cx, |e, cx| e.apply_lsp_edits(&list, window, cx)),
                    None => host_steps.push(HostStep::Edit(path, list)),
                },
                Step::Create(path) => host_steps.push(HostStep::Create(path)),
                Step::Rename(from, to) => {
                    let named: Vec<Entity<EditorPanel>> =
                        self.editors(cx).into_iter().filter(|e| e.read(cx).path == from).collect();
                    for editor in named {
                        editor.update(cx, |e, cx| {
                            // The text stays as it is (unsaved edits included); the tab
                            // now saves to the new name.
                            e.path = to.clone();
                            cx.notify();
                        });
                        moved.push((editor, from.clone()));
                    }
                    host_steps.push(HostStep::Rename(from, to));
                }
                Step::Delete(path) => host_steps.push(HostStep::Delete(path)),
            }
        }
        let host = crate::host::host(cx);
        let work = cx.background_executor().spawn(async move {
            let (mut ok, mut on_disk, mut failed_renames) = (true, Vec::new(), Vec::new());
            for step in host_steps {
                match step {
                    HostStep::Edit(path, list) => match edits::edit_file(&*host, &path, &list) {
                        Ok(()) => on_disk.push(path),
                        Err(e) => {
                            ok = false;
                            eprintln!("[java] could not edit {}: {e}", path.display());
                        }
                    },
                    HostStep::Create(path) => {
                        if !host.exists(&path) {
                            if let Some(dir) = path.parent() {
                                let _ = host.create_dir_all(dir);
                            }
                            ok &= host.write(&path, b"").is_ok();
                            on_disk.push(path);
                        }
                    }
                    HostStep::Rename(from, to) => {
                        if host.rename(&from, &to).is_ok() {
                            on_disk.extend([from, to]);
                        } else {
                            ok = false;
                            failed_renames.push(to);
                        }
                    }
                    HostStep::Delete(path) => {
                        ok &= host.remove_file(&path).is_ok();
                        on_disk.push(path);
                    }
                }
            }
            (ok, on_disk, failed_renames)
        });
        cx.spawn(async move |this, cx| {
            let (ok, on_disk, failed) = work.await;
            let _ = this.update(cx, |this, cx| {
                // A rename the host refused: the tabs keep their old name.
                for (editor, from) in moved {
                    editor.update(cx, |e, cx| {
                        if failed.contains(&e.path) {
                            e.path = from;
                            cx.notify();
                        }
                    });
                }
                if !on_disk.is_empty() {
                    this.hub.read(cx).files_changed(&on_disk);
                }
            });
            ok
        })
    }

    /// ⌘T, or ⇧⌘O in an editor (`file`): the symbol box.
    pub fn open_symbols(&mut self, file: bool, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.active_editor(window, cx);
        let link = editor.as_ref().and_then(|e| e.read(cx).lang.clone());
        let root = link.as_ref().map(|l| l.root.clone()).or_else(|| self.project_question_root(cx));
        let Some(root) = root.filter(|r| (file && link.is_some()) || self.hub.read(cx).answers_project(r)) else {
            self.say_no_symbols(false, cx);
            return;
        };
        let hub = self.hub.clone();
        let source: crate::search::SymbolSource = if file {
            let Some(link) = link else { return };
            let text = editor.map(|e| e.read(cx).state.read(cx).text().clone());
            Rc::new(move |query: String, cx: &mut App| {
                let Some(text) = &text else { return Task::ready(Vec::new()) };
                let params = json!({ "textDocument": { "uri": link.uri.as_str() } });
                let call = link.ask(text, "textDocument/documentSymbol", params, cx);
                let (root, uri) = (link.root.clone(), link.uri.clone());
                cx.background_executor().spawn(async move {
                    let v = call.await.unwrap_or_default();
                    filter_symbols(file_symbols(&v, &root, &uri), &query)
                })
            })
        } else {
            symbols_of(hub, root)
        };
        let model = self.model.clone();
        let view = cx.new(|cx| SearchView::new(model, PathBuf::new(), Mode::Symbols, window, cx));
        view.update(cx, |v, cx| v.set_symbols(source, cx));
        cx.subscribe_in(&view, window, move |this, _, e: &SearchEvent, window, cx| {
            this.search = None;
            match e {
                SearchEvent::OpenLocation(root, uri, at) => {
                    this.open_location(root.clone(), uri.clone(), *at, window, cx);
                }
                _ => window.focus(&this.focus, cx),
            }
            cx.notify();
        })
        .detach();
        let v = view.clone();
        cx.defer_in(window, move |_, window, cx| v.update(cx, |v, cx| v.focus_input(window, cx)));
        self.search = Some(view);
        cx.notify();
    }

    /// ⌘F12: the file's symbols as a tree in a box over the editor, the one the caret is in
    /// picked; typing filters them, ↩ goes to one.
    pub fn open_file_structure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor(window, cx) else { return };
        let Some(link) = editor.read(cx).lang.clone().filter(|l| !l.config) else {
            self.model.update(cx, |m, cx| {
                m.message = ts!("lang-file-structure-shows-the-symbols-of-a-java").into();
                cx.notify();
            });
            return;
        };
        let (rope, caret) = {
            let s = editor.read(cx).state.read(cx);
            (s.text().clone(), s.cursor())
        };
        let at = crate::lang::text::to_lsp(&rope, caret);
        let source: crate::search::SymbolSource = Rc::new(move |query: String, cx: &mut App| {
            use crate::lang::symbols;
            let params = json!({ "textDocument": { "uri": link.uri.as_str() } });
            let call = link.ask(&rope, "textDocument/documentSymbol", params, cx);
            let (root, uri, text) = (link.root.clone(), link.uri.clone(), rope.to_string());
            cx.background_executor().spawn(async move {
                let v = call.await.unwrap_or_default();
                let tree = symbols::parse(&v, &text);
                let current = symbols::path_at(&tree, at);
                let pattern = snout_find::Pattern::new(&query);
                symbols::rows(&tree, &query, symbols::Sort::Position, &|_| false)
                    .into_iter()
                    .map(|r| Item {
                        marks: pattern.match_name(&r.symbol.name).map(|m| m.indices).unwrap_or_default(),
                        path: r.symbol.name.clone(),
                        detail: Some(r.symbol.detail.trim().to_owned()).filter(|d| !d.is_empty()),
                        target: Some((root.clone(), uri.clone(), r.symbol.selection.start)),
                        symbol: Some((r.symbol.kind, Some(r.symbol.visibility))),
                        depth: r.depth,
                        current: current.as_ref() == Some(&r.path),
                        ..Default::default()
                    })
                    .collect()
            })
        });
        let model = self.model.clone();
        let view = cx.new(|cx| SearchView::new(model, PathBuf::new(), Mode::Structure, window, cx));
        view.update(cx, |v, cx| v.set_symbols(source, cx));
        cx.subscribe_in(&view, window, move |this, _, e: &SearchEvent, window, cx| {
            this.search = None;
            match e {
                SearchEvent::OpenLocation(root, uri, at) => {
                    this.open_location(root.clone(), uri.clone(), *at, window, cx);
                }
                _ => window.focus(&this.focus, cx),
            }
            cx.notify();
        })
        .detach();
        let v = view.clone();
        cx.defer_in(window, move |_, window, cx| v.update(cx, |v, cx| v.focus_input(window, cx)));
        self.search = Some(view);
        cx.notify();
    }

    /// ⌥⌘O: Go to Class, over the project's classes, its libraries' and the JDK's.
    pub fn open_classes(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let editor = self.active_editor(window, cx);
        let root = editor
            .and_then(|e| e.read(cx).lang.as_ref().map(|l| l.root.clone()))
            .or_else(|| self.project_question_root(cx));
        let Some(root) = root.filter(|r| self.hub.read(cx).answers_project(r)) else {
            self.say_no_symbols(true, cx);
            return;
        };
        let source = crate::lang::classes::source(self.hub.clone(), root);
        let model = self.model.clone();
        let view = cx.new(|cx| SearchView::new(model, PathBuf::new(), Mode::Classes, window, cx));
        view.update(cx, |v, cx| v.set_symbols(source, cx));
        cx.subscribe_in(&view, window, move |this, _, e: &SearchEvent, window, cx| {
            this.search = None;
            match e {
                SearchEvent::OpenLocation(root, uri, at) => {
                    this.open_location(root.clone(), uri.clone(), *at, window, cx);
                }
                _ => window.focus(&this.focus, cx),
            }
            cx.notify();
        })
        .detach();
        let v = view.clone();
        cx.defer_in(window, move |_, window, cx| v.update(cx, |v, cx| v.focus_input(window, cx)));
        self.search = Some(view);
        cx.notify();
    }

    /// ⌃H and ⌃⌥H: the type hierarchy or the call hierarchy of the symbol at the caret, in
    /// the Hierarchy window.
    pub fn show_hierarchy(&mut self, mode: crate::lang::hierarchy::Mode, window: &mut Window, cx: &mut Context<Self>) {
        let Some(editor) = self.active_editor(window, cx) else { return };
        let Some(link) = editor.read(cx).lang.clone().filter(|l| !l.config) else {
            self.model.update(cx, |m, cx| {
                m.message = ts!("lang-hierarchies-come-from-the-java-engine-in-a").into();
                cx.notify();
            });
            return;
        };
        let (rope, caret) = {
            let s = editor.read(cx).state.read(cx);
            (s.text().clone(), s.cursor())
        };
        self.hierarchy.update(cx, |h, cx| h.start(mode, &link, &rope, caret, cx));
        self.show_tool(super::Tool::Hierarchy, window, cx);
    }

    /// The workspace's symbols, from the servers of the open project, if one runs.
    pub fn workspace_symbols(&self, cx: &App) -> Option<crate::search::SymbolSource> {
        let root = self.project_question_root(cx).filter(|r| self.hub.read(cx).answers_project(r))?;
        Some(symbols_of(self.hub.clone(), root))
    }

    /// Where a question about the whole project goes: its Java engine's build, else the
    /// project's folder (its TypeScript servers answer).
    fn project_question_root(&self, cx: &App) -> Option<PathBuf> {
        let repo = self.model.read(cx).project_root()?;
        Some(self.hub.read(cx).engine_root(&repo).unwrap_or(repo))
    }

    /// No server can find classes or symbols yet: say which one would.
    fn say_no_symbols(&mut self, classes: bool, cx: &mut Context<Self>) {
        let java = self.model.read(cx).project_root().is_some_and(|r| crate::project_model::project_is_java(&r, cx));
        let message = match (java, classes) {
            (true, true) => ts!("lang-classes-come-from-the-java-engine-which-starts"),
            (true, false) => ts!("lang-symbols-come-from-the-java-server-which-starts"),
            (false, _) => ts!("lang-symbols-come-from-the-typescript-server"),
        };
        self.model.update(cx, |m, cx| {
            m.message = message.into();
            cx.notify();
        });
    }

    /// Use Another JDK… on the JDK bar: Project Settings on its SDKs, to add an installed JDK
    /// or download JDK `major` from the vendor of one's choice.
    pub fn choose_jdk(&mut self, major: u32, window: &mut Window, cx: &mut Context<Self>) {
        self.open_project_settings_at(crate::structure::Page::Sdks, window, cx);
        if let Some(view) = &self.project_structure {
            view.update(cx, |v, cx| v.open_jdk_picker(Some(major), cx));
        }
    }

    /// The bar offering a JDK when the build needs one this Mac lacks.
    pub(super) fn jdk_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prompt = self.hub.read(cx).jdk_prompt.clone()?;
        let p = palette(cx);
        let text = match (&prompt.progress, &prompt.error) {
            (Some(progress), _) => match progress.percent() {
                Some(pct) => t!("lang-downloading-jdk", major = (prompt.major).to_string(), pct = pct.to_string()),
                None => t!("lang-downloading-jdk-2", major = (prompt.major).to_string()),
            },
            (None, Some(error)) => {
                t!("lang-jdk-could-not-be-downloaded", major = (prompt.major).to_string(), error = error.to_string())
            }
            (None, None) => {
                let major = prompt.major.to_string();
                let list = prompt.installed.iter().map(u32::to_string).collect::<Vec<_>>().join(", ");
                match (prompt.installed.last(), prompt.gradle_max) {
                    (Some(newest), Some(max)) if *newest > max => {
                        t!("lang-jdk-installed-too-new", major = major, installed = list, max = max.to_string())
                    }
                    (Some(_), _) => t!("lang-jdk-installed-too-old", major = major, installed = list),
                    (None, _) => t!("lang-this-project-needs-jdk-download-it", major = major),
                }
            }
        };
        let busy = prompt.progress.is_some();
        let major = prompt.major;
        let hub = self.hub.clone();
        let hub2 = self.hub.clone();
        Some(
            div()
                .id("jdk-bar")
                .debug_selector(|| "jdk-bar".into())
                .flex_none()
                .mx(px(6.))
                .mt(px(6.))
                .px(px(10.))
                .py(px(5.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .bg(p.wash(p.accent))
                .border_1()
                .border_color(mix(p.accent, 0.4, p.panel))
                .text_size(px(12.5))
                .map(|d| {
                    if prompt.error.is_some() {
                        d.child(crate::components::icon(crate::components::IconName::TriangleAlert, 14., p.warn))
                    } else {
                        // The cup of Java, the download on its way to it.
                        d.child(crate::art::drawing_on(snout_core::art::spots::jdk(), 48., 32., p.wash(p.accent)))
                    }
                })
                .child(div().flex_1().min_w_0().child(crate::look::text(text)))
                .when_some(prompt.progress.as_ref().and_then(|pr| pr.percent()), |d, pct| {
                    d.child(
                        div()
                            .flex_none()
                            .w(px(160.))
                            .h(px(4.))
                            .rounded(px(2.))
                            .bg(p.border)
                            .child(div().h_full().rounded(px(2.)).bg(p.accent).w(px(160. * pct as f32 / 100.))),
                    )
                })
                .when(!busy, |d| {
                    let label = if prompt.error.is_some() { ts!("console-try-again") } else { ts!("updates-download") };
                    d.child(
                        look::small_button("jdk-download", crate::components::IconName::Download, label, &p)
                            .debug_selector(|| "jdk-download".into())
                            .on_click(move |_, _, cx| hub.update(cx, |h, cx| h.download_jdk(cx))),
                    )
                    .child(
                        look::small_button(
                            "jdk-choose",
                            crate::components::IconName::FolderOpen,
                            ts!("lang-use-another-jdk"),
                            &p,
                        )
                        .debug_selector(|| "jdk-choose".into())
                        .on_click(cx.listener(move |this, _, window, cx| this.choose_jdk(major, window, cx))),
                    )
                    .child(
                        look::small_button("jdk-dismiss", crate::components::CLOSE_ICON, ts!("lang-not-now"), &p)
                            .debug_selector(|| "jdk-dismiss".into())
                            .on_click(move |_, _, cx| hub2.update(cx, |h, cx| h.dismiss_jdk(cx))),
                    )
                })
                .into_any_element(),
        )
    }

    /// The bar offering to download the Node a TypeScript project needs, while it downloads,
    /// and when the download failed.
    pub(super) fn node_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let prompt = self.hub.read(cx).node_prompt.clone().filter(|p| !p.dismissed)?;
        let p = palette(cx);
        let text = match (&prompt.progress, &prompt.error) {
            (Some(progress), _) => match progress.percent() {
                Some(pct) => t!("lang-downloading-node", prompt = (prompt.label).to_string(), pct = pct.to_string()),
                None => t!("lang-downloading-node-2", prompt = (prompt.label).to_string()),
            },
            (None, Some(error)) => {
                t!("lang-node-could-not-be-downloaded", prompt = (prompt.label).to_string(), error = error.to_string())
            }
            (None, None) => t!("lang-this-project-needs-node-which-is-not-on", prompt = (prompt.label).to_string()),
        };
        let busy = prompt.progress.is_some();
        let hub = self.hub.clone();
        let hub2 = self.hub.clone();
        Some(
            div()
                .id("node-bar")
                .debug_selector(|| "node-bar".into())
                .flex_none()
                .mx(px(6.))
                .mt(px(6.))
                .px(px(10.))
                .py(px(5.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .bg(p.wash(p.accent))
                .border_1()
                .border_color(mix(p.accent, 0.4, p.panel))
                .text_size(px(12.5))
                .map(|d| {
                    if prompt.error.is_some() {
                        d.child(crate::components::icon(crate::components::IconName::TriangleAlert, 14., p.warn))
                    } else {
                        d.child(crate::art::drawing_on(snout_core::art::spots::terminal(), 48., 32., p.wash(p.accent)))
                    }
                })
                .child(div().flex_1().min_w_0().child(crate::look::text(text)))
                .when(busy, |d| {
                    use gpui_component::Sizable as _;
                    d.child(gpui_component::spinner::Spinner::new().xsmall())
                })
                .when(!busy, |d| {
                    let label = if prompt.error.is_some() { ts!("console-try-again") } else { ts!("updates-download") };
                    d.child(
                        look::small_button("node-download", crate::components::IconName::Download, label, &p)
                            .debug_selector(|| "node-download".into())
                            .on_click(move |_, _, cx| hub.update(cx, |h, cx| h.download_node(cx))),
                    )
                    .child(
                        look::small_button("node-dismiss", crate::components::CLOSE_ICON, ts!("lang-not-now"), &p)
                            .debug_selector(|| "node-dismiss".into())
                            .on_click(move |_, _, cx| hub2.update(cx, |h, cx| h.dismiss_node(cx))),
                    )
                })
                .into_any_element(),
        )
    }

    /// The bar saying what the Playwright project still needs before its tests run (its
    /// packages, its browsers), offering to install it.
    pub(super) fn playwright_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        use crate::playwright::setup::Need;
        use crate::project_kind::Kind;
        let setup = self.pw_setup.read(cx);
        if setup.done && setup.need.is_none() {
            let p = palette(cx);
            let close = self.pw_setup.clone();
            return Some(
                setup_bar(ts!("pwsetup-packages-installed").to_owned(), &p)
                    .child(
                        look::small_button("playwright-done", crate::components::CLOSE_ICON, ts!("dialogs-close"), &p)
                            .debug_selector(|| "playwright-done".into())
                            .on_click(move |_, _, cx| close.update(cx, |s, cx| s.dismiss(cx))),
                    )
                    .into_any_element(),
            );
        }
        let need = setup.shown()?.clone();
        // A front end in a folder of a project that is not a Node package (a Java build's)
        // says nothing until one of its files is open, a run of it did not start, or an
        // install of it runs or failed.
        if setup.quiet
            && setup.installing.is_none()
            && setup.error.is_none()
            && let Some(dir) = need.dir()
            && setup.asked.as_deref() != Some(dir)
            && !self.editors(cx).iter().any(|e| e.read(cx).path.starts_with(dir))
        {
            return None;
        }
        // A package's folder, as the project has it (`apps/web`).
        let root = setup.root.clone().unwrap_or_default();
        let folder =
            |dir: &std::path::Path| dir.strip_prefix(&root).unwrap_or(dir).to_string_lossy().replace('\\', "/");
        let (installing, error) = (setup.installing.is_some(), setup.error.clone());
        let p = palette(cx);
        let (text, button) = match (&need, installing) {
            (Need::Packages { dir: Some(dir), .. }, true) => {
                (t!("lang-installing-the-packages-of-the-build-window-shows", dir = (folder(dir)).to_string()), None)
            }
            (Need::Packages { .. }, true) => {
                (ts!("lang-installing-the-projects-packages-the-build-window-shows").to_owned(), None)
            }
            (Need::Browsers { .. }, true) => {
                (ts!("lang-installing-playwrights-browsers-the-build-window-shows-h").to_owned(), None)
            }
            (Need::CypressApp { .. }, true) => {
                (ts!("lang-installing-the-cypress-app-the-build-window-shows").to_owned(), None)
            }
            (Need::CypressApp { version, .. }, false) => (
                t!("lang-cypress-app-not-downloaded", version = version.to_string()),
                Some(crate::cypress::Fix::InstallBinary.label()),
            ),
            (Need::Packages { manager, dir }, false) => (
                match dir {
                    Some(dir) => t!("lang-the-packages-of-are-not-installed-so-it", dir = (folder(dir)).to_string()),
                    None => match setup.kind {
                        Kind::Playwright => ts!("lang-this-playwright-projects-packages-are-not-installed-so"),
                        Kind::Node { playwright: true } => {
                            ts!("lang-this-projects-packages-are-not-installed-nor-playwright")
                        }
                        Kind::Java { playwright: true } => {
                            ts!("lang-this-projects-playwright-packages-are-not-installed")
                        }
                        _ => ts!("lang-this-projects-packages-are-not-installed-so-it"),
                    }
                    .to_owned(),
                },
                Some(t!(
                    "lang-install-packages",
                    command = format!("{} {}", manager.name(), if setup.ci { "ci" } else { "install" })
                )),
            ),
            (Need::Browsers { version, missing }, false) => (
                t!(
                    "lang-playwright-needs-browsers-that-are-not-downloaded",
                    version = version.to_string(),
                    join = (missing.join(", ")).to_string()
                ),
                Some(ts!("lang-install-browsers").to_owned()),
            ),
        };
        let text = match error {
            Some(e) if !installing => format!("{text} {e}"),
            _ => text,
        };
        let (install, dismiss) = (self.pw_setup.clone(), self.pw_setup.clone());
        Some(
            setup_bar(text, &p)
                .when(installing, |d| {
                    use gpui_component::Sizable as _;
                    d.child(gpui_component::spinner::Spinner::new().xsmall())
                })
                .when_some(button, |d, label| {
                    d.child(
                        look::small_button("playwright-install", crate::components::IconName::Download, &label, &p)
                            .debug_selector(|| "playwright-install".into())
                            .on_click(move |_, _, cx| install.update(cx, |s, cx| s.install(cx))),
                    )
                    .child(
                        look::small_button(
                            "playwright-dismiss",
                            crate::components::CLOSE_ICON,
                            ts!("lang-not-now"),
                            &p,
                        )
                        .debug_selector(|| "playwright-dismiss".into())
                        .on_click(move |_, _, cx| dismiss.update(cx, |s, cx| s.dismiss(cx))),
                    )
                })
                .into_any_element(),
        )
    }

    /// The bar saying the build files (Gradle scripts, POMs) changed since the model was read,
    /// offering to sync.
    pub(super) fn gradle_bar(&self, cx: &mut Context<Self>) -> Option<AnyElement> {
        let store = crate::project_model::store(cx)?;
        let s = store.read(cx);
        let label = s.current.as_ref().map(|m| m.scripts_label()).unwrap_or(ts!("model-gradle-scripts"));
        let text = match (&s.sync_error, s.scripts_changed) {
            (_, true) if label == ts!("model-maven-files") => ts!("lang-pom-changed").to_owned(),
            (_, true) if label == ts!("model-build-files") => ts!("lang-build-files-changed").to_owned(),
            (_, true) => ts!("lang-gradle-files-changed").to_owned(),
            (Some(e), false) if s.current.is_some() => t!("lang-the-sync-failed", e = e.to_string()),
            _ => return None,
        };
        let maven = label == ts!("model-maven-files");
        let changed = s.scripts_changed;
        let p = palette(cx);
        let (sync, dismiss) = (store.clone(), store.clone());
        Some(
            div()
                .id("gradle-bar")
                .debug_selector(|| "gradle-bar".into())
                .flex_none()
                .mx(px(6.))
                .mt(px(6.))
                .px(px(10.))
                .py(px(5.))
                .flex()
                .items_center()
                .gap(px(8.))
                .rounded(px(8.))
                .bg(p.wash(p.accent))
                .border_1()
                .border_color(mix(p.accent, 0.4, p.panel))
                .text_size(px(12.5))
                .when(!changed, |d| d.bg(p.wash(p.warn)).border_color(mix(p.warn, 0.4, p.panel)))
                .child(crate::components::icon(
                    if changed {
                        crate::components::IconName::RefreshCw
                    } else {
                        crate::components::IconName::TriangleAlert
                    },
                    14.,
                    if changed { p.accent } else { p.warn },
                ))
                .child(div().flex_1().min_w_0().child(crate::look::text(text)))
                .child(
                    look::small_button(
                        "gradle-sync",
                        crate::components::IconName::RefreshCw,
                        match (changed, maven) {
                            (true, true) => ts!("lang-reload"),
                            (true, false) => ts!("lang-sync"),
                            _ => ts!("console-try-again"),
                        },
                        &p,
                    )
                    .debug_selector(|| "gradle-sync".into())
                    .on_click(move |_, _, cx| sync.update(cx, |s, cx| s.sync(cx))),
                )
                .child(
                    look::small_button("gradle-dismiss", crate::components::CLOSE_ICON, ts!("lang-not-now"), &p)
                        .debug_selector(|| "gradle-dismiss".into())
                        .on_click(move |_, _, cx| {
                            dismiss.update(cx, |s, cx| {
                                s.sync_error = None;
                                s.dismiss_changes(cx);
                            })
                        }),
                )
                .into_any_element(),
        )
    }

    /// Open a library's class read only, as going to its definition does: the Java engine
    /// finds it by name and hands back its class file.
    pub fn open_library_class(&mut self, package: String, class: String, window: &mut Window, cx: &mut Context<Self>) {
        let project = self.model.read(cx).project_root();
        let hub = self.hub.read(cx);
        let root = project.as_ref().and_then(|project| hub.engine_root(project));
        let Some(root) = root.filter(|r| hub.client(r).is_some()) else {
            self.model.update(cx, |m, cx| {
                m.message = ts!("lang-library-classes-open-once-the-java-engine-is").into();
                cx.notify();
            });
            return;
        };
        let call = hub.request(&root, "workspace/symbol", json!({ "query": class }));
        let qualified = if package.is_empty() { class.clone() } else { format!("{package}.{class}") };
        cx.spawn_in(window, async move |this, cx| {
            let answer = call.await.unwrap_or_default();
            let list: Vec<lsp_types::SymbolInformation> = serde_json::from_value(answer).unwrap_or_default();
            let hit = list
                .into_iter()
                .find(|s| s.name == class && s.container_name.as_deref().unwrap_or_default() == package);
            let _ = this.update_in(cx, |this, window, cx| match hit {
                Some(s) => this.open_location(root, s.location.uri, s.location.range.start, window, cx),
                None => this.model.update(cx, |m, cx| {
                    m.message = t!("lang-the-java-engine-does-not-know", qualified = qualified.to_string());
                    cx.notify();
                }),
            });
        })
        .detach();
    }
}

/// The rows for `workspace/symbol`'s answer.
fn workspace_symbols(v: &Value, root: &Path) -> Vec<Item> {
    let list: Vec<lsp_types::SymbolInformation> = serde_json::from_value(v.clone()).unwrap_or_default();
    list.into_iter()
        .take(crate::search::LIMIT)
        .map(|s| {
            let file = match snout_lang::uri::to_path(&s.location.uri) {
                Some(p) => {
                    p.strip_prefix(root).map(|r| r.display().to_string()).unwrap_or_else(|_| p.display().to_string())
                }
                None => s.container_name.clone().unwrap_or_default(),
            };
            let container = s.container_name.clone().unwrap_or_default();
            Item {
                path: s.name.clone(),
                detail: Some(if container.is_empty() { file } else { format!("{container}  {file}") }),
                target: Some((root.to_owned(), s.location.uri, s.location.range.start)),
                ..Default::default()
            }
        })
        .collect()
}

/// The rows for `textDocument/documentSymbol`'s answer, nested names flattened.
fn file_symbols(v: &Value, root: &Path, uri: &Uri) -> Vec<Item> {
    fn walk(list: &[lsp_types::DocumentSymbol], parent: &str, root: &Path, uri: &Uri, out: &mut Vec<Item>) {
        for s in list {
            out.push(Item {
                path: s.name.clone(),
                detail: Some(if parent.is_empty() {
                    format!("{}", s.selection_range.start.line + 1)
                } else {
                    format!("{parent}  {}", s.selection_range.start.line + 1)
                }),
                target: Some((root.to_owned(), uri.clone(), s.selection_range.start)),
                ..Default::default()
            });
            if let Some(children) = &s.children {
                let name = if parent.is_empty() { s.name.clone() } else { format!("{parent}.{}", s.name) };
                walk(children, &name, root, uri, out);
            }
        }
    }
    let mut out = Vec::new();
    if let Ok(nested) = serde_json::from_value::<Vec<lsp_types::DocumentSymbol>>(v.clone()) {
        walk(&nested, "", root, uri, &mut out);
    } else if let Ok(flat) = serde_json::from_value::<Vec<lsp_types::SymbolInformation>>(v.clone()) {
        out = flat
            .into_iter()
            .map(|s| Item {
                path: s.name,
                detail: s.container_name,
                target: Some((root.to_owned(), s.location.uri, s.location.range.start)),
                ..Default::default()
            })
            .collect();
    }
    out
}

/// The symbols whose name matches `query`, best first (all, in order, when empty).
fn filter_symbols(items: Vec<Item>, query: &str) -> Vec<Item> {
    crate::search::rank_items(items, query, |_| 0)
}

/// The symbols of the build at `root` that match a query, from its server.
fn symbols_of(hub: Entity<crate::lang::LangHub>, root: PathBuf) -> crate::search::SymbolSource {
    Rc::new(move |query: String, cx: &mut App| {
        if query.trim().is_empty() {
            return Task::ready(Vec::new());
        }
        let params = json!({ "query": query });
        let calls = hub.read(cx).project_requests(&root, "workspace/symbol", &params);
        let root = root.clone();
        cx.background_executor().spawn(async move {
            let mut v = serde_json::Value::Null;
            // The engine's symbols, then the Scala ones and the TypeScript ones.
            for call in calls {
                if let Ok(serde_json::Value::Array(more)) = call.await {
                    match &mut v {
                        serde_json::Value::Array(all) => all.extend(more),
                        _ => v = serde_json::Value::Array(more),
                    }
                }
            }
            // Ranked as every search is, the project's own before the libraries'.
            let own = |it: &Item| {
                it.target.as_ref().is_some_and(|(_, uri, _)| snout_lang::uri::to_path(uri).is_some()) as u32
            };
            crate::search::rank_items(workspace_symbols(&v, &root), &query, own)
        })
    })
}

/// The frame of the bar offering what a Playwright or Cypress project lacks, saying `text`.
fn setup_bar(text: String, p: &crate::theme::Palette) -> gpui::Stateful<gpui::Div> {
    div()
        .id("playwright-bar")
        .debug_selector(|| "playwright-bar".into())
        .flex_none()
        .mx(px(6.))
        .mt(px(6.))
        .px(px(10.))
        .py(px(5.))
        .flex()
        .items_center()
        .gap(px(8.))
        .rounded(px(8.))
        .bg(p.wash(p.accent))
        .border_1()
        .border_color(mix(p.accent, 0.4, p.panel))
        .text_size(px(12.5))
        .child(crate::art::drawing_on(snout_core::art::spots::no_tests(), 48., 32., p.wash(p.accent)))
        .child(div().flex_1().min_w_0().child(crate::look::label(text)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn flattens_document_symbols_with_their_parents() {
        let v = json!([{ "name": "App", "kind": 5,
            "range": { "start": { "line": 0, "character": 0 }, "end": { "line": 9, "character": 1 } },
            "selectionRange": { "start": { "line": 0, "character": 13 }, "end": { "line": 0, "character": 16 } },
            "children": [{ "name": "main(String[])", "kind": 6,
                "range": { "start": { "line": 2, "character": 4 }, "end": { "line": 4, "character": 5 } },
                "selectionRange": { "start": { "line": 2, "character": 23 }, "end": { "line": 2, "character": 27 } } }] }]);
        let uri = snout_lang::uri::from_path(Path::new("/w/App.java"));
        let items = file_symbols(&v, Path::new("/w"), &uri);
        let names: Vec<&str> = items.iter().map(|i| i.path.as_str()).collect();
        assert_eq!(names, ["App", "main(String[])"]);
        assert_eq!(items[1].detail.as_deref(), Some("App  3"));
        assert_eq!(filter_symbols(items, "main")[0].path, "main(String[])");
    }
}
