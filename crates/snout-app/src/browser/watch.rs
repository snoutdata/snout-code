//! Watching tests as they run: Playwright's and Cypress's own browsers, seen in the Browser
//! window. A run is told, with variables only, to let its browsers be looked at on a port of
//! this machine; the project's files and its configuration stay as they are, and what cannot
//! be watched (Firefox, WebKit) runs as ever.
//!
//! - Playwright: `snout-watch.cjs` is loaded into its workers, and gives each Chromium they
//!   launch a port, written to a folder of the run's.
//! - Cypress: `CYPRESS_REMOTE_DEBUGGING_PORT`, its own variable, for Chrome and Edge. In
//!   Electron the browser is the Cypress app itself, which takes Electron's.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::channel::mpsc::{UnboundedReceiver, unbounded};
use gpui::{App, Global, SvgRenderer};
use snout_host::{Host, HostRef};

use super::cdp::{Client, Event};
use crate::run::process::ProcessLaunch;

const HOOK: &str = include_str!("snout-watch.cjs");

/// Whether the runs that start from now on are watched.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct WatchTests(pub bool);

impl Global for WatchTests {}

pub fn on(cx: &App) -> bool {
    cx.try_global::<WatchTests>().is_some_and(|w| w.0)
}

/// Where a run's browsers are found.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Source {
    /// One browser at a time, on this port.
    Port(u16),
    /// Each browser writes its port to a file of this folder.
    Folder(PathBuf),
}

/// Make the browsers of the run `launch` starts on `host` ones that can be watched, and say
/// where they will be. None when it runs no tests in a browser we can look into, or is being
/// debugged (js-debug has the runner's variables then); it is left as it was.
pub fn prepare(host: &dyn Host, launch: &mut ProcessLaunch) -> Option<Source> {
    if launch.debug_node.is_some() {
        return None;
    }
    let var = |launch: &ProcessLaunch, name: &str| {
        let own = launch.env.iter().rev().find(|(k, _)| k == name).map(|(_, v)| v.clone());
        own.or_else(|| host.info().var(name).map(str::to_owned)).filter(|v| !v.trim().is_empty())
    };
    let set = |launch: &mut ProcessLaunch, name: &str, value: String| {
        launch.env.retain(|(k, _)| k != name);
        launch.env.push((name.to_owned(), value));
    };
    // What the variable says already stays, ours after it.
    let add = |launch: &mut ProcessLaunch, name: &str, value: String| {
        let value = var(launch, name).map_or(value.clone(), |before| format!("{before} {value}"));
        set(launch, name, value);
    };
    if let Some(browser) = var(launch, "SNOUT_CYPRESS_BROWSER").filter(|_| var(launch, "SNOUT_CYPRESS_ROOT").is_some())
    {
        let port = free_port()?;
        match browser.as_str() {
            "Firefox" => return None,
            "Electron" => add(launch, "ELECTRON_EXTRA_LAUNCH_ARGS", format!("--remote-debugging-port={port}")),
            _ => set(launch, "CYPRESS_REMOTE_DEBUGGING_PORT", port.to_string()),
        }
        return Some(Source::Port(port));
    }
    if is_playwright(launch) {
        let hook = crate::playwright::run::write_tool(host, "snout-watch", HOOK).ok()?;
        // A folder of this run's, beside the hook.
        let folder = hook.with_file_name(format!("watch-{}-{}", std::process::id(), free_port()?));
        host.create_dir_all(&folder).ok()?;
        set(launch, "SNOUT_WATCH_DIR", folder.display().to_string());
        // Quoted, for a folder with a space (`Application Support`); within the quotes a
        // backslash escapes, so Windows's become slashes.
        add(launch, "NODE_OPTIONS", format!("--require \"{}\"", hook.display().to_string().replace('\\', "/")));
        return Some(Source::Folder(folder));
    }
    None
}

/// Whether it is a run of Playwright's test runner: `cli.js test`.
fn is_playwright(launch: &ProcessLaunch) -> bool {
    let cli = |a: &String| a.replace('\\', "/").ends_with("@playwright/test/cli.js");
    launch.args.first().is_some_and(cli) && launch.args.get(1).is_some_and(|a| a == "test")
}

/// A port nothing listens on here (nor, most likely, on another host the tests run on).
fn free_port() -> Option<u16> {
    Some(std::net::TcpListener::bind(("127.0.0.1", 0)).ok()?.local_addr().ok()?.port())
}

/// A browser of the run, connected to.
pub type Found = (Client, UnboundedReceiver<Event>);

/// Find the browsers of a run as they start, until `stop`, on a thread of its own.
pub fn follow(host: HostRef, source: Source, stop: Arc<AtomicBool>, svg: SvgRenderer) -> UnboundedReceiver<Found> {
    let (tx, found) = unbounded();
    std::thread::spawn(move || {
        let mut seen: HashSet<PathBuf> = HashSet::new();
        // The browser on the one port, while it is there: a later spec may start another.
        let mut current: Option<Client> = None;
        while !stop.load(Ordering::Acquire) {
            let ports: Vec<u16> = match &source {
                Source::Port(_) if current.as_ref().is_some_and(|c| !c.closed()) => Vec::new(),
                Source::Port(port) => vec![*port],
                Source::Folder(dir) => new_ports(&*host, dir, &mut seen),
            };
            for port in ports {
                if let Ok((client, events)) = Client::connect(&*host, port, None, svg.clone()) {
                    current = Some(client.clone());
                    if tx.unbounded_send((client, events)).is_err() {
                        return;
                    }
                }
            }
            std::thread::sleep(Duration::from_millis(50));
        }
        if let Source::Folder(dir) = &source {
            let _ = host.remove_dir_all(dir);
        }
    });
    found
}

/// The ports written to `dir` since the last look.
fn new_ports(host: &dyn Host, dir: &Path, seen: &mut HashSet<PathBuf>) -> Vec<u16> {
    let mut files: Vec<PathBuf> =
        host.read_dir(dir).unwrap_or_default().into_iter().map(|e| dir.join(e.file_name())).collect();
    files.sort();
    files
        .into_iter()
        // One still being written has another name.
        .filter(|f| f.extension().is_none())
        .filter(|f| seen.insert(f.clone()))
        .filter_map(|f| host.read_to_string(&f).ok()?.trim().parse().ok())
        .collect()
}
