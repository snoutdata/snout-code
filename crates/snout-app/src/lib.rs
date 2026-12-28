//! SnoutCode on GPUI and GPUI Kit: an activity bar, docks, and the Git Panel.

// First, so that `t!` is there for every module after it.
#[macro_use]
pub mod i18n;

pub mod agents;
pub mod art;
pub mod background;
pub mod branch_popup;
pub mod browser;
pub mod claude_ide;
pub mod commit_tab;
pub mod components;
pub mod console;
pub mod core_text;
pub mod credentials;
pub mod credentials_view;
pub mod cypress;
pub mod dialogs;
pub mod drag_select;
pub mod editing;
pub mod editor;
pub mod error_reports;
pub mod external_terminal;
pub mod files;
pub mod find_in_files;
pub mod git_view;
pub mod glyphs;
pub mod host;
pub mod icons;
pub mod jstest;
pub mod keymap;
pub mod lang;
pub mod look;
pub mod menu_bar;
pub mod menu_icons;
pub mod menus;
pub mod model;
pub mod new_project;
pub mod panels;
pub mod platform;
pub mod playwright;
pub mod processes;
pub mod project_kind;
pub mod project_model;
pub mod project_settings;
pub mod project_view;
pub mod projects;
pub mod remote;
pub mod run;
pub mod search;
pub mod settings;
pub mod settings_json;
pub mod settings_view;
pub mod splash;
pub mod spring;
pub mod startup;
pub mod status;
pub mod structure;
pub mod system_open;
pub mod tabs;
pub mod theme;
pub mod tool_windows;
pub mod tour;
pub mod ui;
pub mod updates;
pub mod welcome;
pub mod window_place;
pub mod workspace;
pub mod wsl;

#[cfg(test)]
mod angular_tests;
#[cfg(test)]
mod autosave_tests;
#[cfg(test)]
mod blame_tests;
#[cfg(test)]
mod browser_tests;
#[cfg(test)]
mod code_tests;
#[cfg(test)]
mod commit_tab_tests;
#[cfg(test)]
mod conflict_tests;
#[cfg(test)]
mod fix_tests;
#[cfg(test)]
mod island_tests;
#[cfg(test)]
mod java_tools_tests;
#[cfg(test)]
mod jstest_tests;
#[cfg(test)]
mod lang_tests;
#[cfg(test)]
mod maven_tests;
#[cfg(test)]
mod node_tests;
#[cfg(test)]
mod playwright_tests;
#[cfg(test)]
mod project_kind_tests;
#[cfg(test)]
mod project_settings_tests;
#[cfg(test)]
mod project_tests;
#[cfg(test)]
mod quit_tests;
#[cfg(test)]
mod run_tests;
#[cfg(test)]
mod session_tests;
#[cfg(test)]
mod settings_json_tests;
#[cfg(test)]
mod spring_tests;
#[cfg(test)]
mod tests;
#[cfg(test)]
mod tool_window_tests;

use gpui::{App, AppContext as _, Bounds, Entity, WindowBounds, WindowOptions, px, size};

use crate::model::Model;
use crate::settings::{Settings, Store};

/// The typefaces the app carries: Inter for the interface (SIL Open Font License 1.1, see
/// `assets/fonts/inter/OFL.txt`) and Hack for code.
const FONTS: [&[u8]; 5] = [
    include_bytes!("../assets/fonts/inter/Inter-Regular.ttf"),
    include_bytes!("../assets/fonts/inter/Inter-Medium.ttf"),
    include_bytes!("../assets/fonts/inter/Inter-SemiBold.ttf"),
    include_bytes!("../assets/fonts/inter/Inter-Italic.ttf"),
    epaint_default_fonts::HACK_REGULAR,
];

/// Everything the app needs before its first window: the look, the Kit, keys, menus.
pub fn init(settings: &Settings, cx: &mut App) {
    init_look(settings, cx);
    init_kit(settings, cx);
    install_menus(settings, cx);
}

/// What the splash needs to paint: the typefaces and the palette (not the Kit).
pub fn init_look(settings: &Settings, cx: &mut App) {
    if let Err(e) = cx.text_system().add_fonts(FONTS.map(std::borrow::Cow::Borrowed).to_vec()) {
        eprintln!("Could not load the fonts: {e}");
    }
    theme::set_fonts(settings, cx);
    theme::preset(settings.colors, settings.theme, cx);
}

/// What the main window needs: the Kit and its theme, the keys, the languages, the actions.
pub fn init_kit(settings: &Settings, cx: &mut App) {
    gpui_component::init(cx);
    startup::mark("kit ready");
    theme::apply(settings.colors, settings.theme, None, cx);
    keymap::init(&settings.keymap, cx);
    editor::register_languages();
    workspace::app_actions(cx);
}

/// The menu bar. The app puts it up once its window has painted (see [`after_first_paint`]):
/// its first install is slow (AppKit loads the items' images).
pub fn install_menus(settings: &Settings, cx: &mut App) {
    let bar = menus::bar(settings, &model::recent_projects(settings), &remote::recents(cx).projects, &[]);
    menu_icons::install(bar, cx);
}

/// The model over the settings in `store`, opening `open` (a path from the command line).
pub fn model(store: Option<Store>, open: Option<std::path::PathBuf>, cx: &mut App) -> Entity<Model> {
    let settings = store.as_ref().map(Store::load).unwrap_or_default();
    model_with(store, settings, open, cx)
}

/// The model over `settings` (read from `store`), opening `open`. The project's repository
/// opens off the UI thread: nothing here waits for Git.
fn model_with(
    store: Option<Store>,
    settings: Settings,
    open: Option<std::path::PathBuf>,
    cx: &mut App,
) -> Entity<Model> {
    let model = cx.new(|cx| Model::new(settings, store, cx));
    if let Some(path) = open {
        model.update(cx, |m, cx| {
            m.open_arg(&path, cx);
            m.persist();
            cx.notify();
        });
    }
    model
}

/// The model of a start that shows files on their own: the project last open stays remembered
/// for the next start, but does not open, and `open` goes to a tab whatever repository it is in.
fn model_for_files(store: Option<Store>, settings: Settings, open: &std::path::Path, cx: &mut App) -> Entity<Model> {
    let model = model_unopened(store, settings, cx);
    model.update(cx, |m, cx| {
        m.files_alone = true;
        m.open_in_window(open, cx);
    });
    model
}

/// The model of a window opened on the folder `project`: it is the project from the start, so
/// the tabs of the project last open never show in it. It is remembered once it opens; a
/// folder that cannot be leaves the one before remembered.
pub fn model_on(store: Option<Store>, project: std::path::PathBuf, cx: &mut App) -> Entity<Model> {
    let mut settings = store.as_ref().map(Store::load).unwrap_or_default();
    let before = settings.current.replace(project);
    let model = cx.new(|cx| Model::new(settings, store, cx));
    model.update(cx, |m, _| m.settings.current = before);
    model
}

/// The model of a start that does not open the project last open, which stays remembered
/// for the next start.
fn model_unopened(store: Option<Store>, mut settings: Settings, cx: &mut App) -> Entity<Model> {
    let current = settings.current.take();
    let model = cx.new(|cx| Model::new(settings, store, cx));
    model.update(cx, |m, _| m.settings.current = current);
    model
}

/// Start the app: one window on the saved repositories.
pub fn run() {
    // A run that macOS's crash reporter should not hear about starts under this program.
    #[cfg(target_os = "macos")]
    if std::env::var_os(run::quiet_crash::ENV).is_some() {
        run::quiet_crash::run();
    }
    startup::mark("main");
    startup::init_log();
    startup::install_panic_log();
    // ssh runs this program to ask for a password or a passphrase (see `remote::askpass`).
    if std::env::var_os(snout_remote::ASKPASS_ENV).is_some() {
        remote::askpass::run();
        return;
    }
    // A quitting app hands its processes to this program again, run as the reaper.
    if std::env::var_os(workspace::quit::REAP_ENV).is_some() {
        workspace::quit::reap();
        return;
    }
    // An update starts this program to check a new build, to put it in place, or finds one going on.
    if updates::run_helper_mode() {
        return;
    }
    platform::app_started();
    run::quiet_crash::enable();
    let open: Vec<std::path::PathBuf> = std::env::args_os().skip(1).map(Into::into).collect();
    let app = gpui_platform::application().with_assets(gpui_kit_assets::AllAssets);
    // What the system asks to open, from before the first window on.
    let (asked, requests) = futures::channel::mpsc::unbounded::<Vec<String>>();
    platform::offer_open_service(asked.clone());
    app.on_open_urls(move |urls| {
        let _ = asked.unbounded_send(urls.into_iter().map(platform::file_url).collect());
    });
    app.run(move |cx: &mut App| {
        startup::mark("app running");
        startup::watch_ui_thread(cx);
        // The workspace's host, made here: this thread is the UI thread.
        cx.set_global(host::HostGlobal(snout_host::from_env()));
        // Quitting hides the app and exits it (the tests keep their process).
        cx.set_global(workspace::quit::RealQuit);
        // The quick tour shows the first project round (never in the tests).
        cx.set_global(tour::AutoStart);
        let store = Store::for_user();
        let settings = store.as_ref().map(Store::load).unwrap_or_default();
        // Panics are reported from here on, while the setting allows.
        error_reports::init(settings.error_reports);
        // The interface's language, before anything is drawn (the tests stay in English).
        i18n::select(settings.language);
        // The splash first, with no more than it needs to paint: everything else waits until
        // it shows, so nothing holds up the first window.
        init_look(&settings, cx);
        let splash = splash::open(cx);
        startup::mark("splash opened");
        quit_on_signals(cx);
        // One window is the app: closing it quits, so the engines stop with it rather than
        // run on behind an app with no window to show.
        cx.set_quit_mode(gpui::QuitMode::LastWindowClosed);
        // Language servers start in the app (tests opt in).
        cx.set_global(lang::hub::LangEnabled(true));
        // So does the server Claude Code connects to (tests use a scratch folder).
        if let Some(lock_dir) = claude_ide::lockfile::default_dir(&*host::host(cx)) {
            cx.set_global(claude_ide::IdeConfig { lock_dir });
        }
        splash::once_shown(splash, cx, move |splash, cx| {
            startup::mark("splash shown");
            init_kit(&settings, cx);
            open_main(store, settings, open, requests, splash, cx);
        });
    });
}

/// SIGTERM, SIGINT and SIGHUP quit the app as ⌘Q does once answered, without asking about
/// unsaved tabs: the window goes and the engines (and with them jdtls, the Gradle runs and
/// the programs being run or debugged) are stopped rather than left behind. A second signal
/// while that runs ends the app at once.
fn quit_on_signals(cx: &mut App) {
    use std::sync::atomic::{AtomicBool, Ordering};
    static SIGNALLED: AtomicBool = AtomicBool::new(false);
    extern "C" fn on_signal(_: libc::c_int) {
        if SIGNALLED.swap(true, Ordering::SeqCst) {
            // SAFETY: `_exit` is async-signal-safe.
            unsafe { libc::_exit(130) };
        }
    }
    #[cfg(unix)]
    let signals = [libc::SIGTERM, libc::SIGINT, libc::SIGHUP];
    // Windows: Ctrl+C in the console the app was started from (a C runtime signal).
    #[cfg(not(unix))]
    let signals = [libc::SIGTERM, libc::SIGINT];
    for signal in signals {
        // SAFETY: the handler only touches an atomic, or calls `_exit`.
        unsafe { libc::signal(signal, on_signal as *const () as libc::sighandler_t) };
    }
    cx.spawn(async move |cx| {
        loop {
            cx.background_executor().timer(std::time::Duration::from_millis(100)).await;
            if SIGNALLED.load(Ordering::SeqCst) {
                eprintln!("Quitting on a signal");
                cx.update(workspace::quit::quit_from_signal);
                return;
            }
        }
    })
    .detach();
}

/// The main window, on the project last open; the splash closes, and the heavy work starts,
/// once it has painted.
fn open_main(
    store: Option<Store>,
    settings: Settings,
    mut open: Vec<std::path::PathBuf>,
    mut requests: futures::channel::mpsc::UnboundedReceiver<Vec<String>>,
    splash: Option<gpui::WindowHandle<splash::Splash>>,
    cx: &mut App,
) {
    use futures::StreamExt as _;
    startup::mark("opening the main window");
    remote::init(store.clone(), cx);
    // Open With starts the app and says what to open while it is starting.
    while let Ok(urls) = requests.try_recv() {
        open.extend(urls.iter().filter_map(|url| system_open::path_of_url(url)));
    }
    let alone = system_open::opens_files_alone(&open);
    // The app quit on a remote project: it opens that again, over a new connection, once the
    // window has painted. The project open last on this machine stays remembered, unopened.
    let restore = remote::to_restore(!open.is_empty(), cx);
    let mut open = open.into_iter();
    let first = open.next();
    let model = match first.as_deref() {
        Some(file) if alone => model_for_files(store, settings, file, cx),
        _ if restore.is_some() => model_unopened(store, settings, cx),
        _ => model_with(store, settings, first, cx),
    };
    if open_window_restoring(model.clone(), splash, restore, cx).is_none() {
        cx.quit();
        return;
    }
    cx.activate(true);
    model.update(cx, |m, cx| open.for_each(|path| m.open_in_window(&path, cx)));
    cx.spawn(async move |cx| {
        while let Some(urls) = requests.next().await {
            cx.update(|cx| {
                model.update(cx, |m, cx| {
                    urls.iter().filter_map(|url| system_open::path_of_url(url)).for_each(|p| m.open_in_window(&p, cx));
                });
                cx.activate(true);
            });
        }
    })
    .detach();
}

/// A main window on `model`. What can wait waits until the window has painted (see
/// [`after_first_paint`]); `splash` closes then.
pub fn open_window(
    model: Entity<Model>,
    splash: Option<gpui::WindowHandle<splash::Splash>>,
    cx: &mut App,
) -> Option<gpui::AnyWindowHandle> {
    open_window_restoring(model, splash, None, cx)
}

/// [`open_window`], then, once it has painted, the remote project `restore` opened again.
fn open_window_restoring(
    model: Entity<Model>,
    splash: Option<gpui::WindowHandle<splash::Splash>>,
    restore: Option<remote::RemoteProject>,
    cx: &mut App,
) -> Option<gpui::AnyWindowHandle> {
    let mut bounds = Bounds::centered(None, size(px(1400.), px(900.)), cx);
    let min = size(px(800.), px(500.));
    // Where the window was last time, if that is still on a screen.
    let screens: Vec<_> = cx.displays().iter().map(|d| d.bounds()).collect();
    let mut window_bounds = window_place::dir(model.read(cx), cx)
        .and_then(|dir| window_place::load(&dir))
        .and_then(|p| p.bounds(&screens, min))
        .unwrap_or(WindowBounds::Windowed(bounds));
    // Where to put the window instead (`x,y`), for runs driven from a script.
    if let Some((x, y)) = std::env::var("SNOUT_WINDOW_ORIGIN")
        .ok()
        .and_then(|v| v.split_once(',').and_then(|(x, y)| Some((x.trim().parse().ok()?, y.trim().parse().ok()?))))
    {
        bounds.origin = gpui::point(px(x), px(y));
        window_bounds = WindowBounds::Windowed(bounds);
    }
    let opened = cx.open_window(
        WindowOptions {
            window_bounds: Some(window_bounds),
            window_min_size: Some(min),
            // The app draws the title bar; the window buttons sit in it, centred.
            titlebar: Some(gpui::TitlebarOptions {
                traffic_light_position: Some(gpui::point(px(13.), px(13.))),
                ..gpui_component::TitleBar::title_bar_options()
            }),
            window_decorations: platform::window_decorations(),
            app_id: Some(platform::APP_ID.to_owned()),
            ..gpui_component::TitleBar::window_options()
        },
        |window, cx| {
            startup::mark("main window opened");
            still_without_gpu(window, cx);
            let view = cx.new(|cx| workspace::Workspace::new(model, window, cx));
            view.update(cx, |ws, _| ws.hold_menus());
            // A window's first frame is drawn as it opens and shown at the next frame; what
            // runs at the frame after that runs once it is on the screen.
            let painted = view.clone();
            window.on_next_frame(move |window, _| {
                window.on_next_frame(move |window, cx| {
                    startup::mark("main window painted");
                    if let Some(splash) = splash {
                        let _ = splash.update(cx, |_, window, _| window.remove_window());
                    }
                    after_first_paint(&painted, cx);
                    if let Some(p) = restore {
                        painted.update(cx, |ws, cx| ws.restore_remote(p, window, cx));
                    }
                })
            });
            cx.new(|cx| gpui_component::Root::new(view, window, cx))
        },
    );
    match opened {
        Ok(handle) => Some(handle.into()),
        Err(e) => {
            eprintln!("Could not open the window: {e}");
            None
        }
    }
}

/// Holds the sparks and sliding bars still when the window draws on the CPU (a VM, a remote
/// desktop): each animated frame repaints the whole window, which there costs most of a core.
pub fn still_without_gpu(window: &gpui::Window, cx: &mut App) {
    if window.gpu_specs().is_some_and(|g| g.is_software_emulated) {
        cx.set_reduce_motion(true);
    }
}

/// The work a main window leaves until it has painted: the menu bar, and the background
/// fetch. (The language servers, and with them the engine and the build tools' sync, start
/// from the window's first frame; the repository opens off the UI thread from the start.)
pub fn after_first_paint(ws: &Entity<workspace::Workspace>, cx: &mut App) {
    ws.update(cx, |ws, cx| ws.release_menus(cx));
    startup::mark("menus installed");
    let model = ws.read(cx).model.clone();
    updates::start(&model, cx);
    // SNOUT_NO_FETCH=1 keeps the app from fetching on its own (a read only look at a
    // repository).
    if std::env::var_os("SNOUT_NO_FETCH").is_none() {
        let model = ws.read(cx).model.clone();
        let every = std::time::Duration::from_secs(model.read(cx).settings.fetch_minutes.max(1) * 60);
        model.update(cx, |m, cx| m.start_background_fetch(every, cx));
    }
}
