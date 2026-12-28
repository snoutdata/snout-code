//! The Browser tool window: an address bar over the picture of a page, which takes the mouse,
//! the keyboard and composed text (accents, input methods) as the page itself would. While
//! Watch Tests is on, the browsers of the test runs show here too, side by side, to look at.

use std::ops::Range;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use futures::StreamExt as _;
use futures::channel::mpsc::UnboundedReceiver;
use gpui::prelude::FluentBuilder as _;
use gpui::{
    AnyElement, App, AppContext as _, Bounds, ClipboardItem, Context, Corners, ElementInputHandler, Entity,
    EntityInputHandler, FocusHandle, Focusable as _, HitboxBehavior, InteractiveElement as _, IntoElement,
    KeyDownEvent, KeyUpEvent, Modifiers, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, ParentElement as _,
    Pixels, Point, Render, RenderImage, ScrollEvent, StatefulInteractiveElement as _, Styled as _, Subscription, Task,
    UTF16Selection, Window, canvas, div, point, px, size,
};
use gpui_component::input::{Copy, Cut, InputEvent, InputState, Paste, Redo, SelectAll, Undo};
use gpui_component::tooltip::Tooltip;
use serde_json::{Value, json};
use snout_core::art::spots;

use super::cdp::{Client, Event, Frame};
use super::watch::{self, Source, WatchTests};
use super::{Launched, keys};
use crate::components::{Button, EmptyState, IconButton, IconName};
use crate::look;
use crate::run::{Runs, RunsEvent};
use crate::theme::{Palette, palette};

/// How many pictures may come without one being drawn (the window is hidden) before the
/// browser is told to stop sending them.
const UNDRAWN: u32 = 10;
/// The size of a page before the window has been drawn, and the least one it is given.
const FIRST_SIZE: (u32, u32) = (1000, 700);
const LEAST: u32 = 80;

/// Pictures closer together than this are of one change going on (a scroll, a word typed).
const BURST: Duration = Duration::from_millis(250);
/// How long a page is left to settle before it is asked for its picture.
const SETTLE: Duration = Duration::from_millis(150);

/// How often in a row a page is given its size again when its pictures come at another.
const TRIES: u32 = 5;

/// The text selected in the page (a password's stays there).
const SELECTED: &str = "(() => { const a = document.activeElement; \
    if (a && a.type !== 'password' && typeof a.selectionStart === 'number') \
    return a.value.slice(a.selectionStart, a.selectionEnd); return String(getSelection()); })()";

/// A page's picture, as its browser sends it.
#[derive(Default)]
struct Screen {
    session: Option<String>,
    image: Option<Arc<RenderImage>>,
    size: (f32, f32),
    /// The image has been drawn, so the window holds a texture of it.
    drawn: bool,
    undrawn: u32,
    paused: bool,
    /// The page may have changed after this picture. The browser sends no more than two that we
    /// have not taken yet and skips the rest, so when drawing is slower than the page, the last
    /// change of a burst is among those skipped.
    unsure: bool,
    last: Option<Instant>,
    /// The largest picture to ask for, when not the page's own size.
    most: Option<(u32, u32)>,
}

impl Screen {
    fn start(&mut self, client: &Client) {
        self.paused = false;
        self.undrawn = 0;
        self.unsure = true;
        self.last = None;
        let mut how = json!({ "format": "jpeg", "quality": 85, "everyNthFrame": 1 });
        if let Some((w, h)) = self.most {
            how["maxWidth"] = w.into();
            how["maxHeight"] = h.into();
        }
        client.send(self.session.as_deref(), "Page.startScreencast", how);
    }

    /// Take a new picture; the one before goes to `stale` when the window holds it.
    fn take(&mut self, frame: Frame, client: &Client, stale: &mut Vec<Arc<RenderImage>>) {
        self.put(frame, stale);
        let now = Instant::now();
        self.unsure |= self.last.is_some_and(|l| now.duration_since(l) < BURST);
        self.last = Some(now);
        self.undrawn += 1;
        if self.undrawn > UNDRAWN && !self.paused {
            self.paused = true;
            client.send(self.session.as_deref(), "Page.stopScreencast", json!({}));
        }
    }

    fn put(&mut self, frame: Frame, stale: &mut Vec<Arc<RenderImage>>) {
        self.let_go(stale);
        self.image = Some(frame.image);
        self.size = (frame.width, frame.height);
    }

    fn let_go(&mut self, stale: &mut Vec<Arc<RenderImage>>) {
        if let Some(image) = self.image.take()
            && std::mem::take(&mut self.drawn)
        {
            stale.push(image);
        }
    }

    /// Draw it within `clip`, its page's top left at `at` and a pixel of the page `scale` big.
    fn paint(
        &mut self,
        clip: Bounds<Pixels>,
        at: Point<Pixels>,
        scale: f32,
        client: Option<&Client>,
        window: &mut Window,
    ) {
        self.undrawn = 0;
        if self.paused
            && let Some(client) = client
        {
            self.start(client);
        }
        let Some(image) = self.image.clone() else { return };
        self.drawn = true;
        let whole = Bounds::new(at, size(px(self.size.0 * scale), px(self.size.1 * scale)));
        if let Err(e) = window.paint_image(clip, whole, Corners::default(), image, 0, false) {
            log::warn!("the page's picture could not be drawn: {e}");
        }
    }
}

/// The window's own page.
struct Page {
    /// None in the tests that play the browser.
    _browser: Option<Launched>,
    client: Client,
    target: Option<String>,
    screen: Screen,
    /// The size the page was last given, and the message that did it while unanswered.
    size: (u32, u32),
    resizing: Option<u64>,
    /// The last picture the page sent by itself was of another size than the page's. Its first
    /// page leaves the browser taking pictures of the size of its own window, though the page
    /// is laid out as asked: given its size again, it takes them at that.
    stray: bool,
    tries: u32,
    /// The device pixels to one of the page, as the browser was started with.
    scale: f32,
    /// The exact picture asked for, while unanswered.
    shooting: Option<u64>,
    /// The browser takes one move (and one turn of the wheel) at a time; what comes meanwhile
    /// waits as one, or a slow page would work through every one of them.
    moving: Option<u64>,
    next_move: Option<Value>,
    wheeling: Option<u64>,
    next_wheel: Option<(Point<Pixels>, Point<Pixels>, Modifiers)>,
    /// A copy waiting for the page's text, and whether to delete it after (Cut).
    copying: Option<(u64, bool)>,
    /// What the page asks with a dialog, which holds it until answered.
    dialog: Option<Dialog>,
    opening: Option<Opening>,
}

/// A page on its way, for the log: a slow one says there where its time went.
struct Opening {
    asked: Instant,
    answered: bool,
    seen: bool,
}

impl Opening {
    fn note(&self, what: &str) {
        eprintln!("[browser] {what} {} ms after it was asked for", self.asked.elapsed().as_millis());
    }
}

struct Dialog {
    message: String,
    /// Not a plain `alert`: it can be refused.
    asks: bool,
}

impl Page {
    fn new(browser: Option<Launched>, client: Client, size: (u32, u32), scale: f32) -> Self {
        client.send(None, "Target.setDiscoverTargets", json!({ "discover": true }));
        Self {
            _browser: browser,
            client,
            target: None,
            screen: Screen::default(),
            size,
            resizing: None,
            stray: false,
            tries: 0,
            scale,
            shooting: None,
            moving: None,
            next_move: None,
            wheeling: None,
            next_wheel: None,
            copying: None,
            dialog: None,
            opening: None,
        }
    }

    /// Send to the page, once there is one.
    fn send(&self, method: &str, params: Value) -> Option<u64> {
        let session = self.screen.session.as_deref()?;
        Some(self.client.send(Some(session), method, params))
    }

    /// Take a picture the page sent by itself.
    fn take(&mut self, frame: Frame, stale: &mut Vec<Arc<RenderImage>>) {
        self.screen.take(frame, &self.client, stale);
        self.stray = !self.fits();
        if !self.stray {
            self.tries = 0;
        }
    }

    fn navigate(&mut self, url: &str) -> Option<u64> {
        self.tries = 0;
        self.opening = Some(Opening { asked: Instant::now(), answered: false, seen: false });
        self.send("Page.navigate", json!({ "url": url }))
    }

    fn resize(&mut self) {
        self.resizing = self.lay_out(self.size);
    }

    fn lay_out(&self, (width, height): (u32, u32)) -> Option<u64> {
        let metrics = json!({ "width": width, "height": height, "deviceScaleFactor": 0, "mobile": false });
        self.send("Emulation.setDeviceMetricsOverride", metrics)
    }

    /// Whether the picture may not be the page as it is: a change after it was skipped, or it
    /// was taken at another size. After a new size, a page that then stays still may send
    /// nothing more than one of the pictures on the way there.
    fn unsure(&self) -> bool {
        self.screen.unsure || !self.fits() || (self.stray && self.tries < TRIES)
    }

    /// Whether the picture is of the page at the size it has.
    fn fits(&self) -> bool {
        self.screen.image.as_ref().is_some_and(|image| {
            let taken = image.size(0);
            let near = |taken: i32, page: u32| (taken as f32 - page as f32 * self.scale).abs() <= 2.;
            near(taken.width.0, self.size.0) && near(taken.height.0, self.size.1)
        })
    }

    /// Ask for the page's picture as it is, once the page is still. False when there is nothing
    /// more to ask.
    fn settle(&mut self) -> bool {
        // One is on its way, or none can come: a hidden window shows nothing, and a page
        // holding a dialog answers nothing.
        if self.shooting.is_some() {
            return true;
        }
        if self.screen.paused || self.dialog.is_some() || !self.unsure() {
            return false;
        }
        if self.resizing.is_some() {
            return true;
        }
        if self.stray && self.tries < TRIES {
            // The same size again would change nothing: a pixel off, and back.
            self.stray = false;
            self.tries += 1;
            self.lay_out((self.size.0, self.size.1 + 1));
            self.resize();
        }
        // A page with an animation is never still: a picture of another size does not wait for it.
        let still = self.screen.last.is_none_or(|l| l.elapsed() >= SETTLE);
        if (still || !self.fits())
            && let Some(session) = self.screen.session.as_deref()
        {
            self.screen.unsure = false;
            // What the picture itself stirs up is not a change of the page's.
            self.screen.last = None;
            self.shooting = Some(self.client.shoot(session, (self.size.0 as f32, self.size.1 as f32)));
        }
        true
    }

    /// Give the page the room there is, one change at a time (a dock being dragged makes many).
    fn fit(&mut self, room: gpui::Size<Pixels>) {
        let side = |v: Pixels| (f32::from(v).round() as u32).max(LEAST);
        let now = (side(room.width), side(room.height));
        if self.size != now && self.resizing.is_none() && self.screen.session.is_some() {
            self.size = now;
            self.tries = 0;
            self.resize();
        }
    }

    fn mouse_moved(&mut self, message: Value) {
        if self.moving.is_some() {
            self.next_move = Some(message);
        } else {
            self.moving = self.send("Input.dispatchMouseEvent", message);
        }
    }

    fn wheel(&mut self, at: Point<Pixels>, delta: Point<Pixels>, m: Modifiers) {
        if self.wheeling.is_some() {
            let before = self.next_wheel.take().map_or(Point::default(), |(_, d, _)| d);
            self.next_wheel = Some((at, before + delta, m));
            return;
        }
        let mut message = mouse("mouseWheel", at, None, 0, &m);
        message["deltaX"] = (-f32::from(delta.x)).into();
        message["deltaY"] = (-f32::from(delta.y)).into();
        self.wheeling = self.send("Input.dispatchMouseEvent", message);
    }

    fn answered(&mut self, id: u64) {
        if self.resizing == Some(id) {
            self.resizing = None;
        }
        if self.moving == Some(id) {
            self.moving = None;
            if let Some(next) = self.next_move.take() {
                self.mouse_moved(next);
            }
        }
        if self.wheeling == Some(id) {
            self.wheeling = None;
            if let Some((at, delta, m)) = self.next_wheel.take() {
                self.wheel(at, delta, m);
            }
        }
    }
}

/// A mouse event for the page (`Input.dispatchMouseEvent`), `at` in it.
fn mouse(kind: &str, at: Point<Pixels>, button: Option<MouseButton>, clicks: usize, m: &Modifiers) -> Value {
    let (name, bit) = match button {
        Some(MouseButton::Left) => ("left", 1),
        Some(MouseButton::Right) => ("right", 2),
        Some(MouseButton::Middle) => ("middle", 4),
        _ => ("none", 0),
    };
    json!({
        "type": kind,
        "x": f32::from(at.x),
        "y": f32::from(at.y),
        "button": name,
        // Those held after the event.
        "buttons": if kind == "mouseReleased" { 0 } else { bit },
        "clickCount": clicks,
        "modifiers": keys::modifiers(m),
    })
}

enum State {
    /// Nothing asked for yet.
    Idle,
    Starting(#[allow(dead_code)] Task<()>),
    Live(Box<Page>, #[allow(dead_code)] Task<()>),
    /// The title and what to do.
    Failed(String, String),
}

/// A test run looked at.
struct Watched {
    run: u64,
    title: String,
    over: bool,
    tiles: Vec<Tile>,
    next: u64,
    stop: Arc<AtomicBool>,
    tasks: Vec<Task<()>>,
}

impl Drop for Watched {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
    }
}

/// A browser of the run (Playwright has one for each worker), at its newest page.
struct Tile {
    key: u64,
    client: Client,
    target: Option<String>,
    url: String,
    screen: Screen,
    gone: bool,
}

pub struct BrowserWindow {
    address: Entity<InputState>,
    focus: FocusHandle,
    state: State,
    /// The address to open once the browser is there.
    wanted: Option<String>,
    url: String,
    loading: bool,
    /// What was typed is not an address.
    refused: bool,
    /// Where the page was last drawn.
    bounds: Option<Bounds<Pixels>>,
    /// The accent or word being composed.
    composing: Option<String>,
    /// Looks after the page's picture until it is certain (see [`Page::settle`]).
    settling: Option<Task<()>>,
    /// The character key held, whose text comes next, as text.
    pressed: Option<KeyDownEvent>,
    /// Where the page was last clicked: input methods show their choices there.
    clicked: Point<Pixels>,
    watched: Option<Watched>,
    /// The tests show, not the page.
    on_tests: bool,
    /// Pictures the window still holds, to let go of when it next draws.
    stale: Vec<Arc<RenderImage>>,
    _subs: Vec<Subscription>,
}

crate::panels::panel!(BrowserWindow, "Browser", |_, _| ts!("stripes-browser").into(), true);

impl BrowserWindow {
    pub fn new(runs: Entity<Runs>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let address = cx.new(|cx| InputState::new(window, cx).placeholder(ts!("browser-address")));
        let subs = vec![
            cx.subscribe_in(&address, window, |this, address, e: &InputEvent, window, cx| match e {
                InputEvent::PressEnter { .. } => {
                    let typed = address.read(cx).value().to_string();
                    this.open(&typed, window, cx);
                }
                InputEvent::Change if this.refused => {
                    this.refused = false;
                    cx.notify();
                }
                _ => {}
            }),
            cx.subscribe(&runs, |this, runs, e: &RunsEvent, cx| match e {
                RunsEvent::Watch(id, source) => {
                    let title = runs.read(cx).session(*id).map(|s| s.title.to_string()).unwrap_or_default();
                    this.watch(*id, title, source.clone(), cx);
                }
                RunsEvent::Ended(id) => {
                    if let Some(w) = this.watched.as_mut().filter(|w| w.run == *id) {
                        w.over = true;
                        w.stop.store(true, Ordering::Release);
                        cx.notify();
                    }
                }
                _ => {}
            }),
        ];
        Self {
            address,
            focus: cx.focus_handle(),
            state: State::Idle,
            wanted: None,
            url: String::new(),
            loading: false,
            refused: false,
            bounds: None,
            composing: None,
            settling: None,
            pressed: None,
            clicked: Point::default(),
            watched: None,
            on_tests: false,
            stale: Vec::new(),
            _subs: subs,
        }
    }

    /// End the browser.
    pub fn close(&mut self, cx: &mut Context<Self>) {
        if let Some(page) = self.page() {
            let mut stale = Vec::new();
            page.screen.let_go(&mut stale);
            self.stale.append(&mut stale);
        }
        self.state = State::Idle;
        self.loading = false;
        cx.notify();
    }

    /// The size of the page's picture, in its own pixels.
    pub fn picture_size(&self) -> Option<(u32, u32)> {
        let State::Live(page, _) = &self.state else { return None };
        let size = page.screen.image.as_ref()?.size(0);
        Some((size.width.0 as u32, size.height.0 as u32))
    }

    /// The browsers of the test run looked at: the address each shows, and whether it has a
    /// picture yet.
    pub fn watching(&self) -> Vec<(String, bool)> {
        let tiles = self.watched.iter().flat_map(|w| &w.tiles);
        tiles.map(|t| (t.url.clone(), t.screen.image.is_some())).collect()
    }

    #[cfg(test)]
    pub(crate) fn profile(&self) -> Option<&std::path::Path> {
        let State::Live(page, _) = &self.state else { return None };
        page._browser.as_ref()?.profile.as_ref().map(|p| p.path())
    }

    fn page(&mut self) -> Option<&mut Page> {
        match &mut self.state {
            State::Live(page, _) => Some(page),
            _ => None,
        }
    }

    // The page.

    /// Open what was typed, starting the browser if it is not there.
    pub fn open(&mut self, typed: &str, window: &mut Window, cx: &mut Context<Self>) {
        let Some(url) = super::address(typed) else {
            self.refused = !typed.trim().is_empty();
            return cx.notify();
        };
        self.refused = false;
        self.on_tests = false;
        self.url.clone_from(&url);
        self.address.update(cx, |a, cx| a.set_value(url.clone(), window, cx));
        window.focus(&self.focus, cx);
        let navigated = self.page().is_some_and(|p| p.navigate(&url).is_some());
        if !navigated {
            self.wanted = Some(url);
            if matches!(self.state, State::Idle | State::Failed(..)) {
                self.start(window, cx);
            }
        }
        cx.notify();
    }

    fn start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let size = self.bounds.map_or(FIRST_SIZE, |b| {
            let side = |v: Pixels| (f32::from(v).round() as u32).max(LEAST);
            (side(b.size.width), side(b.size.height))
        });
        let (scale, svg) = (window.scale_factor(), cx.svg_renderer());
        let asked = Instant::now();
        // Always on this machine, whichever the project is on: its ports are forwarded here.
        let job = cx.background_executor().spawn(async move {
            let host = snout_host::local();
            let program = super::find(&*host).ok_or(None)?;
            let browser = super::launch(&program, size, scale).map_err(Some)?;
            eprintln!("[browser] {} started in {} ms", program.name, asked.elapsed().as_millis());
            let (client, events) = Client::connect(&*host, browser.port, Some(&browser.path), svg).map_err(Some)?;
            Ok::<_, Option<String>>((browser, client, events))
        });
        self.state = State::Starting(cx.spawn_in(window, async move |this, cx| {
            let started = job.await;
            let _ = this.update_in(cx, |this, window, cx| {
                match started {
                    Ok((browser, client, events)) => {
                        this.live(Some(browser), client, events, (size, scale), window, cx)
                    }
                    Err(None) => {
                        this.state = State::Failed(ts!("browser-none").into(), ts!("browser-none-hint").into())
                    }
                    Err(Some(why)) => this.state = State::Failed(ts!("browser-did-not-start").into(), why),
                }
                cx.notify();
            });
        }));
    }

    /// The browser is there: follow what it says.
    pub(crate) fn live(
        &mut self,
        browser: Option<Launched>,
        client: Client,
        mut events: UnboundedReceiver<Event>,
        (size, scale): ((u32, u32), f32),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let page = Page::new(browser, client, size, scale);
        let task = cx.spawn_in(window, async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update_in(cx, |this, window, cx| this.on_event(event, window, cx)).is_err() {
                    return;
                }
            }
        });
        self.state = State::Live(Box::new(page), task);
        cx.notify();
    }

    /// See that the picture ends up the page as it is.
    fn settle(&mut self, cx: &mut Context<Self>) {
        if self.settling.is_some() || !self.page().is_some_and(|p| p.unsure()) {
            return;
        }
        self.settling = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(SETTLE).await;
                let more = this.update(cx, |this, _| {
                    let more = this.page().is_some_and(Page::settle);
                    if !more {
                        this.settling = None;
                    }
                    more
                });
                if !more.unwrap_or(false) {
                    return;
                }
            }
        }));
    }

    fn on_event(&mut self, event: Event, window: &mut Window, cx: &mut Context<Self>) {
        let State::Live(page, _) = &mut self.state else { return };
        match event {
            Event::Answer { id, result } => {
                if page.resizing == Some(id) {
                    // Drawn again, it takes the size the window has by now.
                    cx.notify();
                }
                page.answered(id);
                if let Some((asked, cut)) = page.copying
                    && asked == id
                {
                    page.copying = None;
                    let text = result.ok().and_then(|r| r["result"]["value"].as_str().map(str::to_owned));
                    if let Some(text) = text.filter(|t| !t.is_empty()) {
                        cx.write_to_clipboard(ClipboardItem::new_string(text));
                        if cut {
                            self.command("Backspace", "deleteBackward");
                        }
                    }
                }
            }
            Event::Frame(frame) => {
                if page.screen.session.as_ref() == Some(&frame.session) {
                    page.take(frame, &mut self.stale);
                    if let Some(o) = page.opening.as_mut().filter(|o| o.answered && !o.seen) {
                        o.seen = true;
                        o.note("the page's first picture came");
                    }
                    cx.notify();
                    self.settle(cx);
                }
            }
            Event::Shot { id, frame } => {
                if page.shooting == Some(id) {
                    page.shooting = None;
                }
                if let Some(frame) = frame.filter(|f| page.screen.session.as_ref() == Some(&f.session)) {
                    page.screen.put(frame, &mut self.stale);
                    cx.notify();
                }
                self.settle(cx);
            }
            Event::Notice { session, method, params } => self.on_notice(session, &method, params, window, cx),
            Event::Closed => {
                page.screen.let_go(&mut self.stale);
                self.loading = false;
                let url = std::mem::take(&mut self.url);
                self.wanted = Some(url).filter(|u| !u.is_empty());
                self.state = State::Failed(ts!("browser-closed").into(), String::new());
                cx.notify();
            }
        }
    }

    fn on_notice(
        &mut self,
        session: Option<String>,
        method: &str,
        params: Value,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let wanted = self.wanted.clone();
        let Some(page) = self.page() else { return };
        let info = &params["targetInfo"];
        let ours = |page: &Page| page.target.is_some() && info["targetId"].as_str() == page.target.as_deref();
        match method {
            "Target.targetCreated" if info["type"] == "page" => {
                let Some(id) = info["targetId"].as_str() else { return };
                if page.target.is_none() {
                    page.target = Some(id.to_owned());
                    page.client.send(None, "Target.attachToTarget", json!({ "targetId": id, "flatten": true }));
                } else if info["openerId"].as_str() == page.target.as_deref() {
                    // A page opened in a new tab: there is one here, so it opens in it (below).
                    page.client.send(None, "Target.closeTarget", json!({ "targetId": id }));
                }
            }
            "Target.attachedToTarget" if ours(page) => {
                page.screen.session = params["sessionId"].as_str().map(str::to_owned);
                page.send("Page.enable", json!({}));
                // The page keeps its caret and its focus ring: it cannot tell it has no window.
                page.send("Emulation.setFocusEmulationEnabled", json!({ "enabled": true }));
                page.resize();
                page.screen.start(&page.client);
                if let Some(url) = wanted {
                    page.navigate(&url);
                    self.wanted = None;
                }
                self.settle(cx);
            }
            "Target.targetInfoChanged" if ours(page) => {
                let url = info["url"].as_str().unwrap_or_default().to_owned();
                if url != self.url && url != "about:blank" {
                    self.url.clone_from(&url);
                    // Not under the user's fingers.
                    if !self.address.focus_handle(cx).is_focused(window) {
                        self.address.update(cx, |a, cx| a.set_value(url, window, cx));
                    }
                    cx.notify();
                }
            }
            _ if session.is_none() || session != page.screen.session => {}
            "Page.windowOpen" => {
                if let Some(url) = params["url"].as_str().and_then(super::address) {
                    page.navigate(&url);
                }
            }
            "Page.frameNavigated" if params["frame"]["parentId"].is_null() => {
                if let Some(o) = page.opening.as_mut().filter(|o| !o.answered) {
                    o.answered = true;
                    o.note("the page answered");
                }
            }
            "Page.loadEventFired" => {
                if let Some(o) = page.opening.as_ref().filter(|o| o.answered) {
                    o.note("the page had loaded");
                }
            }
            "Page.frameStartedLoading" | "Page.frameStoppedLoading" => {
                // A page's main frame has the id of its target.
                if params["frameId"].as_str() == page.target.as_deref() {
                    self.loading = method == "Page.frameStartedLoading";
                    cx.notify();
                }
            }
            "Page.javascriptDialogOpening" => {
                page.dialog = Some(Dialog {
                    message: params["message"].as_str().unwrap_or_default().to_owned(),
                    asks: params["type"] != "alert",
                });
                cx.notify();
            }
            "Page.javascriptDialogClosed" => {
                page.dialog = None;
                cx.notify();
                self.settle(cx);
            }
            _ => {}
        }
    }

    fn answer_dialog(&mut self, yes: bool, cx: &mut Context<Self>) {
        if let Some(page) = self.page()
            && page.dialog.take().is_some()
        {
            page.send("Page.handleJavaScriptDialog", json!({ "accept": yes }));
        }
        cx.notify();
    }

    fn history(&mut self, script: &str) {
        if let Some(page) = self.page() {
            page.send("Runtime.evaluate", json!({ "expression": script, "userGesture": true }));
        }
    }

    fn reload(&mut self) {
        if let Some(page) = self.page() {
            page.send("Page.reload", json!({}));
        }
    }

    /// Press `key` for what the editing command `command` does.
    fn command(&mut self, key: &str, command: &str) {
        let Some(key) = keys::named(&key.to_lowercase()).or_else(|| Some(keys::character(key))) else { return };
        if let Some(page) = self.page() {
            let m = Modifiers::default();
            page.send("Input.dispatchKeyEvent", keys::press(&key, &m, None, &[command], false));
            page.send("Input.dispatchKeyEvent", keys::release(&key, &m));
        }
    }

    fn copy(&mut self, cut: bool) {
        if let Some(page) = self.page() {
            page.copying = page
                .send("Runtime.evaluate", json!({ "expression": SELECTED, "returnByValue": true }))
                .map(|id| (id, cut));
        }
    }

    fn paste(&mut self, cx: &mut Context<Self>) {
        if let Some(text) = cx.read_from_clipboard().and_then(|c| c.text()) {
            self.insert(&text);
        }
    }

    fn insert(&mut self, text: &str) {
        if let Some(page) = self.page() {
            page.send("Input.insertText", json!({ "text": text }));
        }
    }

    // The mouse and the keys.

    /// `at` of the window, in the page.
    fn within(&self, at: Point<Pixels>) -> Point<Pixels> {
        self.bounds.map_or(at, |b| at - b.origin)
    }

    fn mouse_down(&mut self, e: &MouseDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        window.focus(&self.focus, cx);
        self.clicked = self.within(e.position);
        let message = mouse("mousePressed", self.clicked, Some(e.button), e.click_count, &e.modifiers);
        if matches!(e.button, MouseButton::Navigate(_)) {
            return;
        }
        if let Some(page) = self.page() {
            page.send("Input.dispatchMouseEvent", message);
        }
        cx.stop_propagation();
    }

    fn mouse_up(&mut self, e: &MouseUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let message = mouse("mouseReleased", self.within(e.position), Some(e.button), e.click_count, &e.modifiers);
        if let Some(page) = self.page() {
            page.send("Input.dispatchMouseEvent", message);
        }
    }

    fn mouse_move(&mut self, e: &MouseMoveEvent, _: &mut Window, _: &mut Context<Self>) {
        let message = mouse("mouseMoved", self.within(e.position), e.pressed_button, 0, &e.modifiers);
        if let Some(page) = self.page() {
            page.mouse_moved(message);
        }
    }

    fn scroll(&mut self, e: &ScrollEvent, _: &mut Window, cx: &mut Context<Self>) {
        let at = self.within(e.position);
        if let Some(page) = self.page() {
            page.wheel(at, e.delta.pixel_delta(px(40.)), e.modifiers);
            cx.stop_propagation();
        }
    }

    fn key_down(&mut self, e: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let k = &e.keystroke;
        let m = k.modifiers;
        self.pressed = None;
        let mac = cfg!(target_os = "macos");
        let main = if mac { m.platform } else { m.control } && !m.alt;
        // What a browser does itself.
        let own = match (k.key.as_str(), m.shift) {
            // ⌘R runs again what ran last, here as everywhere; elsewhere Ctrl+R is free.
            ("r", _) if main && !mac => Some(Self::reload as fn(&mut Self)),
            ("f5", _) => Some(Self::reload as fn(&mut Self)),
            ("[", false) if main => Some((|this| this.history("history.back()")) as fn(&mut Self)),
            ("]", false) if main => Some((|this| this.history("history.forward()")) as fn(&mut Self)),
            ("c", false) if main => Some((|this| this.copy(false)) as fn(&mut Self)),
            ("x", false) if main => Some((|this| this.copy(true)) as fn(&mut Self)),
            _ => None,
        };
        if let Some(own) = own {
            own(self);
            return cx.stop_propagation();
        }
        if main && k.key == "v" {
            self.paste(cx);
            return cx.stop_propagation();
        }
        if main && k.key == "l" {
            self.address.update(cx, |a, cx| a.focus(window, cx));
            return cx.stop_propagation();
        }
        // A character: its text comes next, from the system, which may make an accent of it.
        // AltGr is Ctrl+Alt on Windows, and types.
        let types = e.prefer_character_input || (!m.platform && !m.control);
        let named = keys::named(&k.key);
        if named.is_none() && types {
            self.pressed = Some(e.clone());
            return;
        }
        let key = named.unwrap_or_else(|| keys::character(&k.key));
        let text = key.text.filter(|_| !m.platform && !m.control);
        let commands = if mac { keys::mac_commands(k) } else { Vec::new() };
        if let Some(page) = self.page() {
            page.send("Input.dispatchKeyEvent", keys::press(&key, &m, text, &commands, e.is_held));
        }
        cx.stop_propagation();
    }

    fn key_up(&mut self, e: &KeyUpEvent, _: &mut Window, _: &mut Context<Self>) {
        let k = &e.keystroke;
        let key = keys::named(&k.key).unwrap_or_else(|| keys::character(&k.key));
        if let Some(page) = self.page() {
            page.send("Input.dispatchKeyEvent", keys::release(&key, &k.modifiers));
        }
    }

    // The tests.

    fn toggle_watching(&mut self, cx: &mut Context<Self>) {
        let on = !watch::on(cx);
        cx.set_global(WatchTests(on));
        cx.notify();
    }

    fn watch(&mut self, run: u64, title: String, source: Source, cx: &mut Context<Self>) {
        self.forget_tests();
        let stop = Arc::new(AtomicBool::new(false));
        let mut found = watch::follow(crate::host::host(cx), source, stop.clone(), cx.svg_renderer());
        let task = cx.spawn(async move |this, cx| {
            while let Some((client, events)) = found.next().await {
                if this.update(cx, |this, cx| this.found(run, client, events, cx)).is_err() {
                    return;
                }
            }
        });
        self.watched = Some(Watched { run, title, over: false, tiles: Vec::new(), next: 0, stop, tasks: vec![task] });
        self.on_tests = true;
        cx.notify();
    }

    fn forget_tests(&mut self) {
        if let Some(mut w) = self.watched.take() {
            for t in &mut w.tiles {
                t.screen.let_go(&mut self.stale);
            }
        }
    }

    /// A browser of the run `run` is there.
    pub(crate) fn found(
        &mut self,
        run: u64,
        client: Client,
        mut events: UnboundedReceiver<Event>,
        cx: &mut Context<Self>,
    ) {
        let Some(w) = self.watched.as_mut().filter(|w| w.run == run) else { return };
        client.send(None, "Target.setDiscoverTargets", json!({ "discover": true }));
        w.next += 1;
        let key = w.next;
        let screen = Screen { most: Some((1600, 1200)), ..Screen::default() };
        let tile = Tile { key, client, target: None, url: String::new(), screen, gone: false };
        // In the place of one that has gone (a worker starts again after a failed test).
        match w.tiles.iter_mut().find(|t| t.gone) {
            Some(old) => {
                old.screen.let_go(&mut self.stale);
                *old = tile;
            }
            None => w.tiles.push(tile),
        }
        w.tasks.push(cx.spawn(async move |this, cx| {
            while let Some(event) = events.next().await {
                if this.update(cx, |this, cx| this.on_tile_event(run, key, event, cx)).is_err() {
                    return;
                }
            }
        }));
        cx.notify();
    }

    fn on_tile_event(&mut self, run: u64, key: u64, event: Event, cx: &mut Context<Self>) {
        let Some(w) = self.watched.as_mut().filter(|w| w.run == run) else { return };
        let Some(t) = w.tiles.iter_mut().find(|t| t.key == key) else { return };
        match event {
            Event::Frame(frame) if t.screen.session.as_ref() == Some(&frame.session) => {
                t.screen.take(frame, &t.client, &mut self.stale);
                cx.notify();
            }
            Event::Notice { method, params, .. } => {
                let info = &params["targetInfo"];
                let id = info["targetId"].as_str();
                match method.as_str() {
                    "Target.targetCreated" if info["type"] == "page" => {
                        t.client.send(None, "Target.attachToTarget", json!({ "targetId": id, "flatten": true }));
                    }
                    // Each test has a page of its own: the newest shows.
                    "Target.attachedToTarget" if info["type"] == "page" => {
                        t.target = id.map(str::to_owned);
                        t.url = info["url"].as_str().unwrap_or_default().to_owned();
                        t.screen.session = params["sessionId"].as_str().map(str::to_owned);
                        t.client.send(t.screen.session.as_deref(), "Page.enable", json!({}));
                        t.screen.start(&t.client);
                    }
                    "Target.targetInfoChanged" if id.is_some() && id == t.target.as_deref() => {
                        t.url = info["url"].as_str().unwrap_or_default().to_owned();
                        cx.notify();
                    }
                    _ => {}
                }
            }
            Event::Closed => {
                // The last picture stays: how the test left the page.
                t.gone = true;
                cx.notify();
            }
            _ => {}
        }
    }

    // Drawing.

    fn bar(&self, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let live = matches!(self.state, State::Live(..));
        let on = watch::on(cx);
        div()
            .flex_none()
            .flex()
            .items_center()
            .gap(px(4.))
            .px(px(8.))
            .py(px(5.))
            .border_b_1()
            .border_color(p.border)
            .child(
                IconButton::new("browser-back", IconName::ArrowLeft, ts!("browser-back"))
                    .disabled(!live)
                    .on_click(cx.listener(|this, _, _, _| this.history("history.back()"))),
            )
            .child(
                IconButton::new("browser-forward", IconName::ArrowRight, ts!("browser-forward"))
                    .disabled(!live)
                    .on_click(cx.listener(|this, _, _, _| this.history("history.forward()"))),
            )
            .child(
                IconButton::new("browser-reload", IconName::RefreshCw, ts!("browser-reload"))
                    .disabled(!live || self.loading)
                    .on_click(cx.listener(|this, _, _, _| this.reload())),
            )
            .child(div().flex_1().min_w_0().debug_selector(|| "browser-address".into()).child(look::field(
                &self.address,
                false,
                None,
                p,
            )))
            .child(
                look::toggle("browser-watch", IconName::Eye, ts!("browser-watch-tests"), on, p)
                    .debug_selector(|| "browser-watch".into())
                    .tooltip(|w, cx| Tooltip::new(ts!("browser-watch-tests-tip")).build(w, cx))
                    .on_click(cx.listener(|this, _, _, cx| this.toggle_watching(cx))),
            )
    }

    /// A line under the bar.
    fn strip(p: &Palette) -> gpui::Div {
        div().flex_none().flex().items_center().gap(px(6.)).px(px(8.)).py(px(5.)).border_b_1().border_color(p.border)
    }

    /// The page or the tests, once there are tests.
    fn switch(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let w = self.watched.as_ref()?;
        let tests = format!("{}: {}", ts!("browser-tests"), w.title);
        Some(
            Self::strip(p)
                .child(
                    look::toggle("browser-show-page", IconName::Globe, ts!("browser-page"), !self.on_tests, p)
                        .debug_selector(|| "browser-show-page".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.on_tests = false;
                            cx.notify();
                        })),
                )
                .child(
                    look::toggle("browser-show-tests", IconName::Eye, tests, self.on_tests, p)
                        .debug_selector(|| "browser-show-tests".into())
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.on_tests = true;
                            cx.notify();
                        })),
                )
                .into_any_element(),
        )
    }

    fn dialog_strip(&self, p: &Palette, cx: &mut Context<Self>) -> Option<AnyElement> {
        let State::Live(page, _) = &self.state else { return None };
        let dialog = page.dialog.as_ref()?;
        Some(
            Self::strip(p)
                .debug_selector(|| "browser-dialog".into())
                .child(div().flex_1().min_w_0().child(look::text(dialog.message.clone())))
                .when(dialog.asks, |d| {
                    d.child(
                        Button::new("browser-dialog-cancel", IconName::X)
                            .label(ts!("settings-cancel"))
                            .compact()
                            .on_click(cx.listener(|this, _, _, cx| this.answer_dialog(false, cx))),
                    )
                })
                .child(
                    Button::new("browser-dialog-ok", IconName::Check)
                        .primary()
                        .label(ts!("browser-ok"))
                        .compact()
                        .on_click(cx.listener(|this, _, _, cx| this.answer_dialog(true, cx))),
                )
                .into_any_element(),
        )
    }

    fn page_view(&self, cx: &mut Context<Self>) -> AnyElement {
        let view = cx.entity();
        div()
            .id("browser-page")
            .debug_selector(|| "browser-page".into())
            .flex_1()
            .min_h_0()
            .relative()
            .overflow_hidden()
            .bg(gpui::white())
            .track_focus(&self.focus)
            .key_context("BrowserPage")
            .on_key_down(cx.listener(Self::key_down))
            .on_key_up(cx.listener(Self::key_up))
            // The Edit menu's.
            .on_action(cx.listener(|this, _: &Copy, _, _| this.copy(false)))
            .on_action(cx.listener(|this, _: &Cut, _, _| this.copy(true)))
            .on_action(cx.listener(|this, _: &Paste, _, cx| this.paste(cx)))
            .on_action(cx.listener(|this, _: &SelectAll, _, _| this.command("a", "selectAll")))
            .on_action(cx.listener(|this, _: &Undo, _, _| this.command("z", "undo")))
            .on_action(cx.listener(|this, _: &Redo, _, _| this.command("z", "redo")))
            .on_any_mouse_down(cx.listener(Self::mouse_down))
            .on_mouse_up(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up_out(MouseButton::Left, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Right, cx.listener(Self::mouse_up))
            .on_mouse_up(MouseButton::Middle, cx.listener(Self::mouse_up))
            .on_mouse_move(cx.listener(Self::mouse_move))
            .on_scroll(cx.listener(Self::scroll))
            .child(
                canvas(
                    |bounds, window, _| window.insert_hitbox(bounds, HitboxBehavior::Normal),
                    move |bounds, _, window, cx| view.update(cx, |this, cx| this.paint_page(bounds, window, cx)),
                )
                .size_full(),
            )
            .when(self.loading, |d| {
                // Over the page, which keeps its size.
                let width = self.bounds.map_or(0., |b| f32::from(b.size.width));
                d.child(
                    div()
                        .debug_selector(|| "browser-loading".into())
                        .absolute()
                        .top_0()
                        .left_0()
                        .child(crate::status::progress_bar(None, width, &palette(cx))),
                )
            })
            .into_any_element()
    }

    fn let_go_of_stale(&mut self, window: &mut Window) {
        for image in self.stale.drain(..) {
            let _ = window.drop_image(image);
        }
    }

    fn paint_page(&mut self, bounds: Bounds<Pixels>, window: &mut Window, cx: &mut Context<Self>) {
        self.let_go_of_stale(window);
        self.bounds = Some(bounds);
        window.handle_input(&self.focus, ElementInputHandler::new(bounds, cx.entity()), cx);
        if let State::Live(page, _) = &mut self.state {
            page.fit(bounds.size);
            page.screen.paint(bounds, bounds.origin, 1., Some(&page.client), window);
            self.settle(cx);
        }
    }

    fn tests_view(&self, p: &Palette, cx: &mut Context<Self>) -> AnyElement {
        let Some(w) = &self.watched else { return div().into_any_element() };
        if w.tiles.is_empty() {
            let (title, hint) = if w.over {
                (ts!("browser-saw-no-tests"), ts!("browser-saw-no-tests-hint"))
            } else {
                (ts!("browser-waiting-for-tests"), ts!("browser-waiting-for-tests-hint"))
            };
            return EmptyState::new(spots::no_tests(), title).hint(hint).compact().into_any_element();
        }
        // As near a square as the browsers make.
        let columns = (1..).find(|c| c * c >= w.tiles.len()).unwrap_or(1);
        let mut rows =
            div().debug_selector(|| "browser-tests".into()).flex_1().min_h_0().flex().flex_col().gap(px(8.)).p(px(8.));
        for row in w.tiles.chunks(columns) {
            let mut line = div().flex_1().min_h_0().flex().gap(px(8.));
            for t in row {
                line = line.child(self.tile(t, p, cx));
            }
            rows = rows.child(line);
        }
        rows.into_any_element()
    }

    fn tile(&self, t: &Tile, p: &Palette, cx: &mut Context<Self>) -> impl IntoElement {
        let (view, key) = (cx.entity(), t.key);
        div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_col()
            .gap(px(4.))
            .child(div().flex_none().truncate().text_size(px(11.5)).text_color(p.fg_dim).child(if t.url.is_empty() {
                " ".to_owned()
            } else {
                t.url.clone()
            }))
            .child(
                canvas(
                    |_, _, _| (),
                    move |bounds, _, window, cx| {
                        view.update(cx, |this, _| {
                            this.let_go_of_stale(window);
                            let tiles = this.watched.iter_mut().flat_map(|w| &mut w.tiles);
                            for t in tiles.filter(|t| t.key == key) {
                                t.paint(bounds, window);
                            }
                        })
                    },
                )
                .flex_1()
                .w_full(),
            )
    }
}

impl Tile {
    /// All of the page, as large as fits.
    fn paint(&mut self, bounds: Bounds<Pixels>, window: &mut Window) {
        let (w, h) = self.screen.size;
        let (bw, bh) = (f32::from(bounds.size.width), f32::from(bounds.size.height));
        let scale = if w > 0. && h > 0. { (bw / w).min(bh / h).min(1.) } else { 1. };
        let at = point(bounds.origin.x + px((bw - w * scale) / 2.), bounds.origin.y);
        let client = (!self.gone).then_some(&self.client);
        self.screen.paint(bounds, at, scale, client, window);
    }
}

impl Render for BrowserWindow {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let p = palette(cx);
        let body = if self.on_tests && self.watched.is_some() {
            self.tests_view(&p, cx)
        } else {
            match &self.state {
                State::Live(..) => self.page_view(cx),
                State::Starting(_) => {
                    EmptyState::new(spots::remote_connecting(), ts!("browser-starting")).compact().into_any_element()
                }
                State::Idle => EmptyState::new(spots::no_results(), ts!("browser-open-a-page"))
                    .hint(ts!("browser-open-a-page-hint"))
                    .compact()
                    .into_any_element(),
                State::Failed(title, hint) => EmptyState::new(spots::warning(), title.clone())
                    .hint(hint.clone())
                    .compact()
                    .primary(
                        "browser-try-again",
                        IconName::RefreshCw,
                        ts!("browser-try-again"),
                        cx.listener(|this, _, window, cx| {
                            this.start(window, cx);
                            cx.notify();
                        }),
                    )
                    .into_any_element(),
            }
        };
        // What the pictures before held goes even while no page is drawn.
        if !matches!(self.state, State::Live(..)) && self.watched.is_none() {
            self.let_go_of_stale(window);
        }
        div()
            .id("browser")
            .debug_selector(|| "browser".into())
            .size_full()
            .flex()
            .flex_col()
            .bg(p.ground)
            .text_size(px(look::BODY))
            .text_color(p.fg)
            .child(self.bar(&p, cx))
            .when(self.refused, |d| {
                d.child(
                    Self::strip(&p)
                        .debug_selector(|| "browser-refused".into())
                        .text_color(p.warn)
                        .child(look::text(ts!("browser-not-an-address"))),
                )
            })
            .children(self.switch(&p, cx))
            .children(self.dialog_strip(&p, cx))
            .child(div().flex_1().min_h_0().relative().flex().flex_col().child(body).when(
                !matches!(self.state, State::Live(..)),
                |d| {
                    // The room a page will have, for the browser to start with.
                    let view = cx.entity();
                    let measure = move |bounds, _, _: &mut Window, cx: &mut App| {
                        view.update(cx, |this: &mut Self, _| this.bounds = Some(bounds));
                    };
                    d.child(canvas(|_, _, _| (), measure).absolute().inset_0())
                },
            ))
    }
}

/// Text as the system makes it: plain characters, accents (`~` then `a`), input methods.
impl EntityInputHandler for BrowserWindow {
    fn text_for_range(
        &mut self,
        _: Range<usize>,
        _: &mut Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<String> {
        self.composing.clone()
    }

    fn selected_text_range(&mut self, _: bool, _: &mut Window, _: &mut Context<Self>) -> Option<UTF16Selection> {
        let end = self.composing.as_ref().map_or(0, |t| t.encode_utf16().count());
        Some(UTF16Selection { range: end..end, reversed: false })
    }

    fn marked_text_range(&self, _: &mut Window, _: &mut Context<Self>) -> Option<Range<usize>> {
        self.composing.as_ref().map(|t| 0..t.encode_utf16().count())
    }

    fn unmark_text(&mut self, _: &mut Window, _: &mut Context<Self>) {
        if let Some(text) = self.composing.take() {
            self.insert(&text);
        }
    }

    fn replace_text_in_range(&mut self, _: Option<Range<usize>>, text: &str, _: &mut Window, _: &mut Context<Self>) {
        let composed = self.composing.take().is_some();
        let pressed = self.pressed.take().filter(|e| !composed && e.keystroke.key_char.as_deref() == Some(text));
        // A key that types its own character is pressed as one: the page may want the key (a
        // shortcut of its own, a game) and not the text.
        match pressed {
            Some(e) => {
                let mut key = keys::character(&e.keystroke.key);
                key.key = text.to_owned();
                let message = keys::press(&key, &e.keystroke.modifiers, Some(text), &[], e.is_held);
                if let Some(page) = self.page() {
                    page.send("Input.dispatchKeyEvent", message);
                }
            }
            None => self.insert(text),
        }
    }

    fn replace_and_mark_text_in_range(
        &mut self,
        _: Option<Range<usize>>,
        text: &str,
        selected: Option<Range<usize>>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) {
        self.pressed = None;
        self.composing = (!text.is_empty()).then(|| text.to_owned());
        let end = text.encode_utf16().count();
        let selected = selected.unwrap_or(end..end);
        if let Some(page) = self.page() {
            let how = json!({ "text": text, "selectionStart": selected.start, "selectionEnd": selected.end });
            page.send("Input.imeSetComposition", how);
        }
    }

    fn bounds_for_range(
        &mut self,
        _: Range<usize>,
        bounds: Bounds<Pixels>,
        _: &mut Window,
        _: &mut Context<Self>,
    ) -> Option<Bounds<Pixels>> {
        Some(Bounds::new(bounds.origin + self.clicked, size(px(1.), px(18.))))
    }

    fn character_index_for_point(&mut self, _: Point<Pixels>, _: &mut Window, _: &mut Context<Self>) -> Option<usize> {
        None
    }

    fn accepts_text_input(&self, _: &mut Window, _: &mut Context<Self>) -> bool {
        matches!(&self.state, State::Live(page, _) if page.screen.session.is_some())
    }
}
