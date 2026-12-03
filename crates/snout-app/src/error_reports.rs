//! Error reports: a panic, its message and backtrace, goes to Sentry, so a crash on someone's
//! machine reaches us. Only an official build reports (or any build with `SNOUT_ERROR_REPORTS=1`,
//! to try it out), and only while Settings ▸ Appearance ▸ Send error reports is on, which it is by
//! default. A report carries no host name and no IP address, and the home folder in a message is
//! written `~`. The panic is still written to `panic.log` (see `startup`) as before.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicBool, Ordering};

const DSN: &str = "https://43a2fe11d7125d643dc9b2fea573c096@o4511510463381504.ingest.us.sentry.io/4512534491430912";

/// Set to `1`, a build that is not official reports too (to see a report arrive).
pub const ENV: &str = "SNOUT_ERROR_REPORTS";

/// What the setting says now: reports are dropped while it is off.
static ENABLED: AtomicBool = AtomicBool::new(false);
/// The Sentry client, kept for the life of the process (a panic sends its report at once).
static GUARD: OnceLock<sentry::ClientInitGuard> = OnceLock::new();

fn reporting_build() -> bool {
    crate::updates::OFFICIAL_BUILD || std::env::var(ENV).is_ok_and(|v| v == "1")
}

/// Start reporting, as the setting `on` says. Call once, with the settings loaded.
pub fn init(on: bool) {
    set_enabled(on);
    if !reporting_build() || GUARD.get().is_some() {
        return;
    }
    let home = std::env::var_os(if cfg!(windows) { "USERPROFILE" } else { "HOME" })
        .map(|h| h.to_string_lossy().into_owned())
        .filter(|h| h.len() > 1);
    let options = sentry::ClientOptions::new()
        .release(concat!("snout-code@", env!("CARGO_PKG_VERSION")))
        .environment(if crate::updates::OFFICIAL_BUILD { "production" } else { "development" })
        .send_default_pii(false)
        .before_send(move |event| ENABLED.load(Ordering::Relaxed).then(|| scrub(event, home.as_deref())));
    let guard = sentry::init((DSN, options));
    let _ = GUARD.set(guard);
}

/// The setting changed.
pub fn set_enabled(on: bool) {
    ENABLED.store(on, Ordering::Relaxed);
}

/// `event` without the machine's name, and with the home folder in its texts written `~`.
fn scrub(mut event: sentry::protocol::Event<'static>, home: Option<&str>) -> sentry::protocol::Event<'static> {
    event.server_name = None;
    if let Some(home) = home {
        let tidy = |s: &mut String| {
            if s.contains(home) {
                *s = s.replace(home, "~");
            }
        };
        if let Some(m) = &mut event.message {
            tidy(m);
        }
        for value in event.exception.values.iter_mut().filter_map(|e| e.value.as_mut()) {
            tidy(value);
        }
    }
    event
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_report_names_no_machine_and_no_home_folder() {
        let mut event = sentry::protocol::Event {
            server_name: Some("ada-macbook".into()),
            message: Some("cannot read /Users/ada/work/app/build.gradle".into()),
            ..Default::default()
        };
        event.exception.values.push(sentry::protocol::Exception {
            ty: "panic".into(),
            value: Some("index out of bounds in /Users/ada/x".into()),
            ..Default::default()
        });
        let event = scrub(event, Some("/Users/ada"));
        assert_eq!(event.server_name, None);
        assert_eq!(event.message.as_deref(), Some("cannot read ~/work/app/build.gradle"));
        assert_eq!(event.exception.values[0].value.as_deref(), Some("index out of bounds in ~/x"));
    }
}
