//! The Processes tool window: every process SnoutCode runs, as a tree under SnoutCode itself,
//! each line saying what the process is for, with its pid, memory, CPU, age and state, and
//! Stop and Restart where they make sense. The foot has the totals; the header, Stop Idle Processes.

use std::rc::Rc;

use gpui::prelude::FluentBuilder as _;
use gpui::{
    Context, Entity, FocusHandle, FontWeight, InteractiveElement as _, IntoElement, ParentElement as _, Render,
    SharedString, StatefulInteractiveElement as _, Styled as _, Window, div, px, uniform_list,
};
use gpui_component::tooltip::Tooltip;

use super::{Act, Kind, Processes, Row, bytes, duration, totals};
use crate::glyphs::{Icon, icon};
use crate::theme::{mix, palette};

pub struct ProcessesWindow {
    pub processes: Entity<Processes>,
    focus: FocusHandle,
    /// The list's scroll, for its scrollbar.
    scroll: gpui::UniformListScrollHandle,
    /// The width last laid out at: a narrow window keeps fewer columns.
    width: f32,
}

impl ProcessesWindow {
    pub fn new(processes: Entity<Processes>, cx: &mut Context<Self>) -> Self {
        cx.observe(&processes, |_, _, cx| cx.notify()).detach();
        Self { processes, focus: cx.focus_handle(), scroll: gpui::UniformListScrollHandle::new(), width: f32::MAX }
    }

    /// Note the window's width, and redraw when it crosses a width that changes the columns.
    fn measure(&self, cx: &mut Context<Self>) -> gpui::AnyElement {
        let view = cx.entity();
        gpui::canvas(
            move |bounds, _, cx| {
                let w = f32::from(bounds.size.width);
                view.update(cx, |this, cx| {
                    let was = Columns::at(this.width);
                    this.width = w;
                    if was != Columns::at(w) {
                        cx.notify();
                    }
                });
            },
            |_, _, _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }
}

/// The columns a window of some width keeps, beside the process's description, which needs
/// the room most. The tooltip of a row says the rest.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Columns {
    pid: bool,
    cpu: bool,
    uptime: bool,
    memory: bool,
    state_w: u16,
}

impl Columns {
    fn at(width: f32) -> Self {
        Self {
            pid: width >= 760.,
            uptime: width >= 660.,
            cpu: width >= 560.,
            memory: width >= 460.,
            state_w: if width >= 860. { STATE_W as u16 } else { 96 },
        }
    }
}

/// A process's state in the language in use. The rows keep it in English: it decides what a
/// row offers.
fn shown_state(state: &str) -> String {
    match state {
        "Running" => ts!("console-running").to_owned(),
        "Debugging" => ts!("quit-debugging").to_owned(),
        "Building" => ts!("processes-state-building").to_owned(),
        "Stopping" => ts!("processes-state-stopping").to_owned(),
        "Left over" => ts!("processes-state-left-over").to_owned(),
        other => other.to_owned(),
    }
}

crate::panels::panel!(ProcessesWindow, "Processes", |_, _| ts!("cmd-processes").into(), true);

fn glyph(kind: &Kind) -> Icon {
    match kind {
        Kind::App => Icon::Code,
        Kind::Engine { .. } => Icon::Gear,
        Kind::LanguageServer { .. } => Icon::Jdk,
        Kind::Daemon { .. } => Icon::Build,
        Kind::Run { .. } => Icon::Play,
        Kind::Tests { .. } => Icon::Check,
        Kind::GradleChild { .. } => Icon::Hammer,
        Kind::Maven { .. } => Icon::Feather,
        Kind::Terminal => Icon::Terminal,
        Kind::Claude => Icon::Spark,
        Kind::Other => Icon::Tools,
        Kind::Leftover => Icon::Warning,
    }
}

/// The columns, right of the process's description.
const PID_W: f32 = 56.;
const MEMORY_W: f32 = 70.;
const CPU_W: f32 = 56.;
const UPTIME_W: f32 = 76.;
const STATE_W: f32 = 200.;
const ACTIONS_W: f32 = 52.;

impl Render for ProcessesWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let measure = self.measure(cx);
        let procs = self.processes.read(cx);
        let base = div()
            .id("processes")
            .debug_selector(|| "processes".into())
            .relative()
            .child(measure)
            .size_full()
            .flex()
            .flex_col()
            .bg(p.ground)
            .text_size(px(crate::look::BODY))
            .text_color(p.fg);
        if procs.rows.is_empty() {
            return base.child(
                crate::components::EmptyState::new(
                    snout_core::art::spots::no_processes(),
                    ts!("processes-looking-at-the-processes"),
                )
                .hint(ts!("processes-snoutcodes-own-processes-show-here-the-java-engine"))
                .compact(),
            );
        }
        let rows: Rc<Vec<Row>> = Rc::new(procs.rows.clone());
        let (count, memory, cpu) = totals(&rows);
        let idle = rows.iter().filter(|r| r.idle && r.pid.is_some()).count();
        let notice = procs.notice.clone();
        let hover = p.button_hover;
        let columns = Columns::at(self.width);
        let state_w = f32::from(columns.state_w);
        let cell = |w: f32| div().w(px(w)).flex_none().overflow_hidden().whitespace_nowrap();
        let header = div()
            .flex_none()
            .h(px(crate::components::HEAD_H))
            .mx(px(4.))
            .px(px(crate::components::ROW_PAD + 1.))
            .flex()
            .items_center()
            .gap(px(8.))
            .border_b_1()
            .border_color(mix(p.border, 0.7, p.ground))
            .text_size(px(crate::components::HEAD_TEXT))
            .font_weight(FontWeight::MEDIUM)
            .text_color(p.fg_dim)
            .child(div().flex_1().min_w_0().child(crate::look::label(ts!("processes-process"))))
            .when(columns.pid, |d| d.child(cell(PID_W).text_right().child(crate::look::label("PID"))))
            .when(columns.memory, |d| {
                d.child(cell(MEMORY_W).text_right().child(crate::look::label(ts!("processes-memory"))))
            })
            .when(columns.cpu, |d| d.child(cell(CPU_W).text_right().child(crate::look::label("CPU"))))
            .when(columns.uptime, |d| {
                d.child(cell(UPTIME_W).text_right().child(crate::look::label(ts!("processes-uptime"))))
            })
            .child(cell(state_w).pl(px(12.)).child(crate::look::label(ts!("git-state"))))
            .child(div().w(px(ACTIONS_W)).flex_none());
        let entity = self.processes.clone();
        let n = rows.len();
        let list = uniform_list("processes-rows", n, move |range, _, _| {
            range
                .map(|i| {
                    let r = rows[i].clone();
                    // The role in the text colour, what it does after the colon dimmed.
                    let head = r.purpose.find(": ").unwrap_or(r.purpose.len());
                    let text = gpui::StyledText::new(r.purpose.clone()).with_highlights([(
                        head..r.purpose.len(),
                        gpui::HighlightStyle { color: Some(p.fg_dim), ..Default::default() },
                    )]);
                    let tip: SharedString = match &r.project {
                        Some(project) => {
                            t!("processes-project", purpose = (r.purpose).to_string(), project = project.to_string())
                                .into()
                        }
                        None => r.purpose.clone().into(),
                    };
                    let ink = match &r.kind {
                        Kind::Leftover => p.warn,
                        Kind::Engine { .. }
                        | Kind::LanguageServer { .. }
                        | Kind::Daemon { .. }
                        | Kind::Maven { .. } => p.accent,
                        Kind::Run { .. } | Kind::Tests { .. } => p.ok,
                        _ => p.fg_dim,
                    };
                    let state_tip: &'static str = if r.busy {
                        ts!("processes-busy-at-work-now-a-filled-dot")
                    } else {
                        ts!("processes-waiting-alive-doing-nothing-now-a-hollow-dot")
                    };
                    let state_ink = if r.state.starts_with("Failed") || r.kind == Kind::Leftover {
                        p.warn
                    } else if r.busy {
                        p.accent
                    } else {
                        p.fg_dim
                    };
                    let num = |text: String| cell(0.).text_right().text_color(p.fg_dim).child(text);
                    let live = r.pid.is_some();
                    let mut actions = div().w(px(ACTIONS_W)).flex_none().flex().justify_end().gap(px(2.));
                    for act in r.actions() {
                        let (g, tip, ink, name) = match act {
                            Act::Restart => (Icon::Rerun, ts!("status-restart"), p.fg_dim, "restart"),
                            Act::Stop => (Icon::Stop, ts!("cmd-stop"), p.error, "stop"),
                        };
                        let entity = entity.clone();
                        let row = r.clone();
                        actions = actions.child(
                            div()
                                .id(SharedString::from(format!("process-{name}-{i}")))
                                .debug_selector(move || format!("process-{name}-{i}"))
                                .size(px(20.))
                                .flex()
                                .items_center()
                                .justify_center()
                                .rounded(px(4.))
                                .cursor_pointer()
                                .hover(move |s| s.bg(hover))
                                .tooltip(move |w, cx| Tooltip::new(tip).build(w, cx))
                                .child(icon(g, 12., ink))
                                .on_click(move |_, _, cx| {
                                    cx.stop_propagation();
                                    entity.update(cx, |e, cx| e.act(&row, act, cx));
                                }),
                        );
                    }
                    crate::components::list_row(("process-row", i), crate::components::RowState::default(), &p)
                        .debug_selector(move || format!("process-row-{i}"))
                        .child(
                            div()
                                .id(("process-what", i))
                                .flex_1()
                                .min_w_0()
                                .pl(px(16. * r.depth as f32))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .tooltip(move |w, cx| Tooltip::new(tip.clone()).build(w, cx))
                                .child(div().flex_none().child(icon(glyph(&r.kind), 14., ink)))
                                .child(div().min_w_0().overflow_hidden().text_ellipsis().child(text)),
                        )
                        .when(columns.pid, |d| {
                            d.child(num(r.pid.map(|p| p.to_string()).unwrap_or_default()).w(px(PID_W)))
                        })
                        .when(columns.memory, |d| {
                            d.child(num(if live { bytes(r.memory) } else { String::new() }).w(px(MEMORY_W)))
                        })
                        .when(columns.cpu, |d| {
                            d.child(num(if live { format!("{:.1}%", r.cpu) } else { String::new() }).w(px(CPU_W)))
                        })
                        .when(columns.uptime, |d| {
                            d.child(num(if live { duration(r.uptime) } else { String::new() }).w(px(UPTIME_W)))
                        })
                        .child(
                            cell(state_w)
                                .id(("process-state", i))
                                .tooltip(move |w, cx| Tooltip::new(state_tip).build(w, cx))
                                .pl(px(12.))
                                .flex()
                                .items_center()
                                .gap(px(6.))
                                .text_color(state_ink)
                                .child(
                                    div()
                                        .flex_none()
                                        .size(px(6.))
                                        .rounded(px(3.))
                                        .when(r.busy, |d| d.bg(p.accent))
                                        .when(!r.busy, |d| d.border_1().border_color(p.fg_dim)),
                                )
                                .child(div().min_w_0().overflow_hidden().text_ellipsis().child(shown_state(&r.state))),
                        )
                        .child(actions)
                })
                .collect()
        })
        .track_scroll(&self.scroll)
        .flex_1()
        .min_h_0()
        .px(px(4.))
        .py(px(3.));
        let list = crate::components::scrolled("processes-rows", list, &self.scroll);
        let summary = t!("processes-summary", count = count, memory = bytes(memory), cpu = format!("{cpu:.0}"));
        let foot = div()
            .flex_none()
            .h(px(30.))
            .px(px(10.))
            .flex()
            .items_center()
            .gap(px(12.))
            .border_t_1()
            .border_color(p.border)
            .text_size(px(12.))
            .text_color(p.fg_dim)
            .child(div().debug_selector(|| "processes-totals".into()).child(crate::look::label(summary)))
            .when_some(notice, |d, n| {
                d.child(
                    div()
                        .flex()
                        .items_center()
                        .gap(px(6.))
                        .text_color(p.fg)
                        .child(crate::components::icon(crate::components::IconName::Info, 13., p.info()))
                        .child(crate::look::label(n)),
                )
            })
            .when(idle > 0, |d| d.child(crate::look::label(t!("processes-idle", idle = idle.to_string()))));
        base.child(header).child(list).child(foot)
    }
}
