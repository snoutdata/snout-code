//! The Git view's Commit tab, beside Repositories: the repository's changed files in a
//! tree, each with a checkbox. Changes start checked, unversioned files unchecked. While the
//! tab is in front, the Commit pane commits the checked files alone, as they are on disk,
//! whatever else is staged. A click on a file shows its diff in Changes, as in Files.

use std::collections::{BTreeMap, HashSet};

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, ClickEvent, Context, Entity, FocusHandle, InteractiveElement as _, IntoElement,
    ParentElement as _, Render, SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px,
};
use gpui_component::menu::{ContextMenuExt as _, PopupMenuItem};
use gpui_component::scroll::ScrollableElement as _;
use gpui_component::tooltip::Tooltip;
use snout_core::FileEntry;

use crate::components::{IconName, RowState, menu_icon};
use crate::files::GitMark;
use crate::look;
use crate::model::{Action, Model};
use crate::theme::{Palette, mix, palette};

const INDENT: f32 = 16.0;

/// The two groups of the tree: the changes Git tracks, and the files it does not know yet.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Group {
    Changes,
    Unversioned,
}

impl Group {
    fn key(self) -> &'static str {
        match self {
            Group::Changes => "changes",
            Group::Unversioned => "unversioned",
        }
    }

    fn of(f: &FileEntry) -> Self {
        if f.is_untracked() { Group::Unversioned } else { Group::Changes }
    }
}

/// How much of a group or a folder is checked.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Ticked {
    All,
    Some,
    None,
}

impl Ticked {
    fn of(checked: usize, total: usize) -> Self {
        match checked {
            0 => Ticked::None,
            n if n == total => Ticked::All,
            _ => Ticked::Some,
        }
    }
}

pub struct CommitTab {
    model: Entity<Model>,
    /// Groups and folders folded, by key.
    folded: HashSet<String>,
    focus: FocusHandle,
}

impl CommitTab {
    pub fn new(model: Entity<Model>, cx: &mut Context<Self>) -> Self {
        cx.observe(&model, |_, _, cx| cx.notify()).detach();
        Self { model, folded: HashSet::new(), focus: cx.focus_handle() }
    }

    /// The shown repository's root and its changed files.
    fn files(&self, cx: &App) -> Option<(std::path::PathBuf, Vec<FileEntry>)> {
        let m = self.model.read(cx);
        Some((m.repo.as_ref()?.root().to_owned(), m.status.files.clone()))
    }

    /// The checked files, of those the shown repository has changed.
    pub fn checked(&self, cx: &App) -> Vec<FileEntry> {
        self.model.read(cx).checked_entries()
    }

    fn set_checked(&mut self, files: &[FileEntry], on: bool, cx: &mut Context<Self>) {
        self.model.update(cx, |m, cx| {
            m.set_checked(files, on);
            cx.notify();
        });
    }

    fn toggle_fold(&mut self, key: String, cx: &mut Context<Self>) {
        if !self.folded.remove(&key) {
            self.folded.insert(key);
        }
        cx.notify();
    }
}

/// A checkbox that can be partly ticked (a folder with some of its files checked).
fn tick_box(id: impl Into<gpui::ElementId>, state: Ticked, p: &Palette) -> gpui::Stateful<gpui::Div> {
    let ink = p.fg;
    div()
        .id(id)
        .flex_none()
        .size(px(14.))
        .rounded(px(3.))
        .bg(p.button)
        .border_1()
        .border_color(mix(p.fg, 0.08, p.button))
        .cursor_pointer()
        .flex()
        .items_center()
        .justify_center()
        .when(state == Ticked::Some, |d| d.child(div().w(px(7.)).h(px(1.6)).rounded(px(1.)).bg(ink)))
        .when(state == Ticked::All, |d| {
            d.child(
                gpui::canvas(
                    |_, _, _| {},
                    move |b, _, window, _| {
                        let o = b.origin;
                        let mut path = gpui::PathBuilder::stroke(px(1.6));
                        path.move_to(gpui::point(o.x + px(1.5), o.y + px(5.5)));
                        path.line_to(gpui::point(o.x + px(4.5), o.y + px(8.5)));
                        path.line_to(gpui::point(o.x + px(9.), o.y + px(2.)));
                        if let Ok(path) = path.build() {
                            window.paint_path(path, ink);
                        }
                    },
                )
                .size_full(),
            )
        })
}

/// A folder path cut to its last names, behind an ellipsis, when it runs past `max` chars:
/// `src/main/java/com/example/shop/service` is `…/shop/service`.
fn short_dir(dir: &str, max: usize) -> String {
    if dir.chars().count() <= max {
        return dir.to_owned();
    }
    let mut kept: Vec<&str> = Vec::new();
    let mut len = 0;
    for part in dir.rsplit('/') {
        let more = part.chars().count() + 1;
        if !kept.is_empty() && len + more > max {
            break;
        }
        kept.push(part);
        len += more;
    }
    kept.reverse();
    format!("…/{}", kept.join("/"))
}

/// The changed files of a group by folder, in order: the folder (`""` for the root), and
/// its files by name.
fn by_folder(files: &[FileEntry]) -> BTreeMap<String, Vec<FileEntry>> {
    let mut out: BTreeMap<String, Vec<FileEntry>> = BTreeMap::new();
    for f in files {
        out.entry(f.directory().to_owned()).or_default().push(f.clone());
    }
    for files in out.values_mut() {
        files.sort_by_key(|f| f.file_name().to_lowercase());
    }
    out
}

impl CommitTab {
    /// The row of a group or a folder: its chevron, checkbox, glyph, name and count.
    #[allow(clippy::too_many_arguments)]
    fn branch_row(
        &self,
        key: String,
        label: String,
        count: usize,
        depth: usize,
        files: Vec<FileEntry>,
        folder: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let open = !self.folded.contains(&key);
        let m = self.model.read(cx);
        let checked = files.iter().filter(|f| m.is_checked(f)).count();
        let state = Ticked::of(checked, files.len());
        // A folder's count is a bare number, for room; a group's says files.
        let words = if folder { count.to_string() } else { t!("commit-files", count = count) };
        let fold = key.clone();
        crate::components::tree_row(SharedString::from(format!("commit:{key}")), RowState::new(false, false), &p)
            .debug_selector({
                let key = key.clone();
                move || format!("commit-row:{key}")
            })
            .pl(px(4. + depth as f32 * INDENT))
            .gap(px(6.))
            .cursor_pointer()
            .on_click(cx.listener(move |this, _, _, cx| this.toggle_fold(fold.clone(), cx)))
            .child(div().w(px(12.)).flex_none().child(look::chevron(open, p.fg_dim)))
            .child(
                tick_box(SharedString::from(format!("commit-check:{key}")), state, &p)
                    .debug_selector({
                        let key = key.clone();
                        move || format!("commit-check:{key}")
                    })
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        cx.stop_propagation();
                        this.set_checked(&files, state != Ticked::All, cx);
                    })),
            )
            .when(folder, |d| d.child(crate::art::glyph(snout_core::art::Glyph::Folder, 15., p.fg_dim)))
            .child(
                div()
                    .id(SharedString::from(format!("commit-label:{key}")))
                    .min_w_0()
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .when(!folder, |d| d.font_weight(gpui::FontWeight::SEMIBOLD))
                    // A long folder keeps its last names, which tell folders apart.
                    .when(folder, |d| {
                        let full: SharedString = label.clone().into();
                        d.tooltip(move |w, cx| Tooltip::new(full.clone()).build(w, cx))
                    })
                    .child(if folder { short_dir(&label, 16) } else { label }),
            )
            .child(div().flex_none().text_color(p.fg_dim).child(words))
            .into_any_element()
    }

    fn file_row(
        &self,
        root: &std::path::Path,
        f: &FileEntry,
        depth: usize,
        focused: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let p = palette(cx);
        let path = f.path.clone();
        let full = root.join(&f.path);
        let m = self.model.read(cx);
        let on = m.is_checked(f);
        let gone = f.worktree == Some(snout_core::Change::Deleted) || f.index == Some(snout_core::Change::Deleted);
        let ink = if gone { p.fg_dim } else { GitMark::of(f).color(&p) };
        let selected = m.selected.contains(&f.path);
        let entry = f.clone();
        let (open, pick) = (full.clone(), path.clone());
        let model = self.model.clone();
        let tip = f.state_label();
        // Show History has nothing to show for a file Git does not know.
        let untracked = f.is_untracked();
        crate::components::tree_row(
            SharedString::from(format!("commit-file:{path}")),
            RowState::new(selected, focused),
            &p,
        )
        .debug_selector({
            let path = path.clone();
            move || format!("commit-row:{path}")
        })
        .pl(px(4. + depth as f32 * INDENT + 18.))
        .gap(px(6.))
        .cursor_pointer()
        // A click shows the file's diff in Changes, as a click in Files does; the checkbox,
        // not the click, says what the commit takes.
        .on_click(cx.listener(move |this, e: &ClickEvent, window, cx| {
            window.focus(&this.focus, cx);
            this.model.update(cx, |m, cx| m.click_file(&pick, false, false, cx));
            if e.click_count() == 2 {
                let action = Action::OpenFile(open.clone(), None);
                this.model.update(cx, |m, cx| m.handle(action, cx));
            }
        }))
        .child(
            tick_box(
                SharedString::from(format!("commit-check:{path}")),
                if on { Ticked::All } else { Ticked::None },
                &p,
            )
            .debug_selector({
                let path = path.clone();
                move || format!("commit-check:{path}")
            })
            .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                cx.stop_propagation();
                this.set_checked(std::slice::from_ref(&entry), !on, cx);
            })),
        )
        .child(crate::icons::file_icon(&full, 15., &p))
        .child(
            div()
                .id(SharedString::from(format!("commit-name:{path}")))
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .text_color(ink)
                .when(gone, |d| d.line_through())
                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                .child(f.file_name().to_owned()),
        )
        .context_menu(move |menu, _, _| {
            let send = |action: Action| {
                let model = model.clone();
                move |_: &ClickEvent, _: &mut Window, cx: &mut App| {
                    let action = action.clone();
                    model.update(cx, |m, cx| m.handle(action, cx));
                }
            };
            menu.item(
                PopupMenuItem::new(ts!("git-open-in-editor"))
                    .icon(menu_icon(IconName::SquarePen))
                    .disabled(gone)
                    .on_click(send(Action::OpenFile(full.clone(), None))),
            )
            .item(
                PopupMenuItem::new(ts!("cmd-show-history"))
                    .icon(menu_icon(IconName::FileClock))
                    .disabled(untracked)
                    .on_click(send(Action::ShowHistory(full.clone()))),
            )
            .separator()
            .item(
                PopupMenuItem::new(crate::platform::reveal())
                    .icon(menu_icon(IconName::FolderOpen))
                    .disabled(gone)
                    .on_click(send(Action::Reveal(full.clone()))),
            )
            .item(
                PopupMenuItem::new(ts!("projects-copy-path"))
                    .icon(menu_icon(IconName::Copy))
                    .on_click(send(Action::Copy(path.clone()))),
            )
        })
        .into_any_element()
    }
}

impl Render for CommitTab {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let base = div()
            .id("commit-tab")
            .debug_selector(|| "commit-tab".into())
            .track_focus(&self.focus)
            .size_full()
            .flex()
            .flex_col()
            .text_size(px(look::BODY))
            .text_color(p.fg);
        let Some((root, files)) = self.files(cx) else {
            return base.child(
                crate::components::EmptyState::new(snout_core::art::spots::no_project(), ts!("commit-no-repository"))
                    .hint(ts!("commit-pick-a-repository"))
                    .compact(),
            );
        };
        if files.is_empty() {
            return base.child(
                crate::components::EmptyState::new(
                    snout_core::art::spots::nothing_staged(),
                    ts!("git-nothing-to-commit"),
                )
                .hint(ts!("commit-the-working-tree-is-clean"))
                .compact(),
            );
        }
        let focused = self.focus.contains_focused(window, cx);
        let mut rows: Vec<AnyElement> = Vec::new();
        for group in [Group::Changes, Group::Unversioned] {
            let mine: Vec<FileEntry> = files.iter().filter(|f| Group::of(f) == group).cloned().collect();
            if mine.is_empty() {
                continue;
            }
            let label = match group {
                Group::Changes => ts!("commit-changes"),
                Group::Unversioned => ts!("commit-unversioned-files"),
            };
            let key = group.key().to_owned();
            let open = !self.folded.contains(&key);
            rows.push(self.branch_row(key.clone(), label.to_owned(), mine.len(), 0, mine.clone(), false, cx));
            if !open {
                continue;
            }
            for (dir, in_dir) in by_folder(&mine) {
                let depth = if dir.is_empty() { 1 } else { 2 };
                if !dir.is_empty() {
                    let dir_key = format!("{key}/{dir}");
                    let shown = !self.folded.contains(&dir_key);
                    rows.push(self.branch_row(dir_key, dir.clone(), in_dir.len(), 1, in_dir.clone(), true, cx));
                    if !shown {
                        continue;
                    }
                }
                for f in &in_dir {
                    rows.push(self.file_row(&root, f, depth, focused, cx));
                }
            }
        }

        base.child(
            div()
                .id("commit-tree")
                .flex_1()
                .min_h_0()
                .px(px(4.))
                .py(px(2.))
                .flex()
                .flex_col()
                .gap(px(1.))
                .overflow_y_scrollbar()
                .children(rows),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::short_dir;

    #[test]
    fn a_long_folder_keeps_its_last_names() {
        assert_eq!(short_dir("src/main", 16), "src/main");
        assert_eq!(short_dir("src/main/java/com/example/shop/service", 16), "…/shop/service");
        assert_eq!(short_dir("src/main/java/com/example/shop/web", 16), "…/shop/web");
        assert_eq!(short_dir("a/an-extremely-long-folder-name", 16), "…/an-extremely-long-folder-name");
    }
}
