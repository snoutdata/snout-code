//! The quick tour: a few cards that walk through the window, each lighting up the part it
//! talks about while the rest of the window dims. It starts by itself the first time a
//! project opens (in the app, never in the tests), and again from Help ▸ Take a Quick Tour.
//!
//! The parts it points at say where they are with [`anchor`]: an empty element laid over them
//! that writes down its bounds as the window lays it out. The overlay, drawn after them, reads
//! those bounds and lights them; when a part moves (the window resized, a dock opened) it
//! draws again where the part now is.

use std::cell::RefCell;
use std::collections::HashMap;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Anchor as Corner, AnchoredPositionMode, App, AppContext as _, Bounds, Context, FocusHandle,
    InteractiveElement as _, IntoElement, KeyDownEvent, MouseButton, ParentElement as _, Pixels, Render,
    StatefulInteractiveElement as _, Styled as _, WeakEntity, Window, WindowId, canvas, div, point, px,
};

use crate::components::{Button, IconName};
use crate::panels::Activity;
use crate::theme::palette;
use crate::workspace::Workspace;

/// The card's width.
const CARD_W: f32 = 340.;
/// About how tall the card is, to tell whether it fits below the part.
const CARD_H: f32 = 220.;
/// The room between the lit part and the card, clear of the ring's glow.
const GAP: f32 = 24.;
/// The ring of light around the lit part.
const PAD: f32 = 5.;

thread_local! {
    /// Where each anchor was drawn last, by window.
    static ANCHORS: RefCell<HashMap<(WindowId, &'static str), Bounds<Pixels>>> = RefCell::new(HashMap::new());
}

/// Marks the element it is put in (which must be `relative`) as the tour's `id`: it takes
/// the element's whole area and draws nothing.
pub fn anchor(id: &'static str) -> impl IntoElement {
    canvas(
        move |bounds, window, _| {
            let key = (window.window_handle().window_id(), id);
            ANCHORS.with(|a| a.borrow_mut().insert(key, bounds));
        },
        |_, _, _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
}

/// Where the anchor `id` was drawn in `window` this frame, if it was.
fn take_anchor(window: &Window, id: &'static str) -> Option<Bounds<Pixels>> {
    let wid = window.window_handle().window_id();
    ANCHORS.with(|a| {
        let mut a = a.borrow_mut();
        let found = a.get(&(wid, id)).copied();
        // What is not drawn again by the next frame is gone.
        a.retain(|(w, _), _| *w != wid);
        found
    })
}

/// Whether the tour starts by itself the first time a project opens: set by the app, so the
/// tests never meet it.
pub struct AutoStart;

impl gpui::Global for AutoStart {}

/// Where the card goes, beside the part it talks about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Side {
    Right,
    Left,
    Below,
}

/// What the workspace shows before a step does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Enter {
    Nothing,
    ProjectView,
}

struct Step {
    anchor: Option<&'static str>,
    title: &'static str,
    body: &'static str,
    side: Side,
    enter: Enter,
}

fn steps() -> Vec<Step> {
    let step = |anchor, title, body, side, enter| Step { anchor, title, body, side, enter };
    vec![
        step(None, ts!("tour-welcome-title"), ts!("tour-welcome-body"), Side::Below, Enter::ProjectView),
        step(Some("title-project"), ts!("tour-project-title"), ts!("tour-project-body"), Side::Below, Enter::Nothing),
        step(Some("left-stripe"), ts!("tour-stripe-title"), ts!("tour-stripe-body"), Side::Right, Enter::ProjectView),
        step(Some("editor"), ts!("tour-editor-title"), ts!("tour-editor-body"), Side::Left, Enter::Nothing),
        step(Some("title-run-group"), ts!("tour-run-title"), ts!("tour-run-body"), Side::Below, Enter::Nothing),
        step(Some("stripe-terminal"), ts!("tour-tools-title"), ts!("tour-tools-body"), Side::Right, Enter::Nothing),
        step(Some("stripe-claude"), ts!("tour-agent-title"), ts!("tour-agent-body"), Side::Right, Enter::Nothing),
        step(Some("title-search"), ts!("tour-search-title"), ts!("tour-search-body"), Side::Below, Enter::Nothing),
    ]
}

/// The tour as it runs: its step, and where that step's part was last drawn.
pub struct Tour {
    workspace: WeakEntity<Workspace>,
    steps: Vec<Step>,
    index: usize,
    /// The lit part, in the tour layer's coordinates.
    lit: Option<Bounds<Pixels>>,
    /// The tour layer in the window: inset by the window's shadow where the app draws its own frame.
    frame: Option<Bounds<Pixels>>,
    /// Whether the step's part has been looked for since the step came on. Until then the card
    /// waits, so it does not show centred for a frame before it moves beside the part.
    measured: bool,
    focus: FocusHandle,
}

impl Tour {
    pub fn new(workspace: WeakEntity<Workspace>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let focus = cx.focus_handle();
        window.focus(&focus, cx);
        // The first step's view is the workspace's to show (it is making this).
        Self { workspace, steps: steps(), index: 0, lit: None, frame: None, measured: false, focus }
    }

    /// The step on show, as its number from 0.
    pub fn index(&self) -> usize {
        self.index
    }

    /// How many steps there are.
    pub fn count(&self) -> usize {
        self.steps.len()
    }

    /// The anchor of the step on show, if it points at one.
    pub fn anchor(&self) -> Option<&'static str> {
        self.steps[self.index].anchor
    }

    fn enter(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.lit = None;
        self.measured = false;
        if self.steps[self.index].enter == Enter::ProjectView {
            let _ = self.workspace.update(cx, |ws, cx| ws.show_activity(Activity::Project, window, cx));
        }
        cx.notify();
    }

    pub fn next(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.index + 1 >= self.steps.len() {
            self.finish(window, cx);
        } else {
            self.index += 1;
            self.enter(window, cx);
        }
    }

    pub fn back(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.index > 0 {
            self.index -= 1;
            self.enter(window, cx);
        }
    }

    /// The tour is done or skipped: the workspace puts it away and remembers it was seen.
    pub fn finish(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let _ = self.workspace.update(cx, |ws, cx| ws.end_tour(window, cx));
    }

    fn on_key(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        match e.keystroke.key.as_str() {
            "escape" => self.finish(window, cx),
            "right" | "enter" => self.next(window, cx),
            "left" => self.back(window, cx),
            _ => return,
        }
        cx.stop_propagation();
    }
}

impl Render for Tour {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let step = &self.steps[self.index];
        let viewport = window.viewport_size();
        let frame = self.frame.unwrap_or(Bounds { origin: point(px(0.), px(0.)), size: viewport });
        let (ox, oy) = (f32::from(frame.origin.x), f32::from(frame.origin.y));
        let (vw, vh) = (f32::from(frame.size.width), f32::from(frame.size.height));
        let lit = step.anchor.and(self.lit);

        // Every frame, after the parts are laid out: where the step's part is now, and if it
        // moved, draw again. The anchors are in window coordinates, the layer may not be.
        let me = cx.weak_entity();
        let anchor_id = step.anchor;
        let (shown, shown_frame, measured) = (lit, self.frame, self.measured);
        let watch = canvas(
            move |bounds, window, cx| {
                let now = anchor_id
                    .and_then(|id| take_anchor(window, id))
                    .map(|b| Bounds { origin: b.origin - bounds.origin, size: b.size });
                if now != shown || Some(bounds) != shown_frame || !measured {
                    let _ = me.update(cx, |t, cx| {
                        t.lit = now;
                        t.frame = Some(bounds);
                        t.measured = true;
                        cx.notify();
                    });
                }
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full();

        let scrim = p.scrim;
        let dim = |id: &'static str| {
            div().id(id).absolute().bg(scrim).on_mouse_down(
                MouseButton::Left,
                cx.listener(|t, _, w, cx| {
                    cx.stop_propagation();
                    t.finish(w, cx)
                }),
            )
        };
        // The window dims round a hole where the part is: four panes about it, or one over all.
        let mut layer = div()
            .id("tour")
            .absolute()
            .inset_0()
            .occlude()
            .track_focus(&self.focus)
            .on_key_down(cx.listener(Self::on_key));
        match lit {
            Some(b) => {
                let (l, t) = (f32::from(b.origin.x) - PAD, f32::from(b.origin.y) - PAD);
                let (r, btm) = (l + f32::from(b.size.width) + 2. * PAD, t + f32::from(b.size.height) + 2. * PAD);
                layer = layer
                    .child(dim("tour-dim-top").top_0().left_0().right_0().h(px(t.max(0.))))
                    .child(dim("tour-dim-bottom").top(px(btm)).left_0().right_0().bottom_0())
                    .child(dim("tour-dim-left").top(px(t)).left_0().w(px(l.max(0.))).h(px(btm - t)))
                    .child(dim("tour-dim-right").top(px(t)).left(px(r)).right_0().h(px(btm - t)))
                    .child(
                        div()
                            .absolute()
                            .left(px(l))
                            .top(px(t))
                            .w(px(r - l))
                            .h(px(btm - t))
                            .rounded(px(7.))
                            .border_2()
                            .border_color(p.accent)
                            .shadow(p.glow_of(p.accent)),
                    );
            }
            None => layer = layer.child(dim("tour-dim").inset_0()),
        }

        let card = self.card(cx);
        // Beside the part, kept in the window; centred when the step points at nothing.
        let placed = match lit {
            None if step.anchor.is_some() && !self.measured => div().into_any_element(),
            None => div().absolute().inset_0().flex().items_center().justify_center().child(card).into_any_element(),
            Some(b) => {
                let (l, t) = (f32::from(b.origin.x) - PAD, f32::from(b.origin.y) - PAD);
                let (w, h) = (f32::from(b.size.width) + 2. * PAD, f32::from(b.size.height) + 2. * PAD);
                // A tall part (a stripe) puts the card near its top, not at its middle.
                let beside_y = (t + (h / 2.).min(120.) - 90.).max(10.);
                let centre_x = (l + w / 2. - CARD_W / 2.).clamp(10., (vw - CARD_W - 10.).max(10.));
                let (at, corner) = match step.side {
                    Side::Right if l + w + GAP + CARD_W <= vw => (point(l + w + GAP, beside_y), Corner::TopLeft),
                    Side::Left if l - GAP - CARD_W >= 0. => (point(l - GAP, beside_y), Corner::TopRight),
                    Side::Right | Side::Left if l > vw - (l + w) => (point(l - GAP, beside_y), Corner::TopRight),
                    _ if t + h + GAP + CARD_H <= vh => (point(centre_x, t + h + GAP), Corner::TopLeft),
                    _ => (point(centre_x, t - GAP), Corner::BottomLeft),
                };
                gpui::anchored()
                    .position_mode(AnchoredPositionMode::Window)
                    .position(point(px(at.x + ox), px(at.y + oy)))
                    .anchor(corner)
                    .snap_to_window_with_margin(px(10.))
                    .child(card)
                    .into_any_element()
            }
        };
        layer.child(placed).child(watch)
    }
}

impl Tour {
    fn card(&self, cx: &mut Context<Self>) -> impl IntoElement + use<> {
        let p = palette(cx);
        let step = &self.steps[self.index];
        let (index, count) = (self.index, self.steps.len());
        let last = index + 1 == count;
        let dots = (0..count).map(|i| {
            div().h(px(6.)).w(px(if i == index { 16. } else { 6. })).rounded_full().bg(if i == index {
                p.accent
            } else {
                p.border
            })
        });
        let back = Button::new("tour-back", IconName::ChevronLeft)
            .compact()
            .ghost()
            .tooltip(ts!("tour-back"))
            .disabled(index == 0)
            .on_click(cx.listener(|t, _, w, cx| t.back(w, cx)));
        let next = if last {
            Button::new("tour-done", IconName::Check)
                .compact()
                .primary()
                .label(ts!("tour-done"))
                .on_click(cx.listener(|t, _, w, cx| t.next(w, cx)))
        } else {
            Button::new("tour-next", IconName::ChevronRight)
                .compact()
                .primary()
                .label(ts!("tour-next"))
                .on_click(cx.listener(|t, _, w, cx| t.next(w, cx)))
        };
        let skip = div()
            .id("tour-skip")
            .px(px(6.))
            .py(px(2.))
            .rounded(px(4.))
            .cursor_pointer()
            .text_color(p.fg_dim)
            .hover({
                let (fg, hover) = (p.fg, p.button_hover);
                move |s| s.text_color(fg).bg(hover)
            })
            .on_click(cx.listener(|t, _, w, cx| t.finish(w, cx)))
            .child(ts!("tour-skip"));
        div()
            .id("tour-card")
            .debug_selector(|| "tour-card".into())
            .w(px(CARD_W))
            .p(px(16.))
            .flex()
            .flex_col()
            .gap(px(8.))
            .rounded(px(10.))
            .bg(p.card)
            .border_1()
            .border_color(p.border)
            .shadow_lg()
            .occlude()
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .text_color(p.fg)
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .text_size(px(11.5))
                    .child(div().text_color(p.fg_dim).child(format!("{} / {}", index + 1, count)))
                    .when(!last, |d| d.child(skip)),
            )
            .when(step.anchor.is_none(), |d| {
                d.child(div().flex().justify_center().py(px(4.)).child(crate::art::drawing_on(
                    snout_core::art::welcome(),
                    165.,
                    110.,
                    p.card,
                )))
            })
            .child(div().text_size(px(16.)).font_weight(gpui::FontWeight::SEMIBOLD).child(step.title))
            .child(
                div()
                    .text_size(px(13.))
                    .line_height(px(19.))
                    .text_color(p.fg_dim)
                    .child(crate::keymap::shown(step.body)),
            )
            .child(
                div()
                    .mt(px(6.))
                    .flex()
                    .items_center()
                    .justify_between()
                    .child(div().flex().items_center().gap(px(4.)).children(dots))
                    .child(div().flex().items_center().gap(px(4.)).child(back).child(next)),
            )
    }
}

/// Starts the tour in the workspace `ws`.
pub fn start(window: &mut Window, cx: &mut Context<Workspace>) -> gpui::Entity<Tour> {
    let weak = cx.weak_entity();
    cx.new(|cx| Tour::new(weak, window, cx))
}

/// Whether the tour starts by itself in this app (not in the tests).
pub fn auto_start(cx: &App) -> bool {
    cx.has_global::<AutoStart>()
}

#[cfg(test)]
mod tests {
    use gpui::TestAppContext;

    use crate::tests::{demo_repo, open, with_repo};

    /// The tour walks its steps, lights each step's part, and once done is put away and
    /// remembered.
    #[gpui::test]
    fn the_tour_walks_its_steps_and_is_remembered(cx: &mut TestAppContext) {
        let repo = demo_repo("tour");
        let (model, ws, cx) = open(cx, with_repo(&repo));
        cx.run_until_parked();
        // The tests never meet it by themselves.
        assert!(cx.update(|_, cx| ws.read(cx).tour().is_none()));
        cx.update(|w, cx| ws.update(cx, |ws, cx| ws.start_tour(w, cx)));
        cx.run_until_parked();
        let tour = cx.update(|_, cx| ws.read(cx).tour().cloned()).expect("the tour runs");
        let count = cx.update(|_, cx| tour.read(cx).count());
        assert_eq!(count, 8);
        for step in 1..count {
            cx.update(|w, cx| tour.update(cx, |t, cx| t.next(w, cx)));
            cx.run_until_parked();
            // Drawn twice: the parts say where they are, then the tour lights them.
            cx.update(|w, _| w.refresh());
            cx.run_until_parked();
            let (index, anchor, lit) = cx.update(|_, cx| {
                let t = tour.read(cx);
                (t.index(), t.anchor(), t.lit.is_some())
            });
            assert_eq!(index, step);
            assert!(lit, "step {step} lights {anchor:?}");
        }
        cx.update(|w, cx| tour.update(cx, |t, cx| t.next(w, cx)));
        cx.run_until_parked();
        assert!(cx.update(|_, cx| ws.read(cx).tour().is_none()), "the last Next ends it");
        assert!(cx.update(|_, cx| model.read(cx).settings.tour_seen));
    }
}
