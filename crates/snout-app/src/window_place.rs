//! Where the main window was when the app last saved its layout (`window.json`), so the next
//! start opens it there again.

use std::path::{Path, PathBuf};

use gpui::{App, Bounds, Pixels, Size, WindowBounds, point, px, size};
use serde::{Deserialize, Serialize};

/// The window as saved: its bounds when not maximised or full screen, and which of the three
/// it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Placement {
    pub x: f32,
    pub y: f32,
    pub width: f32,
    pub height: f32,
    pub state: State,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum State {
    #[default]
    Windowed,
    Maximized,
    Fullscreen,
}

/// How much of the window's top strip (its title bar) must be on a screen to open it there.
const ON_SCREEN: (f32, f32) = (100., 20.);
const TITLE_STRIP: f32 = 40.;

impl Placement {
    pub fn of(bounds: WindowBounds) -> Self {
        let (b, state) = match bounds {
            WindowBounds::Windowed(b) => (b, State::Windowed),
            WindowBounds::Maximized(b) => (b, State::Maximized),
            WindowBounds::Fullscreen(b) => (b, State::Fullscreen),
        };
        Self {
            x: f32::from(b.origin.x),
            y: f32::from(b.origin.y),
            width: f32::from(b.size.width),
            height: f32::from(b.size.height),
            state,
        }
    }

    pub fn window_bounds(&self) -> WindowBounds {
        let b = Bounds { origin: point(px(self.x), px(self.y)), size: size(px(self.width), px(self.height)) };
        match self.state {
            State::Windowed => WindowBounds::Windowed(b),
            State::Maximized => WindowBounds::Maximized(b),
            State::Fullscreen => WindowBounds::Fullscreen(b),
        }
    }

    /// The bounds to open the window with, no smaller than `min`, or none when its title bar
    /// would be on none of `screens` (a monitor unplugged since).
    pub fn bounds(&self, screens: &[Bounds<Pixels>], min: Size<Pixels>) -> Option<WindowBounds> {
        if !(self.width > 0. && self.height > 0.) {
            return None;
        }
        let at_least = Self {
            width: self.width.max(f32::from(min.width)),
            height: self.height.max(f32::from(min.height)),
            ..*self
        };
        let b = at_least.window_bounds().get_bounds();
        let strip = Bounds { origin: b.origin, size: size(b.size.width, px(TITLE_STRIP)) };
        let shown = screens.iter().any(|s| {
            let i = s.intersect(&strip);
            f32::from(i.size.width) >= ON_SCREEN.0 && f32::from(i.size.height) >= ON_SCREEN.1
        });
        shown.then(|| at_least.window_bounds())
    }
}

/// The window's bounds `now`, keeping the size to go back to from `before` while it is
/// maximised or full screen: on X11 those report the screen-filling size instead.
pub fn keep_restore(before: Option<WindowBounds>, now: WindowBounds) -> WindowBounds {
    match (before, now) {
        (Some(before), WindowBounds::Maximized(_)) => WindowBounds::Maximized(before.get_bounds()),
        (Some(before), WindowBounds::Fullscreen(_)) => WindowBounds::Fullscreen(before.get_bounds()),
        _ => now,
    }
}

fn file(dir: &Path) -> PathBuf {
    dir.join("window.json")
}

pub fn load(dir: &Path) -> Option<Placement> {
    std::fs::read_to_string(file(dir)).ok().and_then(|t| serde_json::from_str(&t).ok())
}

pub fn save(dir: &Path, p: Placement) {
    if load(dir) == Some(p) {
        return;
    }
    let _ = std::fs::create_dir_all(dir);
    if let Ok(text) = serde_json::to_string_pretty(&p) {
        let _ = std::fs::write(file(dir), text);
    }
}

/// The app's own folder, the same for this machine's window and a remote one (whose settings
/// are kept apart, per host); none when nothing is saved (tests).
pub fn dir(model: &crate::model::Model, cx: &App) -> Option<PathBuf> {
    match cx.try_global::<crate::remote::Remote>().and_then(|r| r.main_store.as_ref()) {
        Some(store) => Some(store.dir()),
        None => model.support_dir(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn screen(x: f32, y: f32, w: f32, h: f32) -> Bounds<Pixels> {
        Bounds { origin: point(px(x), px(y)), size: size(px(w), px(h)) }
    }

    const MIN: Size<Pixels> = Size { width: px(800.), height: px(500.) };

    #[test]
    fn a_window_saved_on_a_screen_opens_there_again_as_it_was() {
        let screens = [screen(0., 0., 2560., 1440.)];
        let win = Placement { x: 100., y: 80., width: 1600., height: 1000., state: State::Windowed };
        let b = screen(100., 80., 1600., 1000.);
        assert_eq!(win.bounds(&screens, MIN), Some(WindowBounds::Windowed(b)));
        let max = Placement { state: State::Maximized, ..win };
        assert_eq!(max.bounds(&screens, MIN), Some(WindowBounds::Maximized(b)), "maximised, restoring to its bounds");
        assert_eq!(Placement::of(WindowBounds::Maximized(b)), max);
    }

    #[test]
    fn a_window_off_every_screen_or_too_small_is_not_kept_as_it_was() {
        let screens = [screen(0., 0., 1920., 1080.)];
        let gone = Placement { x: 2200., y: 100., width: 1200., height: 800., state: State::Windowed };
        assert_eq!(gone.bounds(&screens, MIN), None, "on a monitor unplugged since");
        let second = [screen(0., 0., 1920., 1080.), screen(1920., 0., 1920., 1080.)];
        assert!(gone.bounds(&second, MIN).is_some(), "the second monitor is back");
        let above = Placement { y: -500., ..gone };
        assert_eq!(above.bounds(&second, MIN), None, "its title bar off the top");
        let tiny = Placement { x: 0., y: 0., width: 300., height: 200., state: State::Windowed };
        assert_eq!(tiny.bounds(&screens, MIN), Some(WindowBounds::Windowed(screen(0., 0., 800., 500.))));
        assert_eq!(Placement::default().bounds(&screens, MIN), None, "nothing saved");
    }

    #[test]
    fn maximised_keeps_the_size_to_go_back_to() {
        let normal = screen(100., 80., 1600., 1000.);
        let full = screen(0., 0., 2560., 1440.);
        let max = keep_restore(Some(WindowBounds::Windowed(normal)), WindowBounds::Maximized(full));
        assert_eq!(max, WindowBounds::Maximized(normal));
        assert_eq!(keep_restore(Some(max), WindowBounds::Maximized(full)), max, "still maximised");
        assert_eq!(keep_restore(Some(max), WindowBounds::Windowed(normal)), WindowBounds::Windowed(normal));
        assert_eq!(keep_restore(None, WindowBounds::Maximized(full)), WindowBounds::Maximized(full), "nothing before");
    }

    #[test]
    fn the_file_keeps_the_placement() {
        let dir = crate::tests::scratch_dir("window-place");
        assert_eq!(load(&dir), None);
        let p = Placement { x: 10., y: 20., width: 1500., height: 900., state: State::Fullscreen };
        save(&dir, p);
        assert_eq!(load(&dir), Some(p));
        let _ = std::fs::remove_dir_all(dir);
    }
}
