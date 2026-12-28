//! The Browser window: a page beside the code, and the tests' own browsers while they run.
//!
//! It is a real Chromium without a window of its own (`--headless=new`), started on the first
//! address asked for. Over its debugging protocol ([`cdp`]) it sends a picture of the page each
//! time the page changes, which [`window`] draws, and it takes the mouse and the keys. So the
//! page is drawn like the rest of the app on every system, nothing floats over the window, and
//! whoever else speaks the protocol (an agent) works on the very page that shows.
//!
//! Watching tests ([`watch`]) is the same client on a browser that Playwright or Cypress
//! started: it only looks.
//!
//! The browser has a new, empty profile each time, in the system's temporary folder: it never
//! sees the user's own browser, its logins or its history.

pub mod cdp;
pub mod keys;
pub mod watch;
pub mod window;

use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use snout_host::{Cmd, Host, Process, Stdio};

/// A browser that can show pages here.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Program {
    pub path: PathBuf,
    /// `Google Chrome`, `Chromium`.
    pub name: &'static str,
}

/// The browser to use on `host`: Chrome or Edge, which keep themselves up to date, then the
/// Chromium Playwright downloaded, then Chromium and Brave. `SNOUT_BROWSER` names another.
pub fn find(host: &dyn Host) -> Option<Program> {
    let info = host.info();
    if let Some(path) = info.var("SNOUT_BROWSER").filter(|p| !p.is_empty()) {
        return Some(Program { path: path.into(), name: "SNOUT_BROWSER" });
    }
    let playwright = || {
        let path = playwright_chromium(host, &crate::playwright::setup::browsers_dir(host))?;
        Some(Program { path, name: "Chromium" })
    };
    let first = |names: &[&'static str]| names.iter().find_map(|n| installed(host, n));
    first(&["Google Chrome", "Microsoft Edge"]).or_else(playwright).or_else(|| first(&["Chromium", "Brave Browser"]))
}

/// The program of the browser `name`, if it is installed where its installer puts it.
fn installed(host: &dyn Host, name: &'static str) -> Option<Program> {
    let info = host.info();
    let path = if info.is_mac() {
        let within = Path::new(&format!("{name}.app")).join("Contents/MacOS").join(name);
        [PathBuf::from("/Applications"), info.home.join("Applications")]
            .into_iter()
            .map(|d| d.join(&within))
            .find(|p| host.is_file(p))
    } else if info.is_windows() {
        let within = match name {
            "Google Chrome" => r"Google\Chrome\Application\chrome.exe",
            "Microsoft Edge" => r"Microsoft\Edge\Application\msedge.exe",
            "Brave Browser" => r"BraveSoftware\Brave-Browser\Application\brave.exe",
            _ => r"Chromium\Application\chrome.exe",
        };
        ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"]
            .into_iter()
            .filter_map(|v| info.var(v))
            .map(|d| Path::new(d).join(within))
            .find(|p| host.is_file(p))
    } else {
        let names: &[&str] = match name {
            "Google Chrome" => &["google-chrome", "google-chrome-stable"],
            "Microsoft Edge" => &["microsoft-edge", "microsoft-edge-stable"],
            "Brave Browser" => &["brave-browser", "brave"],
            _ => &["chromium", "chromium-browser"],
        };
        snout_host::which(host, names, &[])
    };
    path.map(|path| Program { path, name })
}

/// The newest Chromium Playwright downloaded to `cache`.
pub fn playwright_chromium(host: &dyn Host, cache: &Path) -> Option<PathBuf> {
    let mut revisions: Vec<(u64, PathBuf)> = host
        .read_dir(cache)
        .ok()?
        .into_iter()
        .filter_map(|e| {
            let revision = e.file_name().to_string_lossy().strip_prefix("chromium-")?.parse().ok()?;
            Some((revision, cache.join(e.file_name())))
        })
        .collect();
    revisions.sort_by_key(|r| std::cmp::Reverse(r.0));
    let info = host.info();
    // Its folder and its name changed over the versions.
    let within: &[&str] = if info.is_mac() {
        &[
            "chrome-mac/Chromium.app/Contents/MacOS/Chromium",
            "chrome-mac-arm64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
            "chrome-mac-x64/Google Chrome for Testing.app/Contents/MacOS/Google Chrome for Testing",
        ]
    } else if info.is_windows() {
        &["chrome-win/chrome.exe", "chrome-win64/chrome.exe"]
    } else {
        &["chrome-linux/chrome", "chrome-linux64/chrome"]
    };
    revisions.iter().flat_map(|(_, dir)| within.iter().map(move |w| dir.join(w))).find(|p| host.is_file(p))
}

/// What was typed in the address field, as an address: `localhost:3000`, `:3000` and `3000`
/// are this machine's over http, a name with a dot is a site over https. None when it is not
/// an address (there is no search here), or not one a page can be read from.
pub fn address(typed: &str) -> Option<String> {
    let typed = typed.trim();
    if typed.is_empty() || typed.contains(char::is_whitespace) {
        return None;
    }
    if typed == "about:blank" {
        return Some(typed.to_owned());
    }
    if let Some((scheme, rest)) = typed.split_once("://") {
        let known = ["http", "https"].iter().any(|s| scheme.eq_ignore_ascii_case(s));
        return (known && !rest.is_empty()).then(|| typed.to_owned());
    }
    if typed.parse::<u16>().is_ok_and(|port| port > 0) {
        return Some(format!("http://localhost:{typed}"));
    }
    if typed.starts_with(':') {
        return Some(format!("http://localhost{typed}"));
    }
    let end = typed.find(['/', '?', '#']).unwrap_or(typed.len());
    let (host, port) = match typed[..end].rsplit_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (&typed[..end], None),
    };
    if host.is_empty() || port.is_some_and(|p| p.parse::<u16>().is_err()) {
        return None;
    }
    if is_local(host) {
        return Some(format!("http://{typed}"));
    }
    // A name alone with a port is a machine of the network.
    match (host.contains('.'), port) {
        (true, _) => Some(format!("https://{typed}")),
        (false, Some(_)) => Some(format!("http://{typed}")),
        (false, None) => None,
    }
}

fn is_local(host: &str) -> bool {
    host.eq_ignore_ascii_case("localhost")
        || host.to_ascii_lowercase().ends_with(".localhost")
        || host.parse::<std::net::Ipv4Addr>().is_ok_and(|ip| ip.is_loopback() || ip.is_private() || ip.is_unspecified())
}

/// How the folder of a browser's profile is named: with the app's process id, so a later start
/// knows which ones an app that is gone left.
const PROFILE: &str = "snout-browser-";

/// A browser started for the window. It ends, and its profile goes, when this is dropped.
pub struct Launched {
    child: Option<Box<dyn Process>>,
    profile: Option<tempfile::TempDir>,
    pub port: u16,
    /// Where the browser itself answers: `/devtools/browser/<id>`.
    pub path: String,
}

/// Start `program` on this machine for a page of `size`, on a screen of `scale` device pixels
/// to one. Waits until it answers, so not on the UI thread.
pub fn launch(program: &Program, size: (u32, u32), scale: f32) -> Result<Launched, String> {
    let host = snout_host::local();
    stop_leftovers();
    let profile = tempfile::Builder::new()
        .prefix(&format!("{PROFILE}{}-", std::process::id()))
        .tempdir()
        .map_err(|e| e.to_string())?;
    let cmd = Cmd::new(&program.path)
        .args(arguments(profile.path(), size, scale))
        .stdin(Stdio::Null)
        .stdout(Stdio::Null)
        .stderr(Stdio::Null)
        .group();
    let child = host
        .spawn(&cmd)
        .map_err(|e| t!("run-did-not-start", program = program.path.display().to_string(), e = e.to_string()))?;
    let answers = profile.path().join("DevToolsActivePort");
    let mut launched = Launched { child: Some(child), profile: Some(profile), port: 0, path: String::new() };
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        // Two lines: the port, and the browser's path.
        let text = std::fs::read_to_string(&answers).unwrap_or_default();
        if let Some((port, path)) = text.split_once('\n')
            && let Ok(port) = port.trim().parse()
            && !path.trim().is_empty()
        {
            launched.port = port;
            launched.path = path.trim().to_owned();
            return Ok(launched);
        }
        let ended = launched.child.as_mut().is_some_and(|c| !matches!(c.try_wait(), Ok(None)));
        if ended || Instant::now() > deadline {
            return Err(t!("browser-did-not-answer", name = program.name));
        }
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn arguments(profile: &Path, (width, height): (u32, u32), scale: f32) -> Vec<String> {
    let mut out = vec![
        "--headless=new".to_owned(),
        format!("--user-data-dir={}", profile.display()),
        "--remote-debugging-port=0".to_owned(),
        format!("--window-size={width},{height}"),
        // The page is drawn at the screen's own density. Asked for later, over the protocol, the
        // page believes it but the pictures stay at one pixel to one: blurred on such a screen.
        format!("--force-device-scale-factor={scale}"),
    ];
    out.extend(
        [
            "--no-first-run",
            "--no-default-browser-check",
            "--disable-background-networking",
            "--disable-component-update",
            "--disable-sync",
            "--disable-extensions",
            // The profile holds nothing worth the system's keychain, which would ask for it.
            "--password-store=basic",
            "--use-mock-keychain",
            "about:blank",
        ]
        .map(str::to_owned),
    );
    out
}

/// End the browsers that apps no longer running left on this machine (one that crashed ended
/// nothing), and remove their profiles. Not on the UI thread.
pub fn stop_leftovers() {
    sweep(&*snout_host::local(), &std::env::temp_dir());
}

/// [`stop_leftovers`], for the profiles in `dir`.
pub(crate) fn sweep(host: &dyn Host, dir: &Path) {
    let left: Vec<PathBuf> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|entry| {
            let name = entry.file_name();
            let app = name.to_str().and_then(|n| n.strip_prefix(PROFILE)?.split('-').next()?.parse::<u32>().ok());
            app.is_some_and(|pid| pid != std::process::id() && !host.process_alive(pid))
        })
        .map(|entry| entry.path())
        .collect();
    if left.is_empty() {
        return;
    }
    // The browser first: without its profile there would be nothing left to know it by.
    let theirs: Vec<String> = left.iter().map(|p| format!("--user-data-dir={}", p.display())).collect();
    let browsers: Vec<(u32, u64)> = host
        .processes(false)
        .unwrap_or_default()
        .into_iter()
        .filter(|p| p.cmd.iter().any(|a| theirs.contains(a)))
        .map(|p| (p.pid, p.start))
        .collect();
    host.stop_processes(&browsers, Duration::from_secs(2));
    for profile in left {
        let _ = std::fs::remove_dir_all(profile);
    }
}

impl Launched {
    pub fn pid(&self) -> Option<u32> {
        self.child.as_ref().and_then(|c| c.pid())
    }
}

impl Drop for Launched {
    fn drop(&mut self) {
        let (mut child, profile) = (self.child.take(), self.profile.take());
        // Asked here, not on the thread: the app may be on its way out, and the thread with it.
        if let Some(child) = &mut child {
            let _ = child.terminate();
        }
        // Off the UI thread: the profile can go only once the browser has let go of it.
        std::thread::spawn(move || {
            if let Some(mut child) = child {
                let deadline = Instant::now() + Duration::from_secs(2);
                while matches!(child.try_wait(), Ok(None)) && Instant::now() < deadline {
                    std::thread::sleep(Duration::from_millis(20));
                }
                if matches!(child.try_wait(), Ok(None)) {
                    let _ = child.kill();
                    let _ = child.wait();
                }
            }
            drop(profile);
        });
    }
}
