//! The Browser window against real browsers, in the real app rendered offscreen: a page opened
//! in it, then a real run of Playwright's tests or Cypress's watched in it. Shoots each.
//!
//! Needs an installed project, so it runs only when asked:
//!
//! ```text
//! SNOUT_E2E_WATCH=<a project with Playwright or Cypress installed, its server running>
//! SNOUT_E2E_PAGE=<the address of a page to open first>
//! SNOUT_SCREENSHOT=<where the frames go>
//! cargo test -p snout-app --test screenshots
//! ```

use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui::{AppContext as _, HeadlessAppContext, px, size};
use snout_app::browser::watch::WatchTests;
use snout_app::playwright::run::Scope;
use snout_app::settings::{Settings, ThemeChoice};
use snout_app::workspace::{Tool, Workspace};

pub fn run(project: PathBuf, page: Option<String>, out: PathBuf) {
    std::fs::create_dir_all(&out).unwrap();
    let mut cx = HeadlessAppContext::with_platform(
        gpui_platform::current_platform(true).text_system(),
        Arc::new(gpui_kit_assets::AllAssets),
        gpui_platform::current_headless_renderer,
    );
    let settings = Settings {
        theme: ThemeChoice::Light,
        repos: vec![project.clone()],
        current: Some(project.clone()),
        ..Settings::default()
    };
    cx.update(|cx| snout_app::init(&settings, cx));
    let model = cx.update(|cx| cx.new(|cx| snout_app::model::Model::new(settings, None, cx)));
    let mut ws = None;
    let handle = cx
        .open_window(size(px(1400.), px(900.)), |window, cx| {
            let view = cx.new(|cx| Workspace::new(model, window, cx));
            ws = Some(view.clone());
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        })
        .unwrap();
    let ws = ws.unwrap();
    cx.allow_parking();
    let window: gpui::AnyWindowHandle = handle.into();
    let browser = cx.update(|cx| ws.read(cx).browser.clone());
    let tests = cx.update(|cx| ws.read(cx).pw_tests.clone());

    let draw = |cx: &mut HeadlessAppContext| {
        cx.update_window(window, |_, window, cx| {
            window.refresh();
            window.draw(cx).clear(cx);
        })
        .unwrap();
    };
    let shoot = |cx: &mut HeadlessAppContext, name: &str| {
        draw(cx);
        cx.capture_screenshot(window).expect("offscreen rendering").save(out.join(format!("{name}.png"))).unwrap();
        println!("e2e: {name}");
    };
    let wait = |cx: &mut HeadlessAppContext, what: &str, done: &mut dyn FnMut(&mut HeadlessAppContext) -> bool| {
        let start = Instant::now();
        while !done(cx) {
            assert!(start.elapsed() < Duration::from_secs(50), "e2e: timed out waiting for {what}");
            cx.run_until_parked();
            cx.advance_clock(Duration::from_millis(16));
            // The browser's pictures are taken as the window draws them.
            draw(cx);
            std::thread::sleep(Duration::from_millis(8));
        }
        println!("e2e: {what} after {:?}", start.elapsed());
    };
    let name = project.file_name().unwrap().to_string_lossy().into_owned();

    if let Some(page) = page {
        cx.update_window(window, |_, window, cx| {
            ws.update(cx, |ws, cx| ws.show_tool(Tool::Browser, window, cx));
        })
        .unwrap();
        shoot(&mut cx, &format!("{name}-0-empty"));
        cx.update_window(window, |_, window, cx| browser.update(cx, |b, cx| b.open(&page, window, cx))).unwrap();
        wait(&mut cx, "the page", &mut |cx| cx.update(|cx| browser.read(cx).picture_size().is_some()));
        let settled = Instant::now();
        wait(&mut cx, "the page to settle", &mut |_| settled.elapsed() > Duration::from_millis(1200));
        shoot(&mut cx, &format!("{name}-1-page"));
    }

    cx.update(|cx| cx.set_global(WatchTests(true)));
    let cypress = !project.join("node_modules/@playwright/test").exists();
    if cypress {
        wait(&mut cx, "Cypress to be found", &mut |cx| cx.update(|cx| tests.read(cx).cypress_suite(cx).is_some()));
    }
    cx.update(|cx| {
        tests.update(cx, |t, cx| match t.cypress_suite(cx).filter(|_| cypress) {
            Some(suite) => t.start_in(suite, Scope::All, cx),
            None => t.start_playwright(Scope::All, cx),
        })
    });
    let live = |cx: &mut HeadlessAppContext| cx.update(|cx| browser.read(cx).watching());
    wait(&mut cx, "a test's page to show", &mut |cx| live(cx).iter().any(|(url, seen)| *seen && url.contains("http")));
    wait(&mut cx, "a test to run", &mut |cx| {
        cx.update(|cx| tests.read(cx).run(cx).is_some_and(|r| r.counts().running + r.counts().done > 0))
    });
    let running = Instant::now();
    wait(&mut cx, "it to get going", &mut |_| running.elapsed() > Duration::from_millis(900));
    println!("e2e: watching {:?}", live(&mut cx));
    shoot(&mut cx, &format!("{name}-2-watching"));
    wait(&mut cx, "the run to end", &mut |cx| {
        cx.update(|cx| tests.read(cx).run(cx).is_some() && !tests.read(cx).running(cx))
    });
    let counts = cx.update(|cx| tests.read(cx).run(cx).unwrap().counts());
    println!("e2e: {counts:?}");
    shoot(&mut cx, &format!("{name}-3-after"));
    assert!(counts.total > 0 && counts.done == counts.total && counts.failed == 0, "e2e: the tests pass, watched");
}
