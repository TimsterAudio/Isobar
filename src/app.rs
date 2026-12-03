//! The window: the rail on the left (name, sections, connection status) and
//! the current screen.

use std::sync::Arc;
use std::time::Duration;

use eframe::egui::{
    self, pos2, vec2, Align2, CornerRadius, CursorIcon, Frame, Margin, Rect, Sense, Stroke,
    ThemePreference,
};
use isobar_core::{DayRecord, LiveReading, Units};

use crate::format;
use crate::settings::{Paths, Settings, ThemeChoice};
use crate::theme::{self, Palette};
use crate::ui;
use crate::views;
use crate::worker::{Handle, Samples, Status};

/// The rail's width, and the strip left when it slides away.
const RAIL_W: f32 = 188.0;
const STRIP_W: f32 = 44.0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Route {
    Now,
    Forecast,
    History,
    Compare,
    Insights,
    Seasons,
    Tanks,
    Reports,
    Health,
    Settings,
    /// Not a screen: switch to the demo station.
    Demo,
}

impl Route {
    const ALL: [Route; 10] = [
        Route::Now,
        Route::Forecast,
        Route::History,
        Route::Compare,
        Route::Insights,
        Route::Seasons,
        Route::Tanks,
        Route::Reports,
        Route::Health,
        Route::Settings,
    ];

    fn label(self) -> &'static str {
        match self {
            Route::Now => "Now",
            Route::Forecast => "Forecast",
            Route::History => "History",
            Route::Compare => "Compare",
            Route::Insights => "Insights",
            Route::Seasons => "Seasons",
            Route::Tanks => "Tanks",
            Route::Reports => "Reports",
            Route::Health => "Health",
            Route::Settings => "Settings",
            Route::Demo => "Demo",
        }
    }
}

/// What every screen reads in a frame.
pub struct Snapshot {
    pub live: Option<LiveReading>,
    pub status: Status,
    pub days: Arc<Vec<DayRecord>>,
    pub days_version: u64,
    pub samples: Arc<Samples>,
    pub tank_log: Arc<Vec<isobar_core::tanks::LogDay>>,
    pub tank_version: u64,
    pub log_summary: Arc<crate::worker::LogSummary>,
    pub detail: Option<Arc<crate::worker::Detail>>,
    pub now_ms: i64,
    pub demo: bool,
    /// The units shown: the station's, or those chosen in Settings.
    pub shown_units: Units,
}

impl Snapshot {
    /// Units come from the station; before the first reading, metric.
    pub fn units(&self) -> Units {
        self.shown_units.clone()
    }
}

pub struct IsobarApp {
    worker: Handle,
    pub settings: Settings,
    paths: Option<Paths>,
    route: Route,
    /// The slide-out rail is showing (only when it isn't pinned).
    rail_open: bool,
    /// Where the slide-out rail was last drawn.
    rail_rect: Rect,
    /// A section was just picked from the slide-out rail; wait for the pointer
    /// to leave the edge before opening it again.
    rail_hold: bool,
    now: views::now::Now,
    /// Showing the readings across the room, in place of everything else.
    room: Option<views::room::Room>,
    history: views::history::History,
    compare: views::compare::Compare,
    insights: views::insights::Insights,
    seasons: views::seasons::Seasons,
    tanks: views::tanks::TanksView,
    reports: views::reports::Reports,
    forecast: views::forecast::ForecastView,
    health: views::health::Health,
    settings_view: views::settings::SettingsView,
    /// Days, samples and the rest in the units chosen, kept until they or
    /// the units change.
    converted: std::cell::RefCell<Option<Converted>>,
    /// The tray readout, while it's on, and why it couldn't start if not.
    tray: Option<crate::tray::Tray>,
    pub tray_problem: Option<String>,
    /// The shared settings file's time when last read or written, and when
    /// it was last looked at.
    shared_seen: Option<std::time::SystemTime>,
    shared_checked: std::time::Instant,
    /// A save didn't reach the shared folder.
    shared_behind: bool,
    /// Follows the window's size and place, to open there next time.
    window: crate::window::Keeper,
    /// The page whose sections are folded away in the rail, if any. Another
    /// page opens with its sections showing.
    folded: Option<Route>,
}

/// What `snapshot` converted last time, and what from.
struct Converted {
    to: Units,
    from: Units,
    days_version: u64,
    days: Arc<Vec<DayRecord>>,
    samples_from: usize,
    samples: Arc<crate::worker::Samples>,
    logs_from: usize,
    logs: Arc<crate::worker::LogSummary>,
    detail_from: usize,
    detail: Option<Arc<crate::worker::Detail>>,
}

impl IsobarApp {
    pub fn new(
        cc: &eframe::CreationContext,
        settings: Settings,
        paths: Option<Paths>,
        worker: Handle,
    ) -> Self {
        theme::install(&cc.egui_ctx);
        apply_theme(&cc.egui_ctx, settings.theme);
        format::set_24h(settings.clock_24h);
        format::set_style(settings.month_first, settings.decimal_comma);
        let first_run = paths.is_some()
            && !settings.has_station()
            && settings.dayfile().is_none()
            && worker.lock().days.is_empty();
        let shared_seen = paths
            .as_ref()
            .and_then(|p| p.shared_settings())
            .and_then(|f| modified(&f));
        let window =
            crate::window::Keeper::new(crate::window::load().filter(|_| settings.remember_window));
        IsobarApp {
            settings_view: views::settings::SettingsView::new(&settings),
            worker,
            settings,
            paths,
            route: if first_run {
                Route::Settings
            } else {
                Route::Now
            },
            rail_open: false,
            rail_rect: Rect::NOTHING,
            rail_hold: false,
            now: Default::default(),
            room: None,
            history: Default::default(),
            compare: Default::default(),
            insights: Default::default(),
            seasons: Default::default(),
            tanks: Default::default(),
            reports: Default::default(),
            forecast: Default::default(),
            health: Default::default(),
            converted: Default::default(),
            tray: None,
            tray_problem: None,
            shared_seen,
            shared_checked: std::time::Instant::now(),
            shared_behind: false,
            window,
            folded: None,
        }
    }

    /// Start or stop the tray readout to match the setting, and keep it
    /// current. A desktop with no tray is asked once.
    fn keep_tray(&mut self, ctx: &egui::Context, snap: &Snapshot) {
        if !self.settings.tray {
            self.tray = None;
            self.tray_problem = None;
            return;
        }
        if self.tray.is_none() && self.tray_problem.is_none() {
            match crate::tray::Tray::start(ctx) {
                Ok(t) => self.tray = Some(t),
                Err(e) => self.tray_problem = Some(e),
            }
        }
        if let Some(t) = self.tray.as_mut() {
            t.show(&crate::tray::Readout::of(
                &self.settings.station_name,
                snap.live.as_ref(),
                &snap.units(),
            ));
        }
    }

    fn snapshot(&self) -> Snapshot {
        let s = self.worker.lock();
        let station = s.live.as_ref().map(|l| l.units.clone()).unwrap_or_default();
        let shown = self.settings.units.apply(&station);
        let mut snap = Snapshot {
            live: s.live.clone(),
            status: s.status.clone(),
            days: s.days.clone(),
            days_version: s.days_version,
            samples: s.samples.clone(),
            tank_log: s.tank_log.clone(),
            tank_version: s.tank_version,
            log_summary: s.log_summary.clone(),
            detail: s.detail.clone(),
            now_ms: chrono::Utc::now().timestamp_millis(),
            demo: self.paths.is_none(),
            shown_units: shown.clone(),
        };
        drop(s);
        let c = isobar_core::units::Converter::new(station.clone(), shown.clone());
        if c.same() {
            *self.converted.borrow_mut() = None;
            return snap;
        }
        snap.live = snap.live.as_ref().map(|l| c.live(l));
        let detail_ptr = snap
            .detail
            .as_ref()
            .map_or(0, |d| Arc::as_ptr(d) as *const u8 as usize);
        let mut cache = self.converted.borrow_mut();
        let ok = cache
            .as_ref()
            .is_some_and(|k| k.to == shown && k.from == station);
        if !ok {
            *cache = None;
        }
        let series = |m: &crate::worker::Samples| -> crate::worker::Samples {
            m.iter()
                .map(|(k, v)| {
                    (
                        k.clone(),
                        v.iter().map(|(t, x)| (*t, c.metric(k, *x))).collect(),
                    )
                })
                .collect()
        };
        let k = cache.get_or_insert_with(|| Converted {
            to: shown.clone(),
            from: station.clone(),
            days_version: u64::MAX,
            days: Arc::default(),
            samples_from: 0,
            samples: Arc::default(),
            logs_from: 0,
            logs: Arc::default(),
            detail_from: 0,
            detail: None,
        });
        if k.days_version != snap.days_version || k.days.len() != snap.days.len() {
            k.days = Arc::new(snap.days.iter().map(|d| c.day(d)).collect());
            k.days_version = snap.days_version;
        }
        if k.samples_from != addr(&snap.samples) {
            k.samples_from = addr(&snap.samples);
            k.samples = Arc::new(series(&snap.samples));
        }
        if k.logs_from != addr(&snap.log_summary) {
            k.logs_from = addr(&snap.log_summary);
            k.logs = Arc::new(convert_logs(&snap.log_summary, &c));
        }
        if k.detail_from != detail_ptr {
            k.detail_from = detail_ptr;
            k.detail = snap.detail.as_ref().map(|d| {
                Arc::new(crate::worker::Detail {
                    key: d.key.clone(),
                    series: series(&d.series),
                    at: d.at,
                })
            });
        }
        snap.days = k.days.clone();
        snap.samples = k.samples.clone();
        snap.log_summary = k.logs.clone();
        snap.detail = k.detail.clone();
        snap
    }

    /// The full rail: name, sections and connection status. Returns true when
    /// a section was picked. `height` is the window's height.
    fn rail(&mut self, ui: &mut egui::Ui, snap: &Snapshot, height: f32) -> bool {
        let p = Palette::of(ui.ctx());
        let top = ui.max_rect().top();
        let mut picked = false;
        ui.add_space(26.0);
        // The mark: a recording drum seen end on, with the violet pen ring.
        ui.horizontal(|ui| {
            ui.add_space(8.0);
            let (r, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
            drum_mark(ui.painter(), r.center(), &p);
            ui.add_space(4.0);
            ui.label(
                egui::RichText::new("Isobar")
                    .font(theme::display(26.0))
                    .color(p.ink),
            );
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let pinned = self.settings.rail_pinned;
                let (r, resp) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::click());
                let hovered = resp.hovered();
                if hovered {
                    ui.painter()
                        .rect_filled(r, CornerRadius::same(theme::RADIUS), p.faint);
                }
                let c = if hovered { p.ink } else { p.ink2 };
                if pinned {
                    chevrons_left(ui.painter(), r.center(), c);
                } else {
                    pin_icon(ui.painter(), r.center(), c);
                }
                let tip = if pinned {
                    "Hide the menu. Point at the left edge to bring it back."
                } else {
                    "Keep the menu open"
                };
                if resp
                    .on_hover_cursor(CursorIcon::PointingHand)
                    .on_hover_text(tip)
                    .clicked()
                {
                    self.set_rail_pinned(!pinned);
                }
            });
        });
        ui.add_space(22.0);
        // Room down to the status line; the list scrolls if a long page's
        // sections need more.
        let room = (top + height - 48.0 - ui.cursor().top()).max(80.0);
        egui::ScrollArea::vertical()
            .id_salt("rail-pages")
            .max_height(room)
            .auto_shrink([false, true])
            .scroll_bar_visibility(egui::scroll_area::ScrollBarVisibility::AlwaysHidden)
            .show(ui, |ui| {
                picked |= self.pages(ui, snap, &p);
            });

        // Connection status, pinned to the bottom.
        let (dot, label) = self.status_line(snap, &p);
        let bottom = top + height - 24.0;
        let at = pos2(ui.max_rect().left() + 10.0, bottom);
        let resp = ui.interact(
            Rect::from_min_size(pos2(at.x - 4.0, bottom - 10.0), vec2(160.0, 20.0)),
            ui.id().with("rail-status"),
            Sense::hover(),
        );
        ui.painter().circle_filled(at, 4.0, dot);
        ui.painter().text(
            at + vec2(12.0, 0.0),
            Align2::LEFT_CENTER,
            label,
            theme::body(13.0),
            p.ink2,
        );
        if let Some(e) = &snap.status.last_error {
            resp.on_hover_text(e);
        }
        picked
    }

    /// The colour and words for the connection status.
    fn status_line(&self, snap: &Snapshot, p: &Palette) -> (egui::Color32, String) {
        let s = &snap.status;
        let has_station = snap.demo || self.settings.has_station();
        if !has_station {
            let label = if self.settings.dayfile().is_some() {
                "Reading a dayfile"
            } else {
                "No station"
            };
            (p.ink2, label.to_string())
        } else if s.syncing {
            let label = match s.sync_progress {
                Some((d, t)) if t > 0 => format!("Syncing {d} of {t} days"),
                _ => "Syncing history".into(),
            };
            (p.warn, label)
        } else if s.connected
            && snap
                .live
                .as_ref()
                .is_some_and(|r| r.data_stopped == Some(true))
        {
            (p.warn, "Station stopped sending".into())
        } else if s.connected {
            (
                p.ok,
                format!("Live, {}", format::ago(s.last_ok, snap.now_ms)),
            )
        } else {
            (p.heat, "Can't reach station".into())
        }
    }

    /// The narrow strip left when the rail isn't pinned: the mark, a menu
    /// button and the status dot. Returns true if the menu button was pressed.
    /// The pages, with the current one's sections under it.
    fn pages(&mut self, ui: &mut egui::Ui, snap: &Snapshot, p: &Palette) -> bool {
        let p = *p;
        let mut picked = false;
        for route in Route::ALL {
            let on = self.route == route;
            let (rect, resp) =
                ui.allocate_exact_size(vec2(ui.available_width(), 38.0), Sense::click());
            let hovered = resp.hovered();
            if on || hovered {
                ui.painter().rect_filled(
                    rect,
                    CornerRadius::same(theme::RADIUS),
                    if on { p.sheet } else { p.faint },
                );
            }
            if on {
                ui.painter().rect_filled(
                    Rect::from_min_size(
                        pos2(rect.left() + 4.0, rect.top() + 10.0),
                        vec2(3.0, rect.height() - 20.0),
                    ),
                    2,
                    p.trace,
                );
            }
            let label = ui.painter().text(
                pos2(rect.left() + 14.0, rect.center().y),
                Align2::LEFT_CENTER,
                route.label(),
                theme::medium(15.0),
                if on || hovered { p.ink } else { p.ink2 },
            );
            if route == Route::Health && views::health::issues(snap, &self.settings) > 0 {
                ui.painter().circle_filled(
                    pos2(label.right() + 8.0, label.center().y),
                    3.5,
                    p.warn,
                );
            }
            // The current page's sections fold away under a click on its
            // name; an arrow shows which way they are.
            let listed = on && ui::sections::of(ui.ctx(), route.label()).len() >= 2;
            let folded = self.folded == Some(route);
            if listed {
                let c = pos2(rect.right() - 16.0, rect.center().y);
                let colour = if hovered { p.ink } else { p.ink2 };
                let points = if folded {
                    vec![
                        c + vec2(-2.0, -4.0),
                        c + vec2(2.0, 0.0),
                        c + vec2(-2.0, 4.0),
                    ]
                } else {
                    vec![
                        c + vec2(-4.0, -2.0),
                        c + vec2(0.0, 2.0),
                        c + vec2(4.0, -2.0),
                    ]
                };
                ui.painter()
                    .add(egui::Shape::line(points, Stroke::new(1.5, colour)));
            }
            let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
            let resp = if listed {
                resp.on_hover_text(if folded {
                    "Show this page's sections"
                } else {
                    "Hide this page's sections"
                })
            } else {
                resp
            };
            if resp.clicked() {
                if on {
                    self.folded = if folded { None } else { Some(route) };
                } else {
                    self.route = route;
                    picked = true;
                }
            }
            ui.add_space(2.0);
            if on && !folded {
                picked |= section_links(ui, route, &p);
            }
        }
        picked
    }

    fn strip(&self, ui: &mut egui::Ui, snap: &Snapshot, height: f32) -> bool {
        let p = Palette::of(ui.ctx());
        let r = ui.max_rect();
        let cx = r.center().x;
        drum_mark(ui.painter(), pos2(cx, r.top() + 26.0 + 12.0), &p);
        let menu = Rect::from_center_size(pos2(cx, r.top() + 88.0), vec2(30.0, 30.0));
        let resp = ui.interact(menu, ui.id().with("rail-menu"), Sense::click());
        if resp.hovered() {
            ui.painter()
                .rect_filled(menu, CornerRadius::same(theme::RADIUS), p.faint);
        }
        for k in -1..=1 {
            let y = menu.center().y + k as f32 * 5.5;
            ui.painter().line_segment(
                [pos2(cx - 7.0, y), pos2(cx + 7.0, y)],
                Stroke::new(1.75, p.ink2),
            );
        }
        let (dot, label) = self.status_line(snap, &p);
        let at = pos2(cx, r.top() + height - 24.0);
        ui.painter().circle_filled(at, 4.0, dot);
        let status = ui.interact(
            Rect::from_center_size(at, vec2(24.0, 24.0)),
            ui.id().with("strip-status"),
            Sense::hover(),
        );
        status.on_hover_text(label);
        resp.on_hover_cursor(CursorIcon::PointingHand)
            .on_hover_text("Menu")
            .clicked()
    }

    fn set_rail_pinned(&mut self, pinned: bool) {
        self.settings.rail_pinned = pinned;
        self.rail_open = false;
        self.rail_hold = !pinned;
        let _ = self.store_settings(&self.settings.clone());
    }

    /// Save settings to this computer and any shared folder (looked up each
    /// time, as moving Isobar's files takes effect at once). Nothing for
    /// the demo.
    fn store_settings(&mut self, s: &Settings) -> Result<(), String> {
        if self.paths.is_none() {
            return Ok(());
        }
        let paths = Paths::locate();
        let result = s.store(&paths);
        // Saved here but not to the shared folder: this computer's are the
        // newest, to go there once it's back.
        self.shared_behind = paths.shared.is_some() && result.is_err();
        self.shared_seen = paths.shared_settings().and_then(|f| modified(&f));
        result
    }

    /// Settings changed in the shared folder by another computer: use them.
    /// Looked at every ten seconds.
    fn watch_shared(&mut self, ctx: &egui::Context) {
        if self.paths.is_none() || self.shared_checked.elapsed() < Duration::from_secs(10) {
            return;
        }
        self.shared_checked = std::time::Instant::now();
        let Some(file) = Paths::locate().shared_settings() else {
            return;
        };
        let Some(m) = modified(&file) else {
            return;
        };
        if self.shared_behind {
            if self.store_settings(&self.settings.clone()).is_ok() {
                crate::settings::set_shared_problem(None);
            }
            return;
        }
        if self.shared_seen == Some(m) {
            return;
        }
        self.shared_seen = Some(m);
        let Some(next) = Settings::read_shared(&file) else {
            return;
        };
        crate::settings::set_shared_problem(None);
        if next == self.settings {
            return;
        }
        self.use_settings(ctx, next);
    }

    /// Start using settings from elsewhere (the shared folder), keeping a
    /// copy on this computer.
    fn use_settings(&mut self, ctx: &egui::Context, next: Settings) {
        let _ = next.save(&Paths::locate().settings);
        apply_theme(ctx, next.theme);
        format::set_24h(next.clock_24h);
        format::set_style(next.month_first, next.decimal_comma);
        self.settings = next.clone();
        self.worker
            .send(crate::worker::Cmd::Settings(Box::new(next.clone())));
        self.settings_view.reload(&next);
        self.shared_seen = Paths::locate().shared_settings().and_then(|f| modified(&f));
    }
}

fn modified(p: &std::path::Path) -> Option<std::time::SystemTime> {
    std::fs::metadata(p).and_then(|m| m.modified()).ok()
}

/// Isobar's mark: a recording drum seen end on, with the violet pen ring.
fn drum_mark(painter: &egui::Painter, c: egui::Pos2, p: &Palette) {
    painter.circle_stroke(c, 10.0, Stroke::new(2.0, p.ink));
    painter.circle_stroke(c, 5.5, Stroke::new(2.0, p.trace));
}

fn chevrons_left(painter: &egui::Painter, c: egui::Pos2, color: egui::Color32) {
    let stroke = Stroke::new(1.75, color);
    for dx in [-3.0, 3.0] {
        let x = c.x + dx;
        painter.line_segment([pos2(x + 2.5, c.y - 5.0), pos2(x - 2.5, c.y)], stroke);
        painter.line_segment([pos2(x - 2.5, c.y), pos2(x + 2.5, c.y + 5.0)], stroke);
    }
}

fn pin_icon(painter: &egui::Painter, c: egui::Pos2, color: egui::Color32) {
    let stroke = Stroke::new(1.75, color);
    painter.circle_stroke(c + vec2(0.0, -3.5), 3.5, stroke);
    painter.line_segment([c + vec2(-5.5, 1.5), c + vec2(5.5, 1.5)], stroke);
    painter.line_segment([c + vec2(0.0, 1.5), c + vec2(0.0, 8.0)], stroke);
}

/// Where an `Arc`'s value lives, to tell when the worker has replaced it.
fn addr<T>(a: &Arc<T>) -> usize {
    Arc::as_ptr(a) as *const u8 as usize
}

/// The detailed-log summaries in the units shown.
fn convert_logs(
    l: &crate::worker::LogSummary,
    c: &isobar_core::units::Converter,
) -> crate::worker::LogSummary {
    let mut out = l.clone();
    for f in &mut out.falls {
        f.from = c.press(f.from);
        f.to = c.press(f.to);
    }
    for b in &mut out.bursts {
        for r in &mut b.rain {
            *r = c.rain(*r);
        }
        b.unknown = c.rain(b.unknown);
    }
    if let Some(i) = &mut out.indoor {
        i.in_range = c.temp_delta(i.in_range);
        i.out_range = c.temp_delta(i.out_range);
        for m in &mut i.months {
            m.in_mean = c.temp(m.in_mean);
            m.out_mean = c.temp(m.out_mean);
            m.in_range = c.temp_delta(m.in_range);
            m.out_range = c.temp_delta(m.out_range);
        }
    }
    out
}

pub fn apply_theme(ctx: &egui::Context, t: ThemeChoice) {
    use crate::theme::Look;
    let (look, pref) = match t {
        ThemeChoice::System => (Look::Paper, ThemePreference::System),
        ThemeChoice::Light => (Look::Paper, ThemePreference::Light),
        ThemeChoice::Dark => (Look::Paper, ThemePreference::Dark),
        ThemeChoice::Warm => (Look::Warm, ThemePreference::Light),
        ThemeChoice::Contrast => (Look::Contrast, ThemePreference::Light),
        ThemeChoice::Night => (Look::Night, ThemePreference::Dark),
        ThemeChoice::Blueprint => (Look::Blueprint, ThemePreference::Dark),
    };
    crate::theme::set_look(ctx, look);
    ctx.set_theme(pref);
}

impl eframe::App for IsobarApp {
    fn on_exit(&mut self, _gl: Option<&eframe::glow::Context>) {
        if self.settings.remember_window {
            self.window.flush();
        }
    }

    fn ui(&mut self, ui: &mut egui::Ui, _frame: &mut eframe::Frame) {
        let ctx = ui.ctx().clone();
        let p = Palette::of(&ctx);
        let snap = self.snapshot();
        self.keep_tray(&ctx, &snap);
        self.watch_shared(&ctx);
        if self.settings.remember_window {
            self.window.watch(&ctx);
        }
        let pictures = self.paths.as_ref().map_or_else(
            || {
                dirs::picture_dir()
                    .or_else(dirs::home_dir)
                    .unwrap_or_default()
            },
            |p| p.reports.clone(),
        );
        crate::picture::handle(&ctx, &pictures);
        if self.now.room {
            self.now.room = false;
            self.room = Some(Default::default());
        }
        if let Some(room) = self.room.as_mut() {
            ctx.request_repaint_after(Duration::from_secs(1));
            let leave = egui::CentralPanel::no_frame()
                .show(ui, |ui| room.ui(ui, &snap, &self.settings))
                .inner;
            if leave {
                self.room = None;
            }
            return;
        }
        // Keep "updated 5 s ago" ticking.
        ctx.request_repaint_after(Duration::from_secs(1));

        let screen = ctx.content_rect();
        let edge_x = if self.settings.rail_pinned {
            egui::Panel::left("rail")
                .exact_size(RAIL_W)
                .resizable(false)
                .show_separator_line(false)
                .frame(
                    Frame::new()
                        .fill(p.paper)
                        .inner_margin(Margin::symmetric(12, 0)),
                )
                .show(ui, |ui| self.rail(ui, &snap, screen.height()));
            RAIL_W
        } else {
            let strip = egui::Panel::left("rail-strip")
                .exact_size(STRIP_W)
                .resizable(false)
                .show_separator_line(false)
                .frame(Frame::new().fill(p.paper))
                .show(ui, |ui| self.strip(ui, &snap, screen.height()));
            let pointer = ctx.pointer_hover_pos();
            let over_strip = pointer.is_some_and(|q| strip.response.rect.contains(q));
            let over_rail = pointer.is_some_and(|q| self.rail_rect.contains(q));
            if strip.inner {
                self.rail_open = !self.rail_open;
                self.rail_hold = !self.rail_open;
            } else if over_strip && !self.rail_hold {
                self.rail_open = true;
            } else if !over_strip && !over_rail && !ctx.input(|i| i.pointer.any_down()) {
                self.rail_open = false;
            }
            if !over_strip {
                self.rail_hold = false;
            }
            let t = ctx.animate_bool_with_time(egui::Id::new("rail-slide"), self.rail_open, 0.16);
            if t > 0.0 {
                let shown = egui::Area::new(egui::Id::new("rail-overlay"))
                    .order(egui::Order::Foreground)
                    .fixed_pos(pos2(screen.left() - RAIL_W * (1.0 - t), screen.top()))
                    .show(&ctx, |ui| {
                        Frame::new()
                            .fill(p.paper)
                            .stroke(Stroke::new(1.0, p.grid))
                            .shadow(egui::Shadow {
                                offset: [4, 0],
                                blur: 18,
                                spread: 0,
                                color: theme::alpha(
                                    egui::Color32::BLACK,
                                    if p.dark { 0.45 } else { 0.12 },
                                ),
                            })
                            .inner_margin(Margin::symmetric(12, 0))
                            .show(ui, |ui| {
                                ui.set_width(RAIL_W - 24.0);
                                ui.set_height(screen.height());
                                self.rail(ui, &snap, screen.height())
                            })
                            .inner
                    });
                self.rail_rect = shown.response.rect;
                if shown.inner {
                    self.rail_open = false;
                    self.rail_hold = true;
                }
            } else {
                self.rail_rect = Rect::NOTHING;
            }
            STRIP_W
        };
        // The rail's edge.
        ui.painter().line_segment(
            [pos2(edge_x - 0.5, 0.0), pos2(edge_x - 0.5, screen.bottom())],
            Stroke::new(1.0, p.grid),
        );

        let mut go: Option<Route> = None;
        if self.route == Route::Settings {
            if let Some(saved) = self.settings_view.save_bar(ui, &self.settings) {
                self.save_settings(&ctx, saved);
            }
        }
        if let Some(theirs) = self.settings_view.adopt.take() {
            self.use_settings(&ctx, theirs);
        }
        egui::CentralPanel::no_frame()
            .frame(Frame::new().fill(p.paper))
            .show(ui, |ui| {
                egui::ScrollArea::vertical()
                    .id_salt(self.route.label())
                    .auto_shrink([false, false])
                    .show(ui, |ui| {
                        let avail = ui.available_width();
                        // Now spreads wider so its cards fit one row on a 1080p screen.
                        let max = if self.route == Route::Now {
                            1640.0
                        } else {
                            1320.0
                        };
                        let width = (avail - 64.0).clamp(300.0, max);
                        let side = ((avail - width) / 2.0).max(0.0);
                        ui.add_space(24.0);
                        ui.horizontal_top(|ui| {
                            ui.add_space(side);
                            ui.vertical(|ui| {
                                ui.set_width(width);
                                ui.spacing_mut().item_spacing.y = 24.0;
                                ui::sections::begin(ui, self.route.label());
                                match self.route {
                                    Route::Now => self.now.ui(ui, &snap, &self.settings, &mut go),
                                    Route::Forecast => self.forecast.ui(
                                        ui,
                                        &snap,
                                        &self.settings,
                                        &self.worker,
                                        &mut go,
                                    ),
                                    Route::History => self.history.ui(ui, &snap, &mut go),
                                    Route::Compare => self.compare.ui(ui, &snap, &mut go),
                                    Route::Insights => self.insights.ui(
                                        ui,
                                        &snap,
                                        &self.settings,
                                        &self.worker,
                                        &mut go,
                                    ),
                                    Route::Seasons => self.seasons.ui(
                                        ui,
                                        &snap,
                                        &self.settings,
                                        &self.worker,
                                        &mut go,
                                    ),
                                    Route::Tanks => self.tanks.ui(
                                        ui,
                                        &snap,
                                        &self.settings,
                                        &self.worker,
                                        &mut go,
                                    ),
                                    Route::Reports => {
                                        let dir = views::reports::folder(self.paths.is_none());
                                        self.reports.ui(ui, &snap, &self.settings, &dir, &mut go)
                                    }
                                    Route::Health => {
                                        self.health.ui(ui, &snap, &self.settings, &self.worker)
                                    }
                                    Route::Settings => {
                                        self.settings_view.tray_problem = self.tray_problem.clone();
                                        if self.settings_view.ui(
                                            ui,
                                            &snap,
                                            &self.settings,
                                            &self.worker,
                                        ) {
                                            go = Some(Route::Demo);
                                        }
                                    }
                                    Route::Demo => {}
                                }
                                ui::sections::end(ui.ctx());
                            });
                        });
                        ui.add_space(48.0);
                    });
            });
        if let Some((key, metrics, from_ms, to_ms)) = self.now.request.take() {
            self.worker.send(crate::worker::Cmd::Detail {
                key,
                metrics,
                from_ms,
                to_ms,
            });
        }
        if let Some(on) = self.forecast.correct.take() {
            self.settings.forecast_correct = on;
            let _ = self.store_settings(&self.settings.clone());
        }
        if let Some(order) = self.now.reordered.take() {
            self.settings.set_cards(&order);
            let _ = self.store_settings(&self.settings.clone());
        }
        match go {
            Some(Route::Demo) => self.start_demo(&ctx),
            Some(r) => self.route = r,
            None => {}
        }
    }
}

impl IsobarApp {
    /// Swap to the demo station, for a look round before setting one up.
    /// Nothing about the real station is saved or changed.
    fn start_demo(&mut self, ctx: &egui::Context) {
        self.worker.send(crate::worker::Cmd::Stop);
        let settings = Settings {
            station_name: "Demo station".into(),
            theme: self.settings.theme,
            clock_24h: self.settings.clock_24h,
            rail_pinned: self.settings.rail_pinned,
            latitude: Some(isobar_core::demo::LATITUDE),
            longitude: Some(isobar_core::demo::LONGITUDE),
            place: Some("Sydney, New South Wales, Australia".into()),
            tanks: Some(isobar_core::demo::tanks()),
            ..Default::default()
        };
        self.worker = crate::worker::spawn(ctx.clone(), settings.clone(), None);
        self.settings_view = views::settings::SettingsView::new(&settings);
        self.settings = settings;
        self.paths = None;
        self.now = Default::default();
        self.history = Default::default();
        self.compare = Default::default();
        self.insights = Default::default();
        self.seasons = Default::default();
        self.tanks = Default::default();
        self.health = Default::default();
        self.route = Route::Now;
    }

    fn save_settings(&mut self, ctx: &egui::Context, next: Settings) {
        let result = self.store_settings(&next);
        apply_theme(ctx, next.theme);
        format::set_24h(next.clock_24h);
        format::set_style(next.month_first, next.decimal_comma);
        self.settings = next.clone();
        self.worker
            .send(crate::worker::Cmd::Settings(Box::new(next)));
        self.settings_view.saved(result);
    }
}

/// The sections of the page on screen, indented under its name in the rail.
/// True when one is clicked.
fn section_links(ui: &mut egui::Ui, route: Route, p: &Palette) -> bool {
    let list = ui::sections::of(ui.ctx(), route.label());
    // A page of one section needs no list.
    if list.len() < 2 {
        return false;
    }
    let mut picked = false;
    let gap = ui.spacing().item_spacing.y;
    ui.add_space(-gap + 2.0);
    for sec in &list {
        let (rect, resp) = ui.allocate_exact_size(vec2(ui.available_width(), 26.0), Sense::click());
        ui.add_space(-gap);
        let hovered = resp.hovered();
        if hovered {
            ui.painter()
                .rect_filled(rect, CornerRadius::same(theme::RADIUS), p.faint);
        }
        if sec.here {
            ui.painter().rect_filled(
                Rect::from_min_size(
                    pos2(rect.left() + 15.0, rect.top() + 7.0),
                    vec2(2.0, rect.height() - 14.0),
                ),
                1,
                p.trace,
            );
        }
        let font = theme::body(13.5);
        let color = if sec.here || hovered { p.ink } else { p.ink2 };
        // Long names are cut short with an ellipsis; the whole name is in
        // the tooltip.
        let width = rect.width() - 34.0;
        let mut job =
            egui::text::LayoutJob::simple_singleline(short(&sec.name).into(), font, color);
        job.wrap = egui::text::TextWrapping::truncate_at_width(width);
        let galley = ui.painter().layout_job(job);
        let cut = galley.elided;
        ui.painter().galley(
            pos2(rect.left() + 26.0, rect.center().y - galley.size().y / 2.0),
            galley,
            color,
        );
        let resp = resp.on_hover_cursor(CursorIcon::PointingHand);
        let resp = if cut {
            resp.on_hover_text(&sec.name)
        } else {
            resp
        };
        if resp.clicked() {
            ui::sections::go(ui.ctx(), &sec.name);
            picked = true;
        }
    }
    ui.add_space(6.0);
    picked
}

/// A shorter name in the rail for headings too long for it.
fn short(name: &str) -> &str {
    match name {
        "Sharing with another computer" => "Sharing",
        "Daily temperature range" => "Temperature range",
        "Heating and cooling degree days" => "Degree days",
        "MX alarms and the rain gauge" => "Alarms and rain gauge",
        "Your station's climate" => "Station's climate",
        "How each year compares" => "Each year",
        "Should I water today?" => "Watering",
        "How good is the forecast here?" => "Forecast accuracy",
        _ => name,
    }
}
