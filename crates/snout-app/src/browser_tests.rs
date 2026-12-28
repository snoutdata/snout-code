//! The Browser window: addresses, which browser it uses, what the page is sent for the mouse
//! and the keys, how a test run is made one that can be watched; and, with a real browser
//! (`SNOUT_BROWSER_E2E=1`), a page opened, clicked, scrolled and typed in.

use std::io::{BufRead as _, BufReader, Write as _};
use std::path::{Path, PathBuf};
use std::sync::mpsc::Receiver;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use futures::channel::mpsc::{UnboundedSender, unbounded};
use gpui::{Entity, EntityInputHandler as _, Modifiers, MouseButton, TestAppContext, VisualTestContext, point, px};
use serde_json::{Value, json};

use crate::browser::cdp::{Client, Event, Frame};
use crate::browser::watch::{Source, prepare};
use crate::browser::window::BrowserWindow;
use crate::browser::{address, playwright_chromium};
use crate::panels::Activity;
use crate::run::Place;
use crate::run::process::ProcessLaunch;
use crate::tests::{demo_repo, open, scratch_dir, with_repo};
use crate::workspace::Tool;

#[test]
fn what_is_typed_becomes_an_address() {
    for (typed, wanted) in [
        ("localhost:3000", Some("http://localhost:3000")),
        (" 3000 ", Some("http://localhost:3000")),
        (":8080/admin", Some("http://localhost:8080/admin")),
        ("127.0.0.1:5173/a?b=c#d", Some("http://127.0.0.1:5173/a?b=c#d")),
        ("192.168.1.20", Some("http://192.168.1.20")),
        ("shop.localhost", Some("http://shop.localhost")),
        ("example.com/a", Some("https://example.com/a")),
        ("devbox:9000", Some("http://devbox:9000")),
        ("HTTPS://example.com", Some("HTTPS://example.com")),
        ("about:blank", Some("about:blank")),
        ("", None),
        ("two words", None),
        ("word", None),
        ("http://", None),
        ("example.com:port", None),
        // Not pages: they read this machine, or run what is typed.
        ("file:///etc/passwd", None),
        ("javascript:alert(1)", None),
        ("chrome://settings", None),
    ] {
        assert_eq!(address(typed).as_deref(), wanted, "{typed:?}");
    }
}

#[test]
fn the_newest_chromium_playwright_has_is_used() {
    let host = snout_host::local();
    let cache = scratch_dir("browser-cache");
    assert_eq!(playwright_chromium(&*host, &cache), None, "an empty cache has none");
    let within = if cfg!(target_os = "macos") {
        "chrome-mac/Chromium.app/Contents/MacOS/Chromium"
    } else if cfg!(windows) {
        "chrome-win/chrome.exe"
    } else {
        "chrome-linux/chrome"
    };
    // By number, not by name: 999 is before 1148.
    for revision in ["chromium-999", "chromium-1148", "chromium_headless_shell-1200", "firefox-1500"] {
        let program = cache.join(revision).join(within);
        std::fs::create_dir_all(program.parent().unwrap()).unwrap();
        std::fs::write(program, "").unwrap();
    }
    // One whose download did not finish.
    std::fs::create_dir_all(cache.join("chromium-1300")).unwrap();
    assert_eq!(playwright_chromium(&*host, &cache), Some(cache.join("chromium-1148").join(within)));
    let _ = std::fs::remove_dir_all(cache);
}

#[test]
fn the_debugging_ports_answer_names_the_browser() {
    use crate::browser::cdp::path_in;
    let whole = "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\n\r\n{ \"Browser\": \"Chrome/131\",\n \
                 \"webSocketDebuggerUrl\": \"ws://127.0.0.1:4881/devtools/browser/ab-12\" }";
    assert_eq!(path_in(whole).as_deref(), Some("/devtools/browser/ab-12"));
    assert_eq!(path_in(&whole[..whole.len() - 4]), None, "not all of it yet");
    assert_eq!(path_in("HTTP/1.1 404 Not Found\r\n\r\nno"), None);
}

fn launch(args: &[&str], env: &[(&str, &str)]) -> ProcessLaunch {
    ProcessLaunch {
        title: "Tests".into(),
        program: "node".into(),
        args: args.iter().map(|a| (*a).to_owned()).collect(),
        cwd: "/p".into(),
        env: env.iter().map(|(k, v)| ((*k).to_owned(), (*v).to_owned())).collect(),
        place: Place::Run,
        report: true,
        debug_node: None,
        attach: None,
    }
}

fn var<'a>(l: &'a ProcessLaunch, name: &str) -> Option<&'a str> {
    let mut all = l.env.iter().filter(|(k, _)| k == name).map(|(_, v)| v.as_str());
    let value = all.next();
    assert_eq!(all.next(), None, "{name} is set once");
    value
}

#[test]
fn a_cypress_run_is_watched_by_the_browser_it_uses() {
    let host = snout_host::local();
    let run = |browser: &str| {
        launch(
            &["/p/node_modules/cypress/bin/cypress", "run"],
            &[
                ("SNOUT_CYPRESS_ROOT", "/p"),
                ("SNOUT_CYPRESS_BROWSER", browser),
                ("ELECTRON_EXTRA_LAUNCH_ARGS", "--mine"),
            ],
        )
    };
    let mut chrome = run("Chrome");
    let Some(Source::Port(port)) = prepare(&*host, &mut chrome) else { panic!("Chrome is watched on a port") };
    assert_eq!(var(&chrome, "CYPRESS_REMOTE_DEBUGGING_PORT"), Some(port.to_string().as_str()));
    // The Cypress app is an Electron itself: with Chrome picked it must not take Chrome's port.
    assert_eq!(var(&chrome, "ELECTRON_EXTRA_LAUNCH_ARGS"), Some("--mine"));

    let mut electron = run("Electron");
    let Some(Source::Port(port)) = prepare(&*host, &mut electron) else { panic!("Electron is watched on a port") };
    let wanted = format!("--mine --remote-debugging-port={port}");
    assert_eq!(var(&electron, "ELECTRON_EXTRA_LAUNCH_ARGS"), Some(wanted.as_str()));
    assert_eq!(var(&electron, "CYPRESS_REMOTE_DEBUGGING_PORT"), None);

    let mut firefox = run("Firefox");
    assert_eq!(prepare(&*host, &mut firefox), None);
    assert_eq!(firefox, run("Firefox"), "it runs as it would have");
}

#[test]
fn other_runs_are_left_as_they_are() {
    let host = snout_host::local();
    let cli = "/p/node_modules/@playwright/test/cli.js";
    let mut debugged = launch(&[cli, "test"], &[]);
    debugged.debug_node = Some("node".into());
    for l in [
        launch(&["/p/node_modules/vitest/vitest.mjs", "run"], &[]),
        launch(&[cli, "install"], &[]),
        launch(&["server.js"], &[]),
        debugged,
    ] {
        let mut after = l.clone();
        assert_eq!(prepare(&*host, &mut after), None);
        assert_eq!(after, l);
    }
}

#[test]
fn a_playwright_run_keeps_its_own_node_options() {
    let host = snout_host::local();
    let mut l =
        launch(&["/p/node_modules/@playwright/test/cli.js", "test"], &[("NODE_OPTIONS", "--max-old-space-size=4096")]);
    let Some(Source::Folder(folder)) = prepare(&*host, &mut l) else { panic!("it is watched by a folder") };
    assert_eq!(var(&l, "SNOUT_WATCH_DIR"), Some(folder.display().to_string().as_str()));
    let options = var(&l, "NODE_OPTIONS").unwrap();
    let hook = options.strip_prefix("--max-old-space-size=4096 --require \"").and_then(|o| o.strip_suffix('"'));
    let hook = PathBuf::from(hook.unwrap_or_else(|| panic!("{options}")));
    assert!(hook.is_file(), "{hook:?} is written");
    assert!(folder.is_dir());
    let _ = std::fs::remove_dir_all(folder);
}

/// The Browser window with a browser the test plays.
struct Played {
    window: Entity<BrowserWindow>,
    events: UnboundedSender<Event>,
    sent: Receiver<String>,
    repo: PathBuf,
}

impl Played {
    fn new<'a>(name: &str, cx: &'a mut TestAppContext) -> (Self, &'a mut VisualTestContext) {
        let repo = demo_repo(name);
        let (_, ws, cx) = open(cx, with_repo(&repo));
        cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Project, w, cx)));
        cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_tool(Tool::Browser, w, cx)));
        let window = cx.update(|_, cx| ws.read(cx).browser.clone());
        let (client, sent) = Client::played();
        let (events, rx) = unbounded();
        cx.update(|w, cx| window.update(cx, |b, cx| b.live(None, client, rx, ((1, 1), 2.), w, cx)));
        let played = Self { window, events, sent, repo };
        let info = json!({ "targetId": "T", "type": "page", "url": "about:blank" });
        played.say(None, "Target.targetCreated", json!({ "targetInfo": info }), cx);
        played.say(None, "Target.attachedToTarget", json!({ "sessionId": "S", "targetInfo": info }), cx);
        let page = cx.debug_bounds("browser-page").expect("the page shows");
        cx.simulate_click(page.center(), Modifiers::none());
        cx.run_until_parked();
        (played, cx)
    }

    fn say(&self, session: Option<&str>, method: &str, params: Value, cx: &mut VisualTestContext) {
        let session = session.map(str::to_owned);
        self.events.unbounded_send(Event::Notice { session, method: method.into(), params }).unwrap();
        cx.run_until_parked();
    }

    /// What was sent since the last look, the messages of `method`.
    fn sent(&self, method: &str) -> Vec<(u64, Value)> {
        self.sent
            .try_iter()
            .map(|m| serde_json::from_str::<Value>(&m).unwrap())
            .filter(|m| m["method"] == method)
            .map(|mut m| (m["id"].as_u64().unwrap(), m["params"].take()))
            .collect()
    }
}

impl Drop for Played {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.repo);
    }
}

#[gpui::test]
fn keys_typed_in_the_page_are_the_pages(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-keys", cx);
    b.sent("");
    cx.simulate_keystrokes("a");
    let keys = b.sent("Input.dispatchKeyEvent");
    assert_eq!(keys[0].1["type"], "keyDown");
    assert_eq!((&keys[0].1["key"], &keys[0].1["code"], &keys[0].1["text"]), (&json!("a"), &json!("KeyA"), &json!("a")));

    // Keys that do something of the workspace's anywhere else.
    let command = if cfg!(target_os = "macos") { "cmd" } else { "ctrl" };
    for (stroke, key) in [
        (format!("{command}-backspace"), "Backspace"),
        ("delete".into(), "Delete"),
        ("escape".into(), "Escape"),
        ("up".into(), "ArrowUp"),
        ("tab".into(), "Tab"),
        (format!("{command}-a"), "a"),
    ] {
        cx.simulate_keystrokes(&stroke);
        let keys = b.sent("Input.dispatchKeyEvent");
        assert_eq!(keys.first().map(|(_, k)| k["key"].clone()), Some(json!(key)), "{stroke} goes to the page");
    }
    // The browser's own.
    cx.simulate_keystrokes("f5");
    assert_eq!(b.sent("Page.reload").len(), 1);
}

#[gpui::test]
fn an_accent_is_composed_in_the_page(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-accent", cx);
    b.sent("");
    cx.update(|w, cx| {
        b.window.update(cx, |b, cx| {
            b.replace_and_mark_text_in_range(None, "~", Some(1..1), w, cx);
            assert_eq!(b.marked_text_range(w, cx), Some(0..1));
        })
    });
    let marked = b.sent("Input.imeSetComposition");
    assert_eq!(marked[0].1, json!({ "text": "~", "selectionStart": 1, "selectionEnd": 1 }));
    cx.update(|w, cx| {
        b.window.update(cx, |b, cx| {
            b.replace_text_in_range(None, "ã", w, cx);
            assert_eq!(b.marked_text_range(w, cx), None);
        })
    });
    assert_eq!(b.sent("Input.insertText").iter().map(|m| &m.1).collect::<Vec<_>>(), [&json!({ "text": "ã" })]);
}

#[gpui::test]
fn copy_takes_the_pages_selection(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-copy", cx);
    b.sent("");
    cx.simulate_keystrokes(if cfg!(target_os = "macos") { "cmd-c" } else { "ctrl-c" });
    let asked = b.sent("Runtime.evaluate");
    assert_eq!(asked.len(), 1);
    let result = Ok(json!({ "result": { "type": "string", "value": "from the page" } }));
    b.events.unbounded_send(Event::Answer { id: asked[0].0, result }).unwrap();
    cx.run_until_parked();
    assert_eq!(cx.read_from_clipboard().and_then(|c| c.text()).as_deref(), Some("from the page"));
}

/// The page is given one move of the mouse at a time, and then the last: a slow one does not
/// work through where the mouse was.
#[gpui::test]
fn moves_wait_for_the_page_and_become_one(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-moves", cx);
    let page = cx.debug_bounds("browser-page").unwrap();
    for id in b.sent("Input.dispatchMouseEvent").into_iter().map(|m| m.0) {
        b.events.unbounded_send(Event::Answer { id, result: Ok(json!({})) }).unwrap();
    }
    cx.run_until_parked();
    b.sent("");
    for x in [10., 20., 30., 40.] {
        cx.simulate_mouse_move(point(page.left() + px(x), page.top() + px(5.)), None::<MouseButton>, Modifiers::none());
    }
    let first = b.sent("Input.dispatchMouseEvent");
    assert_eq!(first.iter().map(|m| m.1["x"].as_f64().unwrap()).collect::<Vec<_>>(), [10.]);
    b.events.unbounded_send(Event::Answer { id: first[0].0, result: Ok(json!({})) }).unwrap();
    cx.run_until_parked();
    let then = b.sent("Input.dispatchMouseEvent");
    assert_eq!(then.iter().map(|m| m.1["x"].as_f64().unwrap()).collect::<Vec<_>>(), [40.]);
}

/// A page that alerts holds until it is answered: the window says so, and answers.
#[gpui::test]
fn a_pages_dialog_can_be_answered(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-dialog", cx);
    assert!(cx.debug_bounds("browser-dialog").is_none());
    b.say(Some("S"), "Page.javascriptDialogOpening", json!({ "type": "confirm", "message": "Sure?" }), cx);
    let strip = cx.debug_bounds("browser-dialog").expect("the dialog shows");
    b.sent("");
    // OK, at the end of the line.
    cx.simulate_click(point(strip.right() - px(24.), strip.center().y), Modifiers::none());
    cx.run_until_parked();
    let answers = b.sent("Page.handleJavaScriptDialog");
    assert_eq!(answers.iter().map(|m| &m.1).collect::<Vec<_>>(), [&json!({ "accept": true })]);
    assert!(cx.debug_bounds("browser-dialog").is_none());
}

/// The pictures a page sends by itself may leave out its last change, or be of another size: the
/// window asks for an exact one once the page is still, and then no more.
#[gpui::test]
fn the_picture_is_made_certain_once_the_page_is_still(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-settle", cx);
    let page = cx.debug_bounds("browser-page").unwrap();
    let (w, h) = (f32::from(page.size.width).round(), f32::from(page.size.height).round());
    let image = |w: f32, h: f32| {
        let pixels = image::RgbaImage::new(w as u32, h as u32);
        Arc::new(gpui::RenderImage::new(vec![image::Frame::new(pixels)]))
    };
    let frame = |w: f32, h: f32| Frame { session: "S".into(), image: image(w * 2., h * 2.), width: w, height: h };
    let later = |cx: &mut VisualTestContext| {
        std::thread::sleep(Duration::from_millis(170));
        cx.executor().advance_clock(Duration::from_millis(170));
        cx.run_until_parked();
    };
    // Every size the page is given is taken; the exact pictures asked for since the last look.
    let asked = |cx: &mut VisualTestContext| {
        let mut shots = Vec::new();
        for m in b.sent.try_iter().map(|m| serde_json::from_str::<Value>(&m).unwrap()).collect::<Vec<_>>() {
            let id = m["id"].as_u64().unwrap();
            match m["method"].as_str().unwrap() {
                "Emulation.setDeviceMetricsOverride" => {
                    b.events.unbounded_send(Event::Answer { id, result: Ok(json!({})) }).unwrap()
                }
                "Page.captureScreenshot" => shots.push(id),
                _ => {}
            }
        }
        cx.run_until_parked();
        shots
    };
    // The page took its new size.
    asked(cx);
    asked(cx);
    // Only a picture from before it did.
    b.events.unbounded_send(Event::Frame(frame(1000., 700.))).unwrap();
    cx.run_until_parked();
    later(cx);
    let shots = asked(cx);
    assert_eq!(shots.len(), 1, "an exact picture is asked for");
    b.events.unbounded_send(Event::Shot { id: shots[0], frame: Some(frame(w, h)) }).unwrap();
    cx.run_until_parked();
    later(cx);
    later(cx);
    assert_eq!(asked(cx).len(), 0, "and it will do");

    // One picture alone (a caret that blinks) is all there is to see.
    b.events.unbounded_send(Event::Frame(frame(w, h))).unwrap();
    cx.run_until_parked();
    later(cx);
    later(cx);
    assert_eq!(asked(cx).len(), 0);
    // Several in a row may have left out the last.
    for _ in 0..3 {
        b.events.unbounded_send(Event::Frame(frame(w, h))).unwrap();
    }
    cx.run_until_parked();
    later(cx);
    assert_eq!(asked(cx).len(), 1);
}

/// After its first page the browser may go on sending pictures of the size of its own window,
/// also of a page that never stands still: the page is given its size again, a few times at
/// most, and an exact picture is asked for meanwhile.
#[gpui::test]
fn pictures_of_another_size_give_the_page_its_size_again(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-stray", cx);
    let page = cx.debug_bounds("browser-page").unwrap();
    let (w, h) = (f32::from(page.size.width).round() as u32, f32::from(page.size.height).round() as u32);
    let picture = |w: u32, h: u32| {
        let pixels = image::RgbaImage::new(w * 2, h * 2);
        let image = Arc::new(gpui::RenderImage::new(vec![image::Frame::new(pixels)]));
        Event::Frame(Frame { session: "S".into(), image, width: w as f32, height: h as f32 })
    };
    // The sizes given and the exact pictures asked for while `n` pictures of a size come; every
    // size given is taken.
    let play = |cx: &mut VisualTestContext, (pw, ph): (u32, u32), n: u32| {
        let (mut sizes, mut exact) = (Vec::new(), 0);
        for _ in 0..n {
            b.events.unbounded_send(picture(pw, ph)).unwrap();
            cx.run_until_parked();
            std::thread::sleep(Duration::from_millis(40));
            cx.executor().advance_clock(Duration::from_millis(40));
            cx.run_until_parked();
            for m in b.sent.try_iter().map(|m| serde_json::from_str::<Value>(&m).unwrap()) {
                let id = m["id"].as_u64().unwrap();
                match m["method"].as_str().unwrap() {
                    "Emulation.setDeviceMetricsOverride" => {
                        sizes.push((m["params"]["width"].as_u64().unwrap(), m["params"]["height"].as_u64().unwrap()));
                        b.events.unbounded_send(Event::Answer { id, result: Ok(json!({})) }).unwrap();
                    }
                    "Page.captureScreenshot" => {
                        exact += 1;
                        b.events.unbounded_send(Event::Shot { id, frame: None }).unwrap();
                    }
                    _ => {}
                }
            }
        }
        (sizes, exact)
    };
    // Right from the start: nothing to put right.
    play(cx, (w, h), 6);
    assert_eq!(play(cx, (w, h), 10).0, []);
    let (sizes, exact) = play(cx, (500, h - 80), 10);
    assert_eq!(sizes[..2], [(w.into(), u64::from(h) + 1), (w.into(), h.into())]);
    assert!(exact > 0, "it does not wait for a page that never stands still");
    // It is not given for ever.
    play(cx, (500, h - 80), 40);
    assert_eq!(play(cx, (500, h - 80), 10).0, []);
    // Right again, and then not: it is given again.
    play(cx, (w, h), 6);
    assert!(!play(cx, (500, h - 80), 10).0.is_empty());
}

/// A page that loads says so, or a slow one is a white window.
#[gpui::test]
fn a_page_that_loads_shows_it(cx: &mut TestAppContext) {
    let (b, cx) = Played::new("browser-loading", cx);
    assert!(cx.debug_bounds("browser-loading").is_none());
    b.say(Some("S"), "Page.frameStartedLoading", json!({ "frameId": "T" }), cx);
    assert!(cx.debug_bounds("browser-loading").is_some());
    // A frame within the page is not the page.
    b.say(Some("S"), "Page.frameStoppedLoading", json!({ "frameId": "inner" }), cx);
    assert!(cx.debug_bounds("browser-loading").is_some());
    b.say(Some("S"), "Page.frameStoppedLoading", json!({ "frameId": "T" }), cx);
    assert!(cx.debug_bounds("browser-loading").is_none());
}

/// An app that crashed ended nothing: the next one ends the browser it left, and its profile
/// goes with it. One of an app that runs stays.
#[cfg(unix)]
#[test]
fn a_browser_left_by_an_app_that_is_gone_is_ended() {
    let host = snout_host::local();
    let dir = scratch_dir("browser-left");
    let mut gone = std::process::Command::new("true").spawn().unwrap();
    gone.wait().unwrap();
    let browser = |app: u32| {
        let profile = dir.join(format!("snout-browser-{app}-x"));
        std::fs::create_dir_all(&profile).unwrap();
        let child = std::process::Command::new("sh")
            .args(["-c", "while :; do sleep 1; done", "browser"])
            .arg(format!("--user-data-dir={}", profile.display()))
            .spawn()
            .unwrap();
        (profile, child)
    };
    let (left, mut orphan) = browser(gone.id());
    let (mine, mut child) = browser(std::process::id());
    std::thread::sleep(Duration::from_millis(200));
    crate::browser::sweep(&*host, &dir);
    // Asked to end, it takes a moment to be gone. It never ends by itself.
    let start = Instant::now();
    while orphan.try_wait().unwrap().is_none() && start.elapsed() < Duration::from_secs(5) {
        std::thread::sleep(Duration::from_millis(1));
    }
    let (ended, runs) = (orphan.try_wait().unwrap().is_some(), child.try_wait().unwrap().is_none());
    for c in [&mut orphan, &mut child] {
        let _ = c.kill();
        let _ = c.wait();
    }
    let (left, mine) = (left.exists(), mine.exists());
    let _ = std::fs::remove_dir_all(&dir);
    assert!(ended && !left, "the browser of an app that is gone ends ({ended}), and its profile goes");
    assert!(runs && mine, "this app's stays");
}

/// A server of one page, and every address asked of it.
fn serve(page: &'static str) -> (u16, Arc<Mutex<Vec<String>>>) {
    let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let asked = Arc::new(Mutex::new(Vec::new()));
    let log = asked.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            let log = log.clone();
            std::thread::spawn(move || {
                let mut lines = BufReader::new(stream.try_clone().unwrap()).lines().map_while(Result::ok);
                let first = lines.next().unwrap_or_default();
                lines.take_while(|l| !l.is_empty()).for_each(drop);
                log.lock().unwrap().push(first.split(' ').nth(1).unwrap_or_default().to_owned());
                let mut stream = stream;
                let _ = write!(
                    stream,
                    "HTTP/1.1 200 OK\r\nContent-Type: text/html; charset=utf-8\r\nContent-Length: {}\r\n\
                     Connection: close\r\n\r\n{page}",
                    page.len()
                );
            });
        }
    });
    (port, asked)
}

/// Wait for `done`, letting the window and the threads work.
fn wait(what: &str, cx: &mut VisualTestContext, mut done: impl FnMut(&mut VisualTestContext) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(12);
    loop {
        cx.run_until_parked();
        cx.update(|w, _| w.refresh());
        cx.run_until_parked();
        if done(cx) {
            return;
        }
        assert!(Instant::now() < deadline, "{what}");
        std::thread::sleep(Duration::from_millis(10));
        // The window's timers keep the test's time.
        cx.executor().advance_clock(Duration::from_millis(10));
    }
}

/// With a real browser: `SNOUT_BROWSER_E2E=1 cargo test -p snout-app a_real_page`.
#[gpui::test]
fn a_real_page_is_shown_clicked_scrolled_and_typed_in(cx: &mut TestAppContext) {
    if std::env::var_os("SNOUT_BROWSER_E2E").is_none() {
        return;
    }
    cx.executor().allow_parking();
    let (port, asked) = serve(
        "<!doctype html><title>t</title><body style='margin:0;height:5000px'>\
         <input id=i style='position:fixed;left:0;top:0;width:200px;height:40px'>\
         <script>let n = 0; const tell = (w) => fetch('/' + String(n++).padStart(4, 0) + '/' + w);\
         i.oninput = () => tell('typed=' + encodeURIComponent(i.value));\
         onscroll = () => tell('scrolled=' + Math.round(scrollY));\
         onresize = () => tell('size=' + innerWidth + 'x' + innerHeight + '@' + devicePixelRatio);\
         onresize()</script>",
    );
    // As the page numbered them: they arrive in any order.
    let heard = |start: &str| {
        let mut all = asked.lock().unwrap().clone();
        all.sort();
        all.iter().filter_map(|a| a.get(5..)).filter(|a| a.starts_with(start)).map(str::to_owned).collect::<Vec<_>>()
    };
    let repo = demo_repo("browser-real");
    let (_, ws, cx) = open(cx, with_repo(&repo));
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_activity(Activity::Project, w, cx)));
    cx.update(|w, cx| ws.update(cx, |ws, cx| ws.show_tool(Tool::Browser, w, cx)));
    let browser = cx.update(|_, cx| ws.read(cx).browser.clone());
    cx.update(|w, cx| browser.update(cx, |b, cx| b.open(&port.to_string(), w, cx)));

    // The page fills its place in the window, at the screen's density, and so does its picture.
    wait("the page has the window's size", cx, |cx| {
        let Some(page) = cx.debug_bounds("browser-page") else { return false };
        let scale = cx.update(|w, _| w.scale_factor());
        let (w, h) = (f32::from(page.size.width).round(), f32::from(page.size.height).round());
        let picture = cx.update(|_, cx| browser.read(cx).picture_size());
        heard("/size=").last() == Some(&format!("/size={w}x{h}@{scale}"))
            && picture == Some(((w * scale) as u32, (h * scale) as u32))
    });
    let page = cx.debug_bounds("browser-page").unwrap();
    cx.simulate_click(page.origin + point(px(100.), px(20.)), Modifiers::none());
    cx.simulate_keystrokes("j o");
    cx.update(|w, cx| {
        browser.update(cx, |b, cx| {
            b.replace_and_mark_text_in_range(None, "~", Some(1..1), w, cx);
            b.replace_text_in_range(None, "ã", w, cx);
            b.replace_text_in_range(None, "ç", w, cx);
        })
    });
    cx.simulate_keystrokes("x backspace left left z");
    wait("the text is typed, with its accents", cx, |_| {
        heard("/typed=").last().is_some_and(|t| t == "/typed=joz%C3%A3%C3%A7")
    });
    cx.simulate_event(gpui::ScrollEvent {
        position: page.center(),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-300.))),
        ..Default::default()
    });
    wait("the page scrolls down", cx, |_| heard("/scrolled=").last().is_some_and(|s| s == "/scrolled=300"));
    // The pictures that come while it scrolls have the page's size too, not only the exact one
    // once it rests.
    let scale = cx.update(|w, _| w.scale_factor());
    let mut right = 0;
    let mut turn = 0.;
    wait("the page keeps its size while it scrolls", cx, |cx| {
        turn = if turn < 0. { 40. } else { -40. };
        cx.simulate_event(gpui::ScrollEvent {
            position: page.center(),
            delta: gpui::ScrollDelta::Pixels(point(px(0.), px(turn))),
            ..Default::default()
        });
        let size = cx.update(|_, cx| browser.read(cx).picture_size());
        let near = |taken: u32, page: gpui::Pixels| (taken as f32 - f32::from(page).round() * scale).abs() <= 2.;
        let fits = size.is_some_and(|(pw, ph)| near(pw, page.size.width) && near(ph, page.size.height));
        right = if fits { right + 1 } else { 0 };
        right > 40
    });

    // The browser goes with the window's page.
    let profile = cx.update(|_, cx| browser.read(cx).profile().map(Path::to_path_buf)).expect("a profile of its own");
    assert!(profile.is_dir());
    cx.update(|_, cx| browser.update(cx, |b, cx| b.close(cx)));
    wait("the profile is removed", cx, |_| !profile.exists());
    let _ = std::fs::remove_dir_all(repo);
}
