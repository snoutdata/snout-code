//! The dock's look: GPUI Kit's dock skin, wrapped. Each tab group is an island: a pane with
//! rounded corners standing off the window's frame colour, a gap of it between neighbours and
//! no hairlines (the gap is where a split is dragged). The center's tab groups get the
//! editor's own tab bar: a file icon, the name (in italics for the preview tab), a dot
//! while the file has unsaved changes, a close button on hover, a double click to keep a
//! preview, and a middle click to close. Pinned tabs stay at the front, a pin in place of
//! their close button. A tab with changes Claude Code proposes carries a
//! badge with their count; one Claude changed while the editor did not follow, a small
//! accent dot.

use std::rc::Rc;
use std::sync::Arc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, AnyView, App, AppContext as _, Axis, ClickEvent, Context, Div, Entity, InteractiveElement as _,
    IntoElement, MouseButton, ParentElement as _, Render, SharedString, Stateful, StatefulInteractiveElement as _,
    Styled as _, Window, div, px,
};
use gpui_base::ResizeHandleContext;
use gpui_component::dock::{
    BasePanelView, DockArea, DockAreaRenderer, DockContext, DockPlacement, DockSkin, DragPanel, DropIndicator, NodeId,
    PanelHandle, PanelId, PanelState, TabGroupContext, TabGroupRenderer,
};

use crate::components::{ContextMenuExt as _, PopupMenu};
use crate::editor::EditorPanel;
use crate::theme::palette;

/// The dock area in the app's look, and GPUI Kit's skin inside it (for its settings).
pub fn dock_area(
    id: &'static str,
    version: Option<usize>,
    window: &mut Window,
    cx: &mut App,
) -> (Entity<DockArea>, Rc<DockSkin>) {
    let mut skin = None;
    let area = cx.new(|cx| {
        let inner = DockSkin::new(cx);
        skin = Some(inner.clone());
        DockArea::new(id, version, window, cx).with_renderer(Rc::new(Skin { inner }))
    });
    (area, skin.expect("the skin is made with the area"))
}

struct Skin {
    inner: Rc<DockSkin>,
}

impl DockAreaRenderer for Skin {
    fn frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.frame(window, cx).bg(palette(cx).frame()).p(px(ISLAND_GAP))
    }

    fn split_frame(&self, node: NodeId, axis: Axis, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.split_frame(node, axis, window, cx).bg(palette(cx).frame())
    }

    fn center_frame(&self, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.center_frame(window, cx).bg(palette(cx).frame())
    }

    /// No hairline: the gap between the islands is the handle. While it is hovered or dragged
    /// it shows, in the accent.
    fn render_split_handle(&self, handle: &ResizeHandleContext, _: &mut Window, cx: &mut App) -> Option<AnyElement> {
        let p = palette(cx);
        let shown = !matches!(handle.state(), gpui_base::ResizeHandleState::Idle);
        let line = div().flex_none().when(shown, |d| d.bg(p.accent.opacity(0.6)));
        Some(
            match handle.axis() {
                Axis::Horizontal => line.w(px(1.)).h_full(),
                _ => line.h(px(1.)).w_full(),
            }
            .into_any_element(),
        )
    }

    fn render_dock(&self, dock: &DockContext, content: AnyElement, window: &mut Window, cx: &mut App) -> AnyElement {
        // A closed dock is gone: its stripe button brings it back.
        if !dock.is_open() {
            return div().into_any_element();
        }
        let place = dock.placement();
        // A side dock ends above the closed bottom dock's strip, which the window cuts off: its
        // island's bottom corners show.
        let lift = matches!(place, DockPlacement::Left | DockPlacement::Right) && BOTTOM_CLOSED.get();
        let content = div()
            .flex_1()
            .min_w_0()
            .h_full()
            .flex()
            .flex_col()
            .when(lift, |d| d.pb(px(crate::workspace::CLOSED_BOTTOM_STRIP)))
            .child(div().flex_1().min_h_0().child(content))
            .into_any_element();
        // The edge's handle draws a hairline over the island's edge, which is the frame's: a band
        // of the frame over it keeps the gap clean (the pointer still finds the handle).
        let band = div().absolute().bg(palette(cx).frame());
        let band = match place {
            DockPlacement::Left => band.top_0().bottom_0().right_0().w(px(ISLAND_GAP)),
            DockPlacement::Right => band.top_0().bottom_0().left_0().w(px(ISLAND_GAP)),
            _ => band.left_0().right_0().top_0().h(px(ISLAND_GAP)),
        };
        div()
            .size_full()
            .relative()
            .flex()
            .child(self.inner.render_dock(dock, content, window, cx))
            .child(band)
            .into_any_element()
    }

    fn build_placeholder(
        &self,
        state: &PanelState,
        window: &mut Window,
        cx: &mut App,
    ) -> Option<Arc<dyn BasePanelView>> {
        self.inner.build_placeholder(state, window, cx)
    }

    fn tab_group_renderer(&self) -> Rc<dyn TabGroupRenderer> {
        Rc::new(Group { inner: self.inner.tab_group_renderer() })
    }
}

struct Group {
    inner: Rc<dyn TabGroupRenderer>,
}

/// Whether the group holds the center's tabs (files and the welcome page).
fn is_editor_group(group: &TabGroupContext, cx: &App) -> bool {
    group.panels().iter().any(|p| matches!(p.panel_name(cx), crate::editor::PANEL_NAME | "Welcome"))
}

/// Whether the group shows the side panel (Project), which draws its own panes. A tool
/// window moved to the left dock shares its group, and draws its own header when in front.
fn is_side(group: &TabGroupContext, cx: &App) -> bool {
    group.active_panel().is_some_and(|p| p.panel_name(cx) == "Side")
}

thread_local! {
    /// The bottom dock is closed: the window cuts off the strip it keeps (see the workspace's
    /// `dock_area`), so the side docks end above it.
    pub static BOTTOM_CLOSED: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Half the gap between two islands (each island's border of the frame colour), and their corners.
const ISLAND_GAP: f32 = crate::look::PANE_GAP;
const ISLAND_RADIUS: f32 = 8.;

/// The island's rounded corners, drawn over what is in it: GPUI clips to rectangles only, so a
/// tab bar or a list with a background of its own would square them off. Each corner is a
/// cap of the frame colour, a ring's quarter cut to the corner's square: the element's two
/// top corners, its two bottom ones, or all four.
fn island_corners(top: bool, bottom: bool) -> impl IntoElement {
    gpui::canvas(
        |_, _, _| {},
        move |b, _, window, cx| {
            let p = palette(cx);
            let frame = p.frame();
            let r = px(ISLAND_RADIUS);
            let (left, right) = (b.origin.x, b.origin.x + b.size.width - r);
            let rows = [top.then_some(true), bottom.then_some(false)];
            for (x, top) in rows.into_iter().flatten().flat_map(|t| [(left, t), (right, t)]) {
                let y = if top { b.origin.y } else { b.origin.y + b.size.height - r };
                let corner = gpui::Bounds::new(gpui::point(x, y), gpui::size(r, r));
                // A ring round a box the island's corner rounds, its inner edge the curve:
                // only the part in the corner's square is drawn.
                let ring = r;
                let ring_top = if top { b.origin.y - ring } else { b.origin.y + b.size.height - r * 2. - ring };
                let outer = gpui::Bounds::new(
                    gpui::point(left - ring, ring_top),
                    gpui::size(b.size.width + ring * 2., r * 2. + ring * 2.),
                );
                window.with_content_mask(Some(gpui::ContentMask { bounds: corner }), |window| {
                    window.paint_quad(gpui::quad(
                        outer,
                        r + ring,
                        // Clear, but of the ring's colour: clear black darkens the curve's edge.
                        frame.opacity(0.),
                        // Half a pixel under the edge line drawn below, so no seam shows.
                        ring + px(0.5),
                        frame,
                        Default::default(),
                    ));
                });
            }
            // The island's edge, a thin line round it, corners and all: the part of it in
            // these bounds (the rounded box goes on past a side it does not round).
            let past = r * 4.;
            let y = if top { b.origin.y } else { b.origin.y - past };
            let h = b.size.height + if top { px(0.) } else { past } + if bottom { px(0.) } else { past };
            let edge = gpui::Bounds::new(gpui::point(b.origin.x, y), gpui::size(b.size.width, h));
            window.with_content_mask(Some(gpui::ContentMask { bounds: b }), |window| {
                window.paint_quad(gpui::quad(edge, r, p.border.opacity(0.), px(1.), p.border, Default::default()));
            });
        },
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

impl TabGroupRenderer for Group {
    fn frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        let p = palette(cx);
        let frame = self.inner.frame(group, window, cx);
        // An island: the editor on its own ground, tool windows (and the Project view) on the
        // chrome's, its edge a band of the frame with rounded corners inside it.
        let editor = is_editor_group(group, cx);
        let bg = if editor { p.panel } else { p.ground };
        let name = if editor {
            "editor".to_owned()
        } else {
            group.active_panel().map(|p| p.panel_name(cx).to_owned()).unwrap_or_default()
        };
        frame
            .debug_selector(move || format!("island-{name}"))
            .relative()
            .bg(bg)
            .border(px(ISLAND_GAP))
            .border_color(p.frame())
            .overflow_hidden()
            .when(editor, |d| d.child(crate::tour::anchor("editor")))
    }

    fn content_frame(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Stateful<Div> {
        self.inner.content_frame(group, window, cx)
    }

    fn render_tab_bar(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
        let bar = if is_editor_group(group, cx) {
            tab_bar(group, window, cx)
        } else if is_side(group, cx) {
            self.inner.render_tab_bar(group, window, cx)
        } else {
            tool_header(group, cx)
        };
        // The Project view draws no tab bar: its content rounds all four corners.
        let side = is_side(group, cx);
        div().flex_none().w_full().relative().child(bar).child(island_corners(!side, false)).into_any_element()
    }

    fn render_active_panel(
        &self,
        panel: AnyView,
        group: &TabGroupContext,
        window: &mut Window,
        cx: &mut App,
    ) -> AnyElement {
        // A flex item of the content's column, so its height is the region's (a percentage of
        // a flex-grown parent resolves to nothing).
        div()
            .flex_1()
            .min_h_0()
            .w_full()
            .relative()
            .flex()
            .flex_col()
            .child(self.inner.render_active_panel(panel, group, window, cx))
            .child(island_corners(is_side(group, cx), true))
            .into_any_element()
    }

    fn render_drop_indicator(&self, indicator: DropIndicator, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        self.inner.render_drop_indicator(indicator, window, cx)
    }

    fn render_empty(&self, group: &TabGroupContext, window: &mut Window, cx: &mut App) -> Option<AnyElement> {
        self.inner.render_empty(group, window, cx)
    }
}

/// A folder as a tab shows it after a file's name: `~/notes` as it is, a deeper one as its
/// last folder (`…/notes`), the tooltip having the whole path.
fn short_folder(shown: &str) -> String {
    let parts: Vec<&str> = shown.split(['/', '\\']).filter(|s| !s.is_empty()).collect();
    if parts.len() <= 2 { shown.to_owned() } else { format!("…/{}", parts[parts.len() - 1]) }
}

/// The editor tab a dock panel is, if it is one.
pub fn editor_of(panel: &Arc<dyn BasePanelView>) -> Option<Entity<EditorPanel>> {
    panel.view().downcast::<EditorPanel>().ok()
}

/// What follows the pointer while a tab is dragged.
struct TabDrag(SharedString);

impl Render for TabDrag {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        div()
            .px(px(10.))
            .py(px(4.))
            .rounded(px(6.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .text_color(p.fg)
            .opacity(0.9)
            .child(self.0.clone())
    }
}

/// Close the tab of `panel` in `group`: an editor asks first if it has unsaved changes.
fn close(group: &TabGroupContext, panel: &Arc<dyn BasePanelView>, window: &mut Window, cx: &mut App) {
    let id = panel.panel_id(cx);
    if !group.is_panel_closable(id, cx) {
        // The dock keeps its last panel: the workspace closes an editor tab itself.
        if let Some(editor) = editor_of(panel) {
            let id = editor.entity_id().as_u64();
            window.dispatch_action(Box::new(crate::menus::CloseEditorTab(id)), cx);
        }
        return;
    }
    let group = group.clone();
    crate::editor::confirm_close(editor_of(panel), window, cx, move |window, cx| group.close(id, window, cx));
}

/// Whether the tab is a pinned editor.
fn is_pinned(panel: &Arc<dyn BasePanelView>, cx: &App) -> bool {
    editor_of(panel).is_some_and(|e| e.read(cx).pinned)
}

/// Pin the editor tab at `ix` to the front of the bar, or unpin it: either way it moves to
/// just after the other pinned tabs, so the pinned ones stay together at the front.
pub fn set_pinned(group: &TabGroupContext, ix: usize, pinned: bool, window: &mut Window, cx: &mut App) {
    let Some(panel) = group.panels().get(ix).cloned() else { return };
    let Some(editor) = editor_of(&panel) else { return };
    editor.update(cx, |e, cx| e.set_pinned(pinned, cx));
    let id = panel.panel_id(cx);
    let slot = group.panels().iter().filter(|q| q.panel_id(cx) != id && is_pinned(q, cx)).count();
    if slot != ix
        && let Some(drag) = group.drag_panel(ix, cx)
    {
        let front = group.active_ix() == ix;
        group.drop_panel(drag, Some(slot), front, window, cx);
    }
}

/// The tab bar's menu (its ⋮): the ways to a file, and closing tabs in bulk or opening the
/// last one closed again.
fn bar_menu(menu: PopupMenu, group: &TabGroupContext, cx: &App) -> PopupMenu {
    use crate::components::{IconName as I, action_item, menu_item};
    let panels: Vec<Arc<dyn BasePanelView>> = group.panels().to_vec();
    let unmodified: Vec<_> = panels
        .iter()
        .filter(|q| editor_of(q).is_some_and(|e| !e.read(cx).dirty && !e.read(cx).pinned))
        .cloned()
        .collect();
    let close_all = |which: Vec<Arc<dyn BasePanelView>>| {
        let group = group.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            for q in &which {
                close(&group, q, window, cx);
            }
        }
    };
    let none_closed = cx.try_global::<crate::editor::ClosedTabs>().is_none_or(|c| c.0.is_empty());
    crate::components::styled(menu)
        .item(action_item(ts!("cmd-recent-files"), I::FileClock, Box::new(crate::menus::RecentFiles)))
        .item(action_item(ts!("cmd-go-to-file"), I::FileSearch, Box::new(crate::menus::GoToFile)))
        .separator()
        .item(menu_item(ts!("tabs-close-all-tabs"), I::CircleX, close_all(panels)))
        .item(
            menu_item(ts!("tabs-close-unmodified-tabs"), I::ListX, close_all(unmodified.clone()))
                .disabled(unmodified.is_empty()),
        )
        .item(
            action_item(ts!("cmd-reopen-closed-tab"), I::RotateCcw, Box::new(crate::menus::ReopenClosedTab))
                .disabled(none_closed),
        )
}

/// A tab's right-click menu: pinning it; closing it, the others, those to its left or
/// right, or all of them (the bulk closes pass pinned tabs by, but Close All); keeping a
/// preview open; its file's path and place in the Finder.
fn tab_menu(
    menu: PopupMenu,
    group: &TabGroupContext,
    panel: &Arc<dyn BasePanelView>,
    ix: usize,
    path: Option<&std::path::Path>,
    preview: bool,
    cx: &App,
) -> PopupMenu {
    use crate::components::{IconName as I, menu_item};
    let panels: Vec<Arc<dyn BasePanelView>> = group.panels().to_vec();
    let id = panel.panel_id(cx);
    let loose = |q: &&Arc<dyn BasePanelView>| !is_pinned(q, cx);
    let others: Vec<_> = panels.iter().filter(|q| q.panel_id(cx) != id).filter(loose).cloned().collect();
    let left: Vec<_> = panels.iter().take(ix).filter(loose).cloned().collect();
    let right: Vec<_> = panels.iter().skip(ix + 1).filter(loose).cloned().collect();
    let unpinned: Vec<_> = panels.iter().filter(loose).cloned().collect();
    let any_pinned = unpinned.len() < panels.len();
    let close_all = |which: Vec<Arc<dyn BasePanelView>>| {
        let group = group.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            for q in &which {
                close(&group, q, window, cx);
            }
        }
    };
    let mut menu = crate::components::styled(menu);
    if editor_of(panel).is_some() {
        let pinned = is_pinned(panel, cx);
        let (label, icon) = if pinned { (ts!("tabs-unpin-tab"), I::PinOff) } else { (ts!("tabs-pin-tab"), I::Pin) };
        let group = group.clone();
        menu = menu
            .item(menu_item(label, icon, move |_, window, cx| set_pinned(&group, ix, !pinned, window, cx)))
            .separator();
    }
    menu = menu
        .item(menu_item(ts!("dialogs-close"), I::X, close_all(vec![panel.clone()])))
        .item(menu_item(ts!("tabs-close-others"), I::ListX, close_all(others.clone())).disabled(others.is_empty()))
        .item(
            menu_item(ts!("tabs-close-tabs-to-the-left"), I::ArrowLeftToLine, close_all(left.clone()))
                .disabled(left.is_empty()),
        )
        .item(
            menu_item(ts!("tabs-close-tabs-to-the-right"), I::ArrowRightToLine, close_all(right.clone()))
                .disabled(right.is_empty()),
        )
        .item(menu_item(ts!("tabs-close-all"), I::CircleX, close_all(panels)));
    if any_pinned {
        menu = menu.item(
            menu_item(ts!("tabs-close-all-but-pinned"), I::CircleX, close_all(unpinned.clone()))
                .disabled(unpinned.is_empty()),
        );
    }
    if let Some(editor) = editor_of(panel).filter(|_| preview) {
        menu = menu.separator().item(menu_item(ts!("tabs-keep-open"), I::Pin, move |_, _, cx| {
            editor.update(cx, |e, cx| e.pin(cx));
        }));
    }
    if let Some(path) = path {
        let (copy, reveal, terminal) = (path.to_owned(), path.to_owned(), path.to_owned());
        menu = menu
            .separator()
            .item(menu_item(ts!("tabs-reload-from-disk"), I::RefreshCw, |_, window, cx| {
                window.dispatch_action(Box::new(crate::menus::ReloadFromDisk), cx)
            }))
            .item(menu_item(ts!("tabs-copy-path"), I::Copy, move |_, _, cx| {
                cx.write_to_clipboard(gpui::ClipboardItem::new_string(copy.display().to_string()));
            }))
            .item(menu_item(crate::platform::reveal(), I::FolderOpen, move |_, _, cx| cx.reveal_path(&reveal)))
            .item(menu_item(ts!("cmd-open-in-external-terminal"), I::SquareTerminal, move |_, window, cx| {
                window.dispatch_action(Box::new(crate::menus::OpenInTerminalAt(terminal.clone())), cx)
            }));
    }
    menu
}

/// Height of the editor tab bar.
pub const TAB_H: f32 = 32.;

fn tab_bar(group: &TabGroupContext, window: &mut Window, cx: &mut App) -> AnyElement {
    let p = palette(cx);
    let active = group.active_panel().map(|panel| panel.panel_id(cx));
    let droppable = group.is_droppable();
    let count = group.panels().len();
    let mut tabs: Vec<AnyElement> = Vec::new();
    for (ix, panel) in group.panels().iter().enumerate() {
        if panel.visible(cx) {
            let selected = active == Some(panel.panel_id(cx));
            tabs.push(tab(group, ix, panel, selected, droppable, window, cx));
        }
    }
    let node = group.node();
    div()
        .id(("editor-tabs", node.as_u64()))
        .flex_none()
        .h(px(TAB_H))
        .w_full()
        // The tool windows' header colour, the text below on the editor's own.
        .bg(p.ground)
        .flex()
        .items_center()
        .child(
            div()
                .id("editor-tab-strip")
                .flex()
                .items_center()
                .gap(px(2.))
                .px(px(4.))
                .h_full()
                .min_w_0()
                .flex_shrink(1.)
                .overflow_x_scroll()
                .children(tabs),
        )
        .child(div().id("tab-bar-empty-space").flex_1().h_full().when(droppable, |d| {
            let group = group.clone();
            d.drag_over::<DragPanel>(move |s, _, _, _| s.bg(p.wash(p.accent))).on_drop(
                move |drag: &DragPanel, window, cx| {
                    let ix = (drag.source() == node).then(|| count.saturating_sub(1));
                    group.drop_panel(drag.clone(), ix, false, window, cx);
                },
            )
        }))
        .child({
            use gpui_component::Sizable as _;
            use gpui_component::button::{Button, ButtonVariants as _};
            use gpui_component::menu::DropdownMenu as _;
            let group = group.clone();
            div().flex_none().pr(px(6.)).child(
                Button::new(("editor-tab-options", node.as_u64()))
                    .debug_selector(|| "editor-tab-options".into())
                    .ghost()
                    .xsmall()
                    .icon(crate::components::menu_icon(crate::components::IconName::EllipsisVertical))
                    .tooltip(ts!("tabs-options"))
                    .dropdown_menu(move |menu, _, cx| bar_menu(menu, &group, cx)),
            )
        })
        .into_any_element()
}

#[allow(clippy::too_many_arguments)]
fn tab(
    group: &TabGroupContext,
    ix: usize,
    panel: &Arc<dyn BasePanelView>,
    selected: bool,
    droppable: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let p = palette(cx);
    let editor = editor_of(panel);
    let (name, dirty, preview, path, reviews, agent_dot, pinned) = match &editor {
        Some(e) => {
            let e = e.read(cx);
            (e.tab_name(), e.dirty, e.preview, Some(e.path.clone()), e.review_count(), e.agent_dot(cx), e.pinned)
        }
        None => (
            PanelHandle::of(panel)
                .and_then(|h| h.tab_name(cx))
                .unwrap_or_else(|| crate::tool_windows::title(panel.panel_name(cx)).to_owned().into()),
            false,
            false,
            None,
            0,
            None,
            false,
        ),
    };
    let deleted = editor.as_ref().is_some_and(|e| e.read(cx).deleted);
    // A file of its own, beside the project's: its folder after its name, dimmed, as the
    // tooltip has its whole path.
    let home = crate::host::host(cx).info().home.clone();
    let loose = path.as_ref().filter(|p| crate::model::outside_project(p));
    let folder = loose.and_then(|p| p.parent()).map(|d| short_folder(&crate::welcome::tilde(d, &home)));
    let tip = path.as_ref().filter(|p| !p.as_os_str().is_empty()).map(|p| {
        let shown = crate::welcome::tilde(p, &home);
        if deleted { t!("tabs-deleted-tip", path = shown) } else { shown }
    });
    // Every editor tab closes, the last one too (the dock would keep its last panel).
    let closable = editor.is_some() || group.is_panel_closable(panel.panel_id(cx), cx);
    let hover_bg = p.button_hover;
    let group_name = SharedString::from(format!("tab-{ix}"));
    let drag = group.is_draggable().then(|| group.drag_panel(ix, cx)).flatten();
    let _ = window;
    let close_button = div()
        .id(("close-tab", ix))
        .debug_selector(move || format!("close-tab-{ix}"))
        .flex_none()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .child(crate::glyphs::icon(crate::glyphs::Icon::Close, 12., p.fg_dim))
        .on_click({
            let (group, panel) = (group.clone(), panel.clone());
            move |_, window, cx| {
                cx.stop_propagation();
                close(&group, &panel, window, cx);
            }
        });
    // A pinned tab shows its pin in place of the close button; a click on it unpins.
    let pin_button = div()
        .id(("unpin-tab", ix))
        .debug_selector(move || format!("unpin-tab-{ix}"))
        .flex_none()
        .size(px(16.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(4.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover_bg))
        .tooltip(|w, cx| gpui_component::tooltip::Tooltip::new(ts!("tabs-unpin-tab")).build(w, cx))
        .child(crate::components::icon(crate::components::IconName::Pin, 12., p.fg_dim))
        .on_click({
            let group = group.clone();
            move |_, window, cx| {
                cx.stop_propagation();
                set_pinned(&group, ix, false, window, cx);
            }
        });
    let closable = closable && !pinned;
    // The slot after the name: the dot while unsaved, the close button under the pointer
    // (and always on the tab in front), or the pin of a pinned tab.
    let trailing = div()
        .flex_none()
        .size(px(16.))
        .relative()
        .when(dirty, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .flex()
                    .items_center()
                    .justify_center()
                    .group_hover(group_name.clone(), |s| s.opacity(0.))
                    .child(div().size(px(7.)).rounded_full().bg(p.fg)),
            )
        })
        .when(closable, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .when(dirty || !selected, |d| d.opacity(0.).group_hover(group_name.clone(), |s| s.opacity(1.)))
                    .child(close_button),
            )
        })
        .when(pinned, |d| {
            d.child(
                div()
                    .absolute()
                    .inset_0()
                    .when(dirty, |d| d.opacity(0.).group_hover(group_name.clone(), |s| s.opacity(1.)))
                    .child(pin_button),
            )
        });
    let ink = if selected { p.fg } else { p.fg_dim };
    div()
        .id(("editor-tab", ix))
        .debug_selector(move || format!("editor-tab-{ix}"))
        .group(group_name.clone())
        .relative()
        // Tabs shrink (their names cut short) before the strip has to scroll.
        .flex_shrink(1.)
        .min_w(px(if selected { 88. } else { 60. }))
        // A pill in the bar: the one in front outlined.
        .h(px(TAB_H - 8.))
        .rounded(px(6.))
        .border_1()
        .border_color(gpui::transparent_black())
        .pl(px(8.))
        .pr(px(4.))
        .flex()
        .items_center()
        .gap(px(6.))
        .text_color(ink)
        .text_size(px(12.5))
        .cursor_pointer()
        .when(!selected, |d| d.hover(move |s| s.bg(hover_bg)))
        .when_some(path.as_ref(), |d, path| d.child(crate::icons::file_icon(path, 13., &p)))
        .child(
            div()
                .min_w_0()
                .overflow_hidden()
                .text_ellipsis()
                .whitespace_nowrap()
                .when(preview, |d| d.italic())
                .when(deleted, |d| d.line_through().text_color(p.fg_dim))
                .child(name.clone()),
        )
        .when(deleted, |d| d.child(div().flex_none().text_size(px(11.)).text_color(p.error).child(ts!("tabs-deleted"))))
        .when_some(folder, |d, folder| {
            d.child(
                div()
                    .min_w_0()
                    .flex_shrink(2.)
                    .overflow_hidden()
                    .text_ellipsis()
                    .whitespace_nowrap()
                    .text_size(px(11.))
                    .text_color(p.fg_dim)
                    .child(folder),
            )
        })
        .when_some(tip, |d, tip| {
            let tip = SharedString::from(tip);
            d.tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip.clone()).build(w, cx))
        })
        // An agent writing here: its dot, pulsing; one that changed the file: its dot, until
        // the change is reviewed.
        .when_some(agent_dot, |d, (color, live)| {
            d.child(div().debug_selector(move || format!("agent-dot-{ix}")).flex_none().child(if live {
                crate::claude_ide::bridge::pulse_dot(color, "tab-agent-dot")
            } else {
                div().size(px(7.)).rounded_full().bg(color).into_any_element()
            }))
        })
        .when(reviews > 0, |d| {
            d.child(
                div()
                    .debug_selector(move || format!("review-badge-{ix}"))
                    .flex_none()
                    .min_w(px(16.))
                    .h(px(16.))
                    .px(px(4.))
                    .flex()
                    .items_center()
                    .justify_center()
                    .rounded(px(8.))
                    .bg(p.accent)
                    .text_color(p.on_accent)
                    .text_size(px(10.5))
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .child(reviews.to_string()),
            )
        })
        .child(trailing)
        // The tab in front: a wash, and an outline in the accent.
        .when(selected, |d| d.bg(p.tab_selected()).border_color(crate::theme::mix(p.accent, 0.55, p.border)))
        .on_click({
            let (group, editor) = (group.clone(), editor.clone());
            move |e: &ClickEvent, window, cx| {
                group.select_tab(ix, window, cx);
                if let Some(editor) = &editor
                    && editor.read(cx).touched
                {
                    editor.update(cx, |e, cx| {
                        e.touched = false;
                        cx.notify();
                    });
                }
                if e.click_count() >= 2
                    && let Some(editor) = &editor
                {
                    editor.update(cx, |e, cx| e.pin(cx));
                }
            }
        })
        .on_aux_click({
            let (group, panel) = (group.clone(), panel.clone());
            move |e: &ClickEvent, window, cx| {
                if e.is_middle_click() {
                    close(&group, &panel, window, cx);
                }
            }
        })
        .on_mouse_down(MouseButton::Middle, |_, _, cx| cx.stop_propagation())
        .when_some(drag, |d, drag| {
            d.on_drag(drag, move |drag, offset, _, cx| {
                cx.stop_propagation();
                drag.set_drag_offset(offset);
                drag.set_preview_size(gpui::size(px(96.), px(28.)));
                cx.new(|_| TabDrag(name.clone()))
            })
        })
        .when(droppable, |d| {
            let accent = p.accent;
            let group = group.clone();
            d.drag_over::<DragPanel>(move |s, _, _, _| s.border_l_2().border_color(accent))
                .on_drop(move |drag: &DragPanel, window, cx| group.drop_panel(drag.clone(), Some(ix), true, window, cx))
        })
        .context_menu({
            let (group, panel, path) = (group.clone(), panel.clone(), path.clone());
            move |menu, _, cx| tab_menu(menu, &group, &panel, ix, path.as_deref(), preview, cx)
        })
        .into_any_element()
}

/// Tool windows that show as tabs of one header when either is in front.
const TABBED: [&str; 2] = ["Problems", "References"];

/// A small icon button of a tool window's header: quiet until the pointer is on it.
pub fn tool_button(
    id: &'static str,
    g: crate::glyphs::Icon,
    tip: &'static str,
    p: &crate::theme::Palette,
) -> Stateful<Div> {
    let (hover, pressed) = (p.button_hover, p.active);
    div()
        .id(id)
        .debug_selector(move || id.to_owned())
        .flex_none()
        .size(px(24.))
        .flex()
        .items_center()
        .justify_center()
        .rounded(px(6.))
        .cursor_pointer()
        .hover(move |s| s.bg(hover))
        .active(move |s| s.bg(pressed))
        .tooltip(move |w, cx| gpui_component::tooltip::Tooltip::new(tip).build(w, cx))
        .child(crate::glyphs::icon(g, 14., crate::theme::mix(p.fg, 0.7, p.fg_dim)))
}

/// The one header row of a tool window (and of the side panel): 32 points high, its
/// title at 12 points from the edge, its toolbar 6 points from the other.
pub fn header_row(id: impl Into<gpui::ElementId>, p: &crate::theme::Palette) -> Stateful<Div> {
    div()
        .id(id)
        .flex_none()
        .h(px(32.))
        .w_full()
        .pl(px(12.))
        .pr(px(6.))
        .flex()
        .items_center()
        .gap(px(4.))
        .bg(p.ground)
        .text_size(px(crate::look::BODY))
        .text_color(p.fg)
}

thread_local! {
    /// The tool windows whose header was drawn, by panel name, in order: the tests clear it,
    /// draw the window, and count each window's headers.
    pub static HEADERS: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// A tool window's header, in place of a tab bar (the stripes open tool windows): its
/// title, tabs where two windows belong together, and its toolbar.
fn tool_header(group: &TabGroupContext, cx: &mut App) -> AnyElement {
    use crate::glyphs::Icon;
    let p = palette(cx);
    let active = group.active_panel().map(|panel| panel.panel_name(cx)).unwrap_or_default();
    let selector = format!("tool-header-{}", crate::tool_windows::title(active));
    let mut row = header_row(("tool-header", group.node().as_u64()), &p).debug_selector(move || selector.clone());
    HEADERS.with(|h| h.borrow_mut().push(active.to_owned()));
    if TABBED.contains(&active) {
        for (ix, panel) in group.panels().iter().enumerate() {
            let name = panel.panel_name(cx);
            if !TABBED.contains(&name) {
                continue;
            }
            let on = name == active;
            let hover = p.button_hover;
            let group = group.clone();
            row = row.child(
                div()
                    .id(("tool-tab", ix))
                    .debug_selector(move || format!("tool-tab-{name}"))
                    .h(px(24.))
                    .px(px(8.))
                    .flex()
                    .items_center()
                    .rounded(px(4.))
                    .cursor_pointer()
                    .when(on, |d| d.bg(p.button).font_weight(gpui::FontWeight::MEDIUM))
                    .when(!on, |d| d.text_color(p.fg_dim).hover(move |s| s.bg(hover)))
                    .child(crate::tool_windows::title(name).to_owned())
                    .on_click(move |_, window, cx| group.select_tab(ix, window, cx)),
            );
        }
    } else {
        let tool = crate::workspace::Tool::of_panel(active);
        row = row
            .when_some(tool, |d, t| d.child(div().mr(px(2.)).child(crate::glyphs::icon(t.icon(), 14., p.hue(t.hue())))))
            .child(div().font_weight(gpui::FontWeight::SEMIBOLD).child(crate::tool_windows::title(active).to_owned()));
    }
    // The row carries the window's own name, for the tests; the spacer, what any header is.
    row = row.child(div().flex_1().h_full().debug_selector(|| "tool-header".into()));
    match active {
        "Output" => {
            row = row.child(
                tool_button("tool-clear-output", Icon::Close, ts!("tabs-clear"), &p)
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::ClearOutput), cx)),
            )
        }
        "Gradle" => {
            row = row
                .child(
                    tool_button("tool-sync-gradle", Icon::Refresh, ts!("tabs-sync-the-gradle-project"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::SyncGradle), cx)),
                )
                .child(
                    tool_button("tool-refresh-gradle", Icon::Fetch, ts!("tabs-read-the-tasks-again"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::RefreshGradle), cx)),
                )
                .child(
                    tool_button("tool-collapse-gradle", Icon::CollapseAll, ts!("tabs-collapse-all"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::CollapseGradle), cx)),
                )
        }
        "Maven" => {
            row = row
                .child(
                    tool_button("tool-sync-maven", Icon::Refresh, ts!("tabs-reload-the-maven-project"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::SyncGradle), cx)),
                )
                .child(
                    tool_button("tool-refresh-maven", Icon::Fetch, ts!("tabs-read-the-goals-again"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::RefreshMaven), cx)),
                )
                .child(
                    tool_button("tool-collapse-maven", Icon::CollapseAll, ts!("tabs-collapse-all"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::CollapseMaven), cx)),
                )
        }
        "Cypress" => {
            row = row.child(
                tool_button("tool-refresh-cypress", Icon::Refresh, ts!("cypress-find-the-specs-again"), &p)
                    .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::RefreshCypress), cx)),
            )
        }
        "Processes" => {
            row = row.child(
                tool_button(
                    "tool-stop-idle",
                    Icon::Stop,
                    ts!("tabs-stop-idle-processes-idle-gradle-daemons-leftovers-and"),
                    &p,
                )
                .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::StopIdleProcesses), cx)),
            )
        }
        "Spring" => {
            row = row
                .child(
                    tool_button("tool-refresh-spring", Icon::Refresh, ts!("cmd-read-the-spring-model-again"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::RefreshSpring), cx)),
                )
                .child(
                    tool_button("tool-collapse-spring", Icon::CollapseAll, ts!("tabs-collapse-all"), &p)
                        .on_click(|_, w, cx| w.dispatch_action(Box::new(crate::menus::CollapseSpring), cx)),
                )
        }
        _ => {}
    }
    let tool = crate::workspace::Tool::of_panel(active);
    row.child(div().mx(px(2.)).w(px(1.)).h(px(16.)).bg(p.border))
        .when_some(tool, |row, tool| {
            use gpui_component::Sizable as _;
            use gpui_component::button::{Button, ButtonVariants as _};
            use gpui_component::menu::DropdownMenu as _;
            row.child(
                Button::new("tool-options")
                    .debug_selector(|| "tool-options".into())
                    .ghost()
                    .xsmall()
                    .icon(crate::components::menu_icon(crate::components::IconName::Ellipsis))
                    .tooltip(ts!("tabs-options"))
                    .dropdown_menu(move |menu, _, cx| crate::workspace::move_menu(menu, tool, cx)),
            )
        })
        .child(
            tool_button("tool-hide", Icon::Minus, ts!("tabs-hide"), &p)
                .on_click(move |_, w, cx| w.dispatch_action(Box::new(crate::menus::HideToolWindow(active)), cx)),
        )
        .into_any_element()
}

/// The id a panel has in the dock.
pub fn panel_id<T: 'static>(entity: &Entity<T>) -> PanelId {
    PanelId::from(entity.entity_id())
}

#[cfg(test)]
mod short_folder_tests {
    #[test]
    fn a_deep_folder_shows_its_last_name() {
        assert_eq!(super::short_folder("~/notes"), "~/notes");
        assert_eq!(super::short_folder("~"), "~");
        assert_eq!(super::short_folder("/var/folders/bt/T/scratch"), "…/scratch");
        assert_eq!(super::short_folder("~/dev/shop"), "…/shop");
    }
}
