//! The window's size and place, remembered from one run to the next so
//! Isobar opens where it was left (handy when it starts with the computer).
//!
//! Kept per computer in `window.json` beside `folder.json`, never in the
//! settings file, which another computer may share.

use eframe::egui;
use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// The size a first run opens at.
pub const USUAL: [f32; 2] = [1440.0, 960.0];

/// Where the window was, in egui points (logical pixels).
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
pub struct Place {
    /// Top-left of the window's frame.
    pub x: f32,
    pub y: f32,
    /// The inside of the window, without its frame.
    pub width: f32,
    pub height: f32,
    /// The size and place above are the ones it goes back to from maximised.
    pub maximized: bool,
}

fn file() -> Option<PathBuf> {
    dirs::config_dir().map(|d| d.join("app.isobar.desktop").join("window.json"))
}

/// The remembered place, if there is a sensible one.
pub fn load() -> Option<Place> {
    let text = std::fs::read_to_string(file()?).ok()?;
    let p: Place = serde_json::from_str(&text).ok()?;
    sane(&p).then_some(p)
}

fn sane(p: &Place) -> bool {
    [p.x, p.y, p.width, p.height].iter().all(|v| v.is_finite())
        && (200.0..20_000.0).contains(&p.width)
        && (150.0..20_000.0).contains(&p.height)
        && p.x.abs() < 100_000.0
        && p.y.abs() < 100_000.0
}

fn save(p: &Place) {
    let Some(path) = file() else { return };
    if let Some(dir) = path.parent() {
        let _ = std::fs::create_dir_all(dir);
    }
    let part = path.with_extension("json.part");
    let Ok(text) = serde_json::to_string_pretty(p) else {
        return;
    };
    if std::fs::write(&part, text).is_ok() {
        let _ = std::fs::rename(&part, &path);
    }
}

/// Open the window at `place`. The size always applies; the position only
/// while some screen still shows the window's title bar (a second monitor
/// may have gone since), and never on Wayland, which places windows itself.
pub fn apply(mut b: egui::ViewportBuilder, place: &Place) -> egui::ViewportBuilder {
    b = b
        .with_inner_size([place.width, place.height])
        .with_maximized(place.maximized);
    if on_screen(place) {
        b = b.with_position([place.x, place.y]);
    }
    b
}

#[cfg(windows)]
fn on_screen(p: &Place) -> bool {
    use windows_sys::Win32::Foundation::RECT;
    use windows_sys::Win32::Graphics::Gdi::{MonitorFromRect, MONITOR_DEFAULTTONULL};
    use windows_sys::Win32::UI::HiDpi::GetDpiForSystem;
    // Points to pixels at the main screen's scale: close enough to tell
    // whether the title bar lands on some screen.
    let scale = unsafe { GetDpiForSystem() } as f32 / 96.0;
    let px = |v: f32| (v * scale).round() as i32;
    // The middle of the title bar: wide enough to grab, inset from the ends.
    let bar = RECT {
        left: px(p.x + p.width * 0.25),
        top: px(p.y),
        right: px(p.x + p.width * 0.75),
        bottom: px(p.y + 30.0),
    };
    !unsafe { MonitorFromRect(&bar, MONITOR_DEFAULTTONULL) }.is_null()
}

#[cfg(not(windows))]
fn on_screen(_p: &Place) -> bool {
    // X11 window managers keep a new window on a screen themselves, and
    // Wayland ignores the position.
    true
}

/// Follows the window as it moves, and writes its place down once it has
/// been still for a moment.
pub struct Keeper {
    place: Option<Place>,
    saved: Option<Place>,
    changed: Option<Instant>,
    /// Maximise on the first frame (some X11 window managers ignore the
    /// request made when the window opens), and don't note anything until
    /// the window has settled.
    maximize: bool,
    settled: Instant,
}

impl Keeper {
    pub fn new(start: Option<Place>) -> Keeper {
        Keeper {
            place: start,
            saved: start,
            changed: None,
            maximize: start.is_some_and(|p| p.maximized),
            settled: Instant::now() + Duration::from_secs(2),
        }
    }

    /// Call each frame.
    pub fn watch(&mut self, ctx: &egui::Context) {
        if std::mem::take(&mut self.maximize) {
            ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
        }
        if Instant::now() < self.settled {
            ctx.request_repaint_after(Duration::from_millis(500));
            return;
        }
        let seen = ctx.input(|i| {
            let v = i.viewport();
            // A minimised or hidden window has no place worth keeping (Windows
            // reports one far off screen).
            if v.minimized == Some(true) || v.fullscreen == Some(true) {
                return None;
            }
            let maximized = v.maximized == Some(true);
            match (maximized, v.outer_rect, v.inner_rect) {
                // Maximised: keep the size and place it goes back to.
                (true, outer, _) => match (self.place, outer) {
                    (Some(p), _) => Some(Place {
                        maximized: true,
                        ..p
                    }),
                    // Maximised from the start: back to the usual size, there.
                    (None, Some(o)) => Some(Place {
                        x: o.min.x,
                        y: o.min.y,
                        width: USUAL[0],
                        height: USUAL[1],
                        maximized: true,
                    }),
                    (None, None) => None,
                },
                (false, Some(outer), Some(inner)) => Some(Place {
                    x: outer.min.x,
                    y: outer.min.y,
                    width: inner.width(),
                    height: inner.height(),
                    maximized: false,
                }),
                _ => None,
            }
        });
        if let Some(p) = seen.filter(sane).filter(|p| Some(*p) != self.place) {
            self.place = Some(p);
            self.changed = Some(Instant::now());
        }
        if self
            .changed
            .is_some_and(|t| t.elapsed() > Duration::from_secs(2))
        {
            self.flush();
        } else if self.changed.is_some() {
            ctx.request_repaint_after(Duration::from_millis(500));
        }
    }

    /// Write the place down now, if it changed (at exit, say).
    pub fn flush(&mut self) {
        self.changed = None;
        if let Some(p) = self.place.filter(|p| self.saved != Some(*p)) {
            save(&p);
            self.saved = Some(p);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sane_places() {
        let ok = Place {
            x: -1900.0,
            y: 40.0,
            width: 1440.0,
            height: 960.0,
            maximized: false,
        };
        assert!(sane(&ok));
        assert!(!sane(&Place { width: 0.0, ..ok }));
        assert!(!sane(&Place { x: f32::NAN, ..ok }));
        assert!(!sane(&Place {
            y: -32000.0 * 10.0,
            ..ok
        }));
        let text = serde_json::to_string(&ok).unwrap();
        assert_eq!(serde_json::from_str::<Place>(&text).unwrap(), ok);
    }
}
