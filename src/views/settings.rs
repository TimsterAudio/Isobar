//! Settings: station address and login, a dayfile for offline use, history
//! tools, alerts and theme.

use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use chrono::{Datelike, NaiveDate};
use eframe::egui::{self, Align, Layout, Margin, Ui};
use isobar_core::tanks::{KnownLevel, Tank, Tanks, MAX_TANKS};
use isobar_core::{LiveReading, MxClient};

use crate::app::Snapshot;
use crate::format::{self, num};
use crate::settings::{Alerts, NowCard, Settings, ThemeChoice};
use crate::theme::{self, Palette};
use crate::ui::{self, Kind};
use crate::worker::{Cmd, Handle};

enum Test {
    Running,
    Done(Box<Result<LiveReading, String>>),
}

enum Finding {
    Running,
    /// What was found, and the network looked at (none: only this computer).
    Done(Vec<isobar_core::mx::Found>, Option<std::net::Ipv4Addr>),
}

/// What's in the form, as typed.
#[derive(Clone, PartialEq)]
struct Draft {
    name: String,
    url: String,
    username: String,
    password: String,
    poll: String,
    latitude: String,
    longitude: String,
    place: String,
    dayfile: String,
    alerts_on: bool,
    gust: String,
    frost: String,
    heat: String,
    rain_start: bool,
    stopped: bool,
    theme: ThemeChoice,
    clock_24h: bool,
    month_first: bool,
    decimal_comma: bool,
    tray: bool,
    remember_window: bool,
    /// Starting with the computer, read from the computer itself.
    start_on: bool,
    start_delay: u32,
    tanks: TankDraft,
    /// Cards turned off on Now. Their order is set by dragging on Now.
    hidden_cards: Vec<NowCard>,
    /// Put the cards back in the usual order on save.
    reset_order: bool,
    units: crate::settings::UnitChoice,
    backup_on: bool,
    backup_time: String,
    backup_keep: String,
}

/// The rainwater tank fields, as typed.
#[derive(Clone, PartialEq)]
struct TankDraft {
    roof: String,
    /// How many tanks, 1 to 4, and each one's litres and inside diameter.
    count: usize,
    litres: [String; MAX_TANKS],
    diameter: [String; MAX_TANKS],
    use_per_day: String,
    keep_above: String,
    /// "full", litres, or a depth such as "1350 mm".
    known: String,
    known_date: NaiveDate,
}

impl TankDraft {
    fn from(t: Option<&Tanks>) -> TankDraft {
        let blank = |v: f64| {
            if v > 0.0 {
                format!("{v}")
            } else {
                String::new()
            }
        };
        let today = chrono::Local::now().date_naive();
        match t {
            None => TankDraft {
                roof: String::new(),
                count: 1,
                litres: Default::default(),
                diameter: Default::default(),
                use_per_day: String::new(),
                keep_above: String::new(),
                known: String::new(),
                known_date: today,
            },
            Some(t) => TankDraft {
                roof: blank(t.roof_area),
                count: t.tanks.len().clamp(1, MAX_TANKS),
                litres: std::array::from_fn(|i| {
                    t.tanks.get(i).map_or(String::new(), |k| blank(k.litres))
                }),
                diameter: std::array::from_fn(|i| {
                    t.tanks
                        .get(i)
                        .map_or(String::new(), |k| opt_num(k.diameter_mm))
                }),
                use_per_day: blank(t.use_per_day),
                keep_above: blank(t.keep_above),
                known: t.known.map_or(String::new(), |k| {
                    if (k.litres - t.capacity()).abs() < 0.5 {
                        "full".into()
                    } else {
                        format!("{}", k.litres.round())
                    }
                }),
                known_date: t.known.map_or(today, |k| k.date),
            },
        }
    }

    /// The tanks this describes, none if it's all empty, or what's wrong.
    fn to_tanks(&self) -> Result<Option<Tanks>, String> {
        let num = |label: &str, s: &str| -> Result<Option<f64>, String> {
            let t = s.trim().replace([',', ' '], "");
            if t.is_empty() {
                return Ok(None);
            }
            t.parse::<f64>()
                .ok()
                .filter(|v| *v >= 0.0)
                .map(Some)
                .ok_or_else(|| format!("{label} needs a number."))
        };
        let roof = num("Roof area", &self.roof)?;
        let n = self.count.clamp(1, MAX_TANKS);
        let mut tanks = Vec::new();
        for i in 0..n {
            let litres = num(&format!("Tank {} litres", i + 1), &self.litres[i])?;
            let diameter = num(&format!("Tank {} diameter", i + 1), &self.diameter[i])?;
            tanks.push((litres, diameter.filter(|v| *v > 0.0)));
        }
        if roof.is_none() && tanks.iter().all(|t| t.0.is_none()) {
            return Ok(None);
        }
        let Some(roof) = roof.filter(|v| *v > 0.0) else {
            return Err(
                "For the tanks, fill in the roof area, or leave all the tank boxes empty.".into(),
            );
        };
        let tanks = tanks
            .into_iter()
            .enumerate()
            .map(
                |(i, (litres, diameter_mm))| match litres.filter(|v| *v > 0.0) {
                    Some(litres) => Ok(Tank {
                        litres,
                        diameter_mm,
                    }),
                    None => Err(format!("Fill in how many litres tank {} holds.", i + 1)),
                },
            )
            .collect::<Result<Vec<_>, String>>()?;
        let mut t = Tanks {
            roof_area: roof,
            tanks,
            use_per_day: num("Use a day", &self.use_per_day)?.unwrap_or(0.0),
            keep_above: num("Keep above", &self.keep_above)?.unwrap_or(0.0),
            known: None,
        };
        let k = self.known.trim().to_ascii_lowercase();
        if !k.is_empty() {
            let litres = if k == "full" {
                t.capacity()
            } else if let Some(depth) = k.strip_suffix("mm") {
                let d = num("Known level", depth)?
                    .ok_or("Known level needs a depth, such as 1350 mm.")?;
                t.litres_at_depth(d)
                    .ok_or("To give the level as a depth, fill in every tank's diameter.")?
            } else {
                num("Known level", &k)?
                    .ok_or("Known level needs litres, a depth such as 1350 mm, or \"full\".")?
            };
            t.known = Some(KnownLevel {
                date: self.known_date,
                litres: litres.min(t.capacity()),
            });
        }
        Ok(Some(t))
    }
}

fn opt_num(v: Option<f64>) -> String {
    v.map(|x| format!("{x}")).unwrap_or_default()
}

impl Draft {
    fn from(s: &Settings) -> Draft {
        Draft {
            name: s.station_name.clone(),
            url: s.station_url.clone(),
            username: s.username.clone().unwrap_or_default(),
            password: s.password.clone().unwrap_or_default(),
            poll: s.poll_seconds.to_string(),
            latitude: opt_num(s.latitude),
            longitude: opt_num(s.longitude),
            place: s.place.clone().unwrap_or_default(),
            dayfile: s.dayfile_path.clone().unwrap_or_default(),
            alerts_on: s.alerts.enabled,
            gust: opt_num(s.alerts.gust_above),
            frost: opt_num(s.alerts.frost_below),
            heat: opt_num(s.alerts.heat_above),
            rain_start: s.alerts.rain_start,
            stopped: s.alerts.stopped,
            theme: s.theme,
            clock_24h: s.clock_24h,
            month_first: s.month_first,
            decimal_comma: s.decimal_comma,
            tray: s.tray,
            remember_window: s.remember_window,
            start_on: crate::autostart::get().on,
            // A minute's wait unless already set otherwise.
            start_delay: Some(crate::autostart::get())
                .filter(|s| s.on)
                .map_or(60, |s| s.delay),
            tanks: TankDraft::from(s.tanks.as_ref()),
            hidden_cards: s
                .cards()
                .into_iter()
                .filter(|c| !c.1)
                .map(|c| c.0)
                .collect(),
            reset_order: false,
            units: s.units.clone(),
            backup_on: s.backup.enabled,
            backup_time: s.backup.time.clone(),
            backup_keep: s.backup.keep.to_string(),
        }
    }

    /// The settings this draft describes, on top of `base` for anything the
    /// form doesn't show, or what's wrong with it.
    fn to_settings(&self, base: &Settings) -> Result<Settings, String> {
        let alert = |label: &str, s: &str| -> Result<Option<f64>, String> {
            let t = s.trim().replace(',', ".");
            if t.is_empty() {
                return Ok(None);
            }
            t.parse::<f64>().map(Some).map_err(|_| {
                format!("{label} needs a number, or leave it empty to turn that alert off.")
            })
        };
        let poll: u64 = self
            .poll
            .trim()
            .parse()
            .map_err(|_| "Check every needs a whole number of seconds.".to_string())?;
        let opt = |s: &str| (!s.trim().is_empty()).then(|| s.trim().to_string());
        let latitude = parse_latitude(&self.latitude)?;
        let longitude = parse_longitude(&self.longitude)?;
        let tanks = self.tanks.to_tanks()?;
        let backup_time = isobar_core::backup::parse_time(&self.backup_time)
            .ok_or_else(|| "Back up at needs a time of day, such as 21:00 or 9 pm.".to_string())?;
        let keep: u32 = match self.backup_keep.trim().parse() {
            Ok(n) if (1..=365).contains(&n) => n,
            _ => return Err("Keep needs a number of copies from 1 to 365.".into()),
        };
        let order: Vec<NowCard> = if self.reset_order {
            NowCard::ALL.to_vec()
        } else {
            base.cards().into_iter().map(|c| c.0).collect()
        };
        let cards: Vec<(NowCard, bool)> = order
            .into_iter()
            .map(|c| (c, !self.hidden_cards.contains(&c)))
            .collect();
        Ok(Settings {
            station_name: if self.name.trim().is_empty() {
                "My station".into()
            } else {
                self.name.trim().into()
            },
            station_url: self.url.trim().into(),
            username: opt(&self.username),
            password: (!self.password.is_empty()).then(|| self.password.clone()),
            dayfile_path: opt(&self.dayfile),
            poll_seconds: poll.clamp(3, 600),
            theme: self.theme,
            clock_24h: self.clock_24h,
            month_first: self.month_first,
            decimal_comma: self.decimal_comma,
            tray: self.tray,
            remember_window: self.remember_window,
            rail_pinned: base.rail_pinned,
            forecast_correct: base.forecast_correct,
            latitude,
            longitude,
            place: opt(&self.place),
            tanks,
            now_cards: Vec::new(),
            alerts: Alerts {
                enabled: self.alerts_on,
                gust_above: alert("Gust at or above", &self.gust)?,
                frost_below: alert("Temperature at or below", &self.frost)?,
                heat_above: alert("Temperature at or above", &self.heat)?,
                rain_start: self.rain_start,
                stopped: self.stopped,
            },
            units: self.units.clone(),
            backup: crate::settings::Backup {
                enabled: self.backup_on,
                time: backup_time.format("%H:%M").to_string(),
                keep,
            },
        })
        .map(|mut s| {
            s.set_cards(&cards);
            s
        })
    }
}

/// "-33.9", "33.9 S" or "33.9°S"; empty is none.
fn parse_latitude(s: &str) -> Result<Option<f64>, String> {
    let t = s.trim().replace(',', ".").replace('°', "");
    if t.is_empty() {
        return Ok(None);
    }
    let (num, sign) = match t.chars().last().map(|c| c.to_ascii_uppercase()) {
        Some('S') => (&t[..t.len() - 1], -1.0),
        Some('N') => (&t[..t.len() - 1], 1.0),
        _ => (t.as_str(), 1.0),
    };
    match num.trim().parse::<f64>() {
        Ok(v) if (-90.0..=90.0).contains(&v) => Ok(Some(v * sign)),
        _ => Err(
            "Latitude needs a number of degrees from -90 to 90, such as -33.9 or 33.9 S.".into(),
        ),
    }
}

/// "145.9", "145.9 E" or "71.1°W"; empty is none.
fn parse_longitude(s: &str) -> Result<Option<f64>, String> {
    let t = s.trim().replace(',', ".").replace('°', "");
    if t.is_empty() {
        return Ok(None);
    }
    let (num, sign) = match t.chars().last().map(|c| c.to_ascii_uppercase()) {
        Some('W') => (&t[..t.len() - 1], -1.0),
        Some('E') => (&t[..t.len() - 1], 1.0),
        _ => (t.as_str(), 1.0),
    };
    match num.trim().parse::<f64>() {
        Ok(v) if (-180.0..=180.0).contains(&v) => Ok(Some(v * sign)),
        _ => Err(
            "Longitude needs a number of degrees from -180 to 180, such as 145.9 or 71.1 W.".into(),
        ),
    }
}

/// A place search under way, or its answer.
type Search = Arc<Mutex<Option<Result<Vec<isobar_core::forecast::Place>, String>>>>;

pub struct SettingsView {
    draft: Draft,
    saved: Draft,
    test: Arc<Mutex<Option<Test>>>,
    /// Looking for Cumulus MX on the local network, or what was found.
    find: Arc<Mutex<Option<Finding>>>,
    message: Option<(bool, String, Instant)>,
    confirm_clear: bool,
    busy_since: Option<Instant>,
    /// The folder typed or chosen for Isobar's files, and how moving there
    /// went.
    folder: String,
    folder_msg: Option<(bool, String)>,
    /// The place search: what's typed, and the search under way or done.
    query: String,
    search: Search,
    searching: bool,
    /// Why the tray readout couldn't start, set by the app.
    pub tray_problem: Option<String>,
    /// The shared folder typed or chosen, and how starting to share went.
    shared: String,
    shared_msg: Option<(bool, String)>,
    /// Settings found in a shared folder, for the app to start using.
    pub adopt: Option<Settings>,
    /// Showing the demo station: nothing changes on the computer.
    demo: bool,
}

impl SettingsView {
    pub fn new(s: &Settings) -> Self {
        // Note where the history was at the start, before any move.
        let _ = current_database();
        SettingsView {
            draft: Draft::from(s),
            saved: Draft::from(s),
            test: Arc::new(Mutex::new(None)),
            find: Arc::new(Mutex::new(None)),
            message: None,
            confirm_clear: false,
            busy_since: None,
            folder: crate::settings::Paths::locate()
                .folder
                .unwrap_or_else(crate::settings::Paths::suggested_folder)
                .display()
                .to_string(),
            folder_msg: None,
            query: String::new(),
            search: Arc::default(),
            searching: false,
            tray_problem: None,
            shared: crate::settings::Paths::locate()
                .shared
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            shared_msg: None,
            adopt: None,
            demo: false,
        }
    }

    /// Settings changed by another computer, through the shared folder.
    /// Anything being edited here stays as it is.
    pub fn reload(&mut self, s: &Settings) {
        let fresh = Draft::from(s);
        if self.draft == self.saved {
            self.draft = fresh.clone();
        }
        self.saved = fresh;
        self.message = Some((
            true,
            "Updated from the shared folder".into(),
            Instant::now(),
        ));
    }

    /// Called after the app has stored the settings.
    pub fn saved(&mut self, result: Result<(), String>) {
        match result {
            Ok(()) => {
                // The order has been put back; don't do it again next save.
                self.draft.reset_order = false;
                self.saved = self.draft.clone();
                self.message = Some((true, "Saved".into(), Instant::now()));
            }
            // Saved here, but not to the shared folder: it'll go across.
            Err(e) if e.starts_with("Saved") => {
                self.draft.reset_order = false;
                self.saved = self.draft.clone();
                self.message = Some((false, e, Instant::now()));
            }
            Err(e) => self.message = Some((false, format!("Couldn't save: {e}"), Instant::now())),
        }
    }

    /// The bar along the bottom with the save button. Returns settings to
    /// store when it's pressed.
    pub fn save_bar(&mut self, ui: &mut Ui, current: &Settings) -> Option<Settings> {
        let p = Palette::of(ui.ctx());
        let mut out = None;
        egui::Panel::bottom("save-bar")
            .show_separator_line(false)
            .frame(
                egui::Frame::new()
                    .fill(p.paper)
                    .stroke(egui::Stroke::new(1.0, p.grid))
                    .inner_margin(Margin::symmetric(32, 12)),
            )
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 16.0;
                    let dirty = self.draft != self.saved;
                    if ui::button(ui, "Save settings", Kind::Primary).clicked() {
                        let start = |d: &Draft| crate::autostart::Start {
                            on: d.start_on,
                            delay: d.start_delay,
                        };
                        let want = start(&self.draft);
                        let started = if self.demo || want == start(&self.saved) {
                            Ok(())
                        } else {
                            crate::autostart::set(want)
                        };
                        match started.and_then(|()| self.draft.to_settings(current)) {
                            Ok(s) => out = Some(s),
                            Err(e) => self.message = Some((false, e, Instant::now())),
                        }
                    }
                    if let Some((ok, text, at)) = &self.message {
                        if !*ok || at.elapsed() < Duration::from_secs(3) {
                            ui::text(
                                ui,
                                text,
                                theme::medium(14.0),
                                if *ok { p.ok } else { p.heat },
                            );
                        } else {
                            self.message = None;
                        }
                    } else if dirty {
                        ui::text(ui, "Unsaved changes", theme::body(14.0), p.ink2);
                    }
                });
            });
        out
    }

    /// Returns true if the person asked to try the demo station.
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        settings: &Settings,
        worker: &Handle,
    ) -> bool {
        let mut demo = false;
        self.demo = snap.demo;
        let p = Palette::of(ui.ctx());
        ui::h1(ui, "Settings");
        let width = ui.available_width().min(760.0);
        ui.vertical(|ui| {
            ui.set_max_width(width);
            ui.spacing_mut().item_spacing.y = 24.0;
            let first_run = !snap.demo && self.saved.url.trim().is_empty() && self.saved.dayfile.trim().is_empty() && snap.days.is_empty();
            if first_run {
                ui::notice(ui, "Welcome to Isobar. Enter your Cumulus MX address below (or press Find my station to look for it), test it, then save. To look around first, try the demo station: it has eight years of made-up weather.");
                ui.add_space(-12.0);
                demo = ui::button(ui, "Try the demo station", Kind::Secondary).clicked();
            }
            if snap.demo {
                ui::notice(ui, "You're looking at the demo station. To connect your own, close this window and open Isobar normally. Changes here last until you close it.");
            }
            self.station(ui, &p);
            self.history(ui, snap, worker, &p);
            self.tanks(ui, snap, worker, &p);
            self.alerts(ui, &p);
            self.now_cards(ui, settings, &p);
            ui::panel(ui, |ui| {
                ui::h2(ui, "Appearance");
                ui::field(ui, "Theme", None, |ui| {
                    let opts: Vec<(ThemeChoice, String)> = ThemeChoice::ALL.iter().map(|t| (*t, t.label().to_string())).collect();
                    if ui::select(ui, "theme", &mut self.draft.theme, &opts, 180.0) {
                        crate::app::apply_theme(ui.ctx(), self.draft.theme);
                    }
                });
                let station = snap.live.as_ref().map(|l| l.units.clone()).unwrap_or_default();
                ui::small(ui, "Units", p.ink2);
                ui::columns(ui, 4, 16.0, false, |i, ui| {
                    use isobar_core::units as un;
                    let (label, value, list, theirs): (&str, &mut String, &[&str], &str) = match i {
                        0 => ("Temperature", &mut self.draft.units.temp, &un::TEMPS, &station.temp),
                        1 => ("Rain", &mut self.draft.units.rain, &un::RAINS, &station.rain),
                        2 => ("Wind", &mut self.draft.units.wind, &un::WINDS, &station.wind),
                        _ => ("Pressure", &mut self.draft.units.press, &un::PRESSES, &station.press),
                    };
                    let mut opts: Vec<(usize, String)> = vec![(0, format!("Station's ({theirs})"))];
                    opts.extend(list.iter().enumerate().map(|(k, u)| (k + 1, u.to_string())));
                    let mut pick = list.iter().position(|u| u == value).map_or(0, |k| k + 1);
                    ui::field(ui, label, None, |ui| {
                        if ui::select(ui, &format!("unit-{i}"), &mut pick, &opts, 150.0) {
                            *value = if pick == 0 { String::new() } else { list[pick - 1].to_string() };
                        }
                    });
                });
                ui::small(ui, "Everything Isobar shows follows these, alert levels included; the history stays stored as the station sends it, so changing them loses nothing.", p.ink2);
                ui.add_space(6.0);
                ui::field(ui, "Times", None, |ui| {
                    let opts = [(true, "24-hour (16:52)".to_string()), (false, "12-hour (4:52 PM)".to_string())];
                    if ui::select(ui, "clock", &mut self.draft.clock_24h, &opts, 180.0) {
                        crate::format::set_24h(self.draft.clock_24h);
                    }
                });
                ui::columns(ui, 2, 16.0, false, |i, ui| {
                    if i == 0 {
                        ui::field(ui, "Dates", None, |ui| {
                            let opts = [
                                (false, "Day first (14 Oct 2026)".to_string()),
                                (true, "Month first (Oct 14, 2026)".to_string()),
                            ];
                            if ui::select(ui, "dates", &mut self.draft.month_first, &opts, 220.0) {
                                crate::format::set_style(self.draft.month_first, self.draft.decimal_comma);
                            }
                        });
                    } else {
                        ui::field(ui, "Decimal mark", None, |ui| {
                            let opts = [
                                (false, "Point (12.5)".to_string()),
                                (true, "Comma (12,5)".to_string()),
                            ];
                            if ui::select(ui, "decimals", &mut self.draft.decimal_comma, &opts, 180.0) {
                                crate::format::set_style(self.draft.month_first, self.draft.decimal_comma);
                            }
                        });
                    }
                });
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.draft.tray,
                    egui::RichText::new("Show a readout in the system tray").font(theme::body(15.0)),
                );
                ui::small(
                    ui,
                    "The temperature in the icon, and wind, rain, humidity and pressure in its tooltip. Click it to bring Isobar forward.",
                    p.ink2,
                );
                if let Some(problem) = self.tray_problem.as_ref().filter(|_| settings.tray) {
                    ui::small(
                        ui,
                        if cfg!(windows) {
                            "The tray readout couldn't start."
                        } else {
                            "The tray readout couldn't start: this desktop doesn't seem to have a tray. KDE, Xfce and Cinnamon have one; GNOME needs the AppIndicator extension."
                        },
                        p.warn,
                    )
                    .on_hover_text(problem);
                }
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.draft.remember_window,
                    egui::RichText::new("Open the window where I left it").font(theme::body(15.0)),
                );
                ui::small(
                    ui,
                    if cfg!(windows) {
                        "Same size, same place, same screen, maximised or not: handy when Isobar starts with the computer. If that screen has gone, Windows picks one."
                    } else {
                        "Same size and place, maximised or not: handy when Isobar starts with the computer. On Wayland the desktop chooses the place; the size still holds."
                    },
                    p.ink2,
                );
                ui.add_space(6.0);
                ui.checkbox(
                    &mut self.draft.start_on,
                    egui::RichText::new(crate::autostart::label()).font(theme::body(15.0)),
                );
                if self.draft.start_on {
                    ui::field(ui, "Wait before starting", None, |ui| {
                        let opts: Vec<(u32, String)> = crate::autostart::DELAYS
                            .iter()
                            .map(|&d| {
                                let words = match d {
                                    0 => "No wait".to_string(),
                                    d if d < 60 => format!("{d} seconds"),
                                    60 => "1 minute".to_string(),
                                    d => format!("{} minutes", d / 60),
                                };
                                (d, words)
                            })
                            .collect();
                        ui::select(ui, "start-delay", &mut self.draft.start_delay, &opts, 180.0);
                    });
                }
                ui::small(
                    ui,
                    if self.demo {
                        "Opens Isobar when you sign in. The demo station leaves this alone; it's set on your own station's Settings."
                    } else {
                        "Opens Isobar when you sign in. A wait gives the computer time to settle and join the network first. Open Isobar yourself during the wait and the delayed start leaves it at that."
                    },
                    p.ink2,
                );
            });
            self.files(ui, snap, &p);
            self.sharing(ui, snap, settings, &p);
            self.backups(ui, snap, worker, &p);
            about(ui, &p);
        });
        demo
    }

    fn station(&mut self, ui: &mut Ui, p: &Palette) {
        ui::panel(ui, |ui| {
            ui::h2(ui, "Station");
            let w = ui.available_width();
            ui::field(
                ui,
                "Name",
                Some("Shown at the top of the Now screen and in alerts."),
                |ui| {
                    ui::text_input(ui, &mut self.draft.name, "My station", w);
                },
            );
            ui::field(
                ui,
                "Cumulus MX address",
                Some("The address of the MX interface, usually port 8998. Isobar reads live conditions and daily history from it."),
                |ui| {
                    ui::text_input(ui, &mut self.draft.url, "http://192.168.1.20:8998", w);
                },
            );
            ui::columns(ui, 2, 16.0, false, |i, ui| {
                let half = ui.available_width();
                if i == 0 {
                    ui::field(ui, "Username", None, |ui| {
                        ui::text_input(ui, &mut self.draft.username, "", half)
                    });
                } else {
                    ui::field(ui, "Password", None, |ui| {
                        ui.add(
                            egui::TextEdit::singleline(&mut self.draft.password)
                                .password(true)
                                .font(theme::medium(14.0))
                                .desired_width(half)
                                .margin(Margin::symmetric(10, 8)),
                        )
                    });
                }
            });
            ui.add_space(-6.0);
            let place = if self.saved.password.is_empty() {
                String::new()
            } else {
                format!(" {}", crate::keychain::place())
            };
            ui::para(
                ui,
                format!("Only needed if you've secured the MX interface.{place}"),
                theme::body(13.0),
                p.ink2,
                560.0,
            );
            ui::columns(ui, 3, 16.0, false, |i, ui| match i {
                0 => {
                    ui::field(ui, "Check every (seconds)", None, |ui| {
                        ui::text_input(ui, &mut self.draft.poll, "10", 120.0)
                    });
                }
                1 => {
                    ui::field(ui, "Latitude", None, |ui| {
                        ui::text_input(ui, &mut self.draft.latitude, "Worked out", 120.0)
                    });
                }
                _ => {
                    ui::field(ui, "Longitude", None, |ui| {
                        ui::text_input(ui, &mut self.draft.longitude, "e.g. 145.9", 120.0)
                    });
                }
            });
            ui.add_space(-6.0);
            ui::para(ui, "In degrees, south and west negative: -33.9 and 151.2 for Sydney. Seasons uses the latitude for day length, and to estimate evaporation if the station doesn't record it; left empty, Isobar works it out from the day's sunrise and sunset. The forecast needs both. Find your town below to fill them in.", theme::body(13.0), p.ink2, 560.0);
            self.place_search(ui, p);

            ui.horizontal(|ui| {
                let running = matches!(*self.test.lock().unwrap(), Some(Test::Running));
                if ui::button(ui, "Test connection", Kind::Secondary).clicked() && !running {
                    self.start_test(ui.ctx());
                }
                let finding = matches!(*self.find.lock().unwrap(), Some(Finding::Running));
                if ui::button(
                    ui,
                    if finding {
                        "Looking…"
                    } else {
                        "Find my station"
                    },
                    Kind::Secondary,
                )
                .on_hover_text(
                    "Look for Cumulus MX on this computer and the local network (port 8998).",
                )
                .clicked()
                    && !finding
                    && !self.demo
                {
                    self.start_find(ui.ctx());
                }
            });
            self.found(ui, p);
            let state = self.test.lock().unwrap();
            match state.as_ref().map(|t| match t {
                Test::Running => None,
                Test::Done(r) => Some(r.as_ref()),
            }) {
                None => {}
                Some(None) => {
                    ui::text(ui, "Connecting…", theme::body(14.0), p.ink2);
                }
                Some(Some(Ok(r))) => {
                    ui::text(
                        ui,
                        format!(
                            "Connected. {}{}, {} {}, {}% humidity.",
                            num(r.temp, 1),
                            r.units.temp,
                            num(r.pressure, 1),
                            r.units.press,
                            num(r.humidity, 0)
                        ),
                        theme::medium(14.0),
                        p.ok,
                    );
                }
                Some(Some(Err(e))) => {
                    ui::para(
                        ui,
                        format!(
                            "{}. Check the address is your MX interface (port 8998 by default) and that this computer can reach it.",
                            format::capitalise(e)
                        ),
                        theme::body(14.0),
                        p.heat,
                        700.0,
                    );
                }
            }
        });
    }

    /// Where Isobar keeps its settings, history and reports, and moving
    /// them all to one folder.
    fn files(&mut self, ui: &mut Ui, snap: &Snapshot, p: &Palette) {
        use crate::settings::{looks_like_network, Paths};
        ui::panel(ui, |ui| {
            ui::h2(ui, "Isobar's files");
            if snap.demo {
                ui::small(ui, "The demo station keeps nothing on disk.", p.ink2);
                return;
            }
            let now = Paths::locate();
            ui::para(
                ui,
                match &now.folder {
                    Some(f) => format!("All in {}.", f.display()),
                    None => "In the usual folders for your system's apps.".into(),
                },
                theme::body(14.0),
                p.ink,
                600.0,
            );
            ui::small(ui, format!("Settings: {}", now.settings.display()), p.ink2);
            ui::small(ui, format!("History: {}", now.database.display()), p.ink2);
            ui::small(ui, format!("Reports: {}", now.reports.display()), p.ink2);
            if let Some(from) = Paths::pending_move() {
                ui::small(
                    ui,
                    format!(
                        "The history is still at {} and moves across when Isobar next starts.",
                        from.display()
                    ),
                    p.warn,
                );
            }
            ui.add_space(4.0);
            ui::para(
                ui,
                "To keep everything together, in Settings, History and Reports folders, choose a folder below: somewhere your backup covers, such as Documents. If the folder already has Isobar's files in it (from another computer, or before a reinstall), Isobar uses those.",
                theme::body(13.0),
                p.ink2,
                600.0,
            );
            let mut chosen: Option<Option<std::path::PathBuf>> = None;
            ui.horizontal(|ui| {
                ui::text_input(ui, &mut self.folder, "", 420.0);
                if ui::button(ui, "Choose…", Kind::Secondary).clicked() {
                    if let Some(f) = rfd::FileDialog::new()
                        .set_title("Choose a folder for Isobar's files")
                        .set_directory(
                            Paths::suggested_folder()
                                .parent()
                                .unwrap_or(std::path::Path::new(".")),
                        )
                        .pick_folder()
                    {
                        self.folder = f.display().to_string();
                    }
                }
            });
            let typed = std::path::PathBuf::from(self.folder.trim());
            if looks_like_network(&typed) {
                ui::small(
                    ui,
                    "That looks like a network folder. The history database can be damaged if it's opened over a network, so choose a folder on this computer and let your backup copy it.",
                    p.heat,
                );
            }
            ui.horizontal(|ui| {
                if ui::button(ui, "Keep Isobar's files here", Kind::Primary).clicked() {
                    chosen = Some(if self.folder.trim().is_empty() {
                        None
                    } else {
                        Some(typed.clone())
                    });
                }
                if now.folder.is_some()
                    && ui::button(ui, "Back to the usual folders", Kind::Secondary).clicked()
                {
                    chosen = Some(None);
                }
            });
            if let Some(folder) = chosen {
                self.folder_msg = Some(match Paths::choose(folder, &now) {
                    Ok(m) => (true, m),
                    Err(e) => (false, format!("Couldn't move Isobar's files: {e}.")),
                });
            }
            if let Some((ok, msg)) = &self.folder_msg {
                ui::para(
                    ui,
                    msg,
                    theme::body(13.0),
                    if *ok { p.ok } else { p.heat },
                    600.0,
                );
                if *ok
                    && Paths::locate().database != current_database()
                    && ui::button(ui, "Restart Isobar now", Kind::Secondary).clicked()
                {
                    restart(ui.ctx());
                }
            }
        });
    }

    /// Settings and the tank record in a folder shared with another
    /// computer running Isobar.
    fn sharing(&mut self, ui: &mut Ui, snap: &Snapshot, settings: &Settings, p: &Palette) {
        use crate::settings::Paths;
        ui::panel(ui, |ui| {
            ui::h2(ui, "Sharing with another computer");
            if snap.demo {
                ui::small(ui, "The demo station keeps nothing on disk.", p.ink2);
                return;
            }
            let now = Paths::locate();
            ui::para(
                ui,
                "Running Isobar on a second computer too? Keep the settings and the tank record in a folder both can reach, such as a network share or a synced folder, and a change on one shows up on the other within a few seconds. Each computer keeps its own history, rebuilt from MX, so only small files cross the network. The MX password stays in each computer's keychain, so enter it once on each.",
                theme::body(13.0),
                p.ink2,
                600.0,
            );
            match &now.shared {
                Some(dir) => ui::small(ui, format!("Shared through {}.", dir.display()), p.ink),
                None => ui::small(
                    ui,
                    "Not shared: the settings are this computer's alone.",
                    p.ink2,
                ),
            };
            if let Some(problem) =
                crate::settings::shared_problem().filter(|_| now.shared.is_some())
            {
                ui::small(ui, problem, p.warn);
            }
            let mut pick: Option<Option<std::path::PathBuf>> = None;
            ui.horizontal(|ui| {
                ui::text_input(
                    ui,
                    &mut self.shared,
                    if cfg!(windows) {
                        r"\\nas\Isobar"
                    } else {
                        "/mnt/nas/Isobar"
                    },
                    420.0,
                );
                if ui::button(ui, "Choose…", Kind::Secondary).clicked() {
                    if let Some(f) = rfd::FileDialog::new()
                        .set_title("Choose a shared folder for Isobar's settings")
                        .pick_folder()
                    {
                        self.shared = f.display().to_string();
                    }
                }
            });
            ui.horizontal(|ui| {
                if ui::button(ui, "Share settings here", Kind::Primary).clicked()
                    && !self.shared.trim().is_empty()
                {
                    pick = Some(Some(std::path::PathBuf::from(self.shared.trim())));
                }
                if now.shared.is_some() && ui::button(ui, "Stop sharing", Kind::Secondary).clicked()
                {
                    pick = Some(None);
                }
            });
            if let Some(folder) = pick {
                let starting = folder.is_some();
                self.shared_msg = Some(match Paths::share(folder, settings) {
                    Ok(Some(theirs)) => {
                        self.adopt = Some(theirs);
                        (true, "Found settings there already, and Isobar is using them now. The tank record follows within a minute.".into())
                    }
                    Ok(None) if starting => (
                        true,
                        "Shared. Point Isobar on the other computer at the same folder.".into(),
                    ),
                    Ok(None) => {
                        crate::settings::set_shared_problem(None);
                        (
                            true,
                            "Stopped sharing. This computer keeps its own copy of the settings."
                                .into(),
                        )
                    }
                    Err(e) => (false, format!("Couldn't share the settings: {e}.")),
                });
            }
            if let Some((ok, msg)) = &self.shared_msg {
                ui::para(
                    ui,
                    msg,
                    theme::body(13.0),
                    if *ok { p.ok } else { p.heat },
                    600.0,
                );
            }
        });
    }

    fn backups(&mut self, ui: &mut Ui, snap: &Snapshot, worker: &Handle, p: &Palette) {
        ui::panel(ui, |ui| {
            ui::h2(ui, "Nightly backup");
            if snap.demo {
                ui::small(ui, "The demo station has nothing to back up.", p.ink2);
                return;
            }
            let dir = crate::settings::Paths::locate().backups;
            ui::para(
                ui,
                "The history is always open while Isobar runs, so a backup program copying it can catch it half written. Once a day Isobar writes a complete copy of the history and settings into a backups folder, where nothing touches it again, for your backup to pick up. Set it a little before your backup runs. If the computer's off at that time, Isobar makes it next time it's running.",
                theme::body(13.0),
                p.ink2,
                600.0,
            );
            ui.checkbox(
                &mut self.draft.backup_on,
                egui::RichText::new("Make a copy every day").font(theme::body(15.0)),
            );
            ui::columns(ui, 3, 16.0, false, |i, ui| match i {
                0 => {
                    ui::field(ui, "Back up at", None, |ui| {
                        ui::text_input(ui, &mut self.draft.backup_time, "21:00", 120.0)
                    });
                }
                1 => {
                    ui::field(ui, "Copies to keep", None, |ui| {
                        ui::text_input(ui, &mut self.draft.backup_keep, "7", 120.0)
                    });
                }
                _ => {}
            });
            ui::small(ui, format!("Folder: {}", dir.display()), p.ink2);
            let state = worker.lock().backup.clone();
            match &state.last {
                Some((at, file)) => ui::small(
                    ui,
                    format!(
                        "Last copy: {}, {}",
                        crate::format::time_and_date(*at),
                        file.file_name().unwrap_or_default().to_string_lossy()
                    ),
                    p.ink2,
                ),
                None => ui::small(ui, "No copy made yet.", p.ink2),
            };
            if let Some(e) = &state.error {
                ui::small(ui, e, p.heat);
            }
            ui.horizontal(|ui| {
                if ui::button(ui, "Back up now", Kind::Secondary).clicked() {
                    worker.send(Cmd::BackUpNow);
                }
                if dir.exists() && ui::button(ui, "Open the folder", Kind::Secondary).clicked() {
                    crate::views::reports::open_in_background(dir.clone());
                }
            });
        });
    }

    /// Find a town by name and fill in its latitude and longitude.
    fn place_search(&mut self, ui: &mut Ui, p: &Palette) {
        if !self.draft.place.is_empty() {
            ui::small(ui, format!("Location: {}", self.draft.place), p.ink2);
        }
        let mut go = false;
        ui.horizontal(|ui| {
            let resp = ui::text_input(ui, &mut self.query, "Find a town or suburb", 300.0);
            go |= resp.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter));
            go |= ui::button(ui, "Find", Kind::Secondary).clicked();
            if self.searching {
                ui::small(ui, "Looking…", p.ink2);
            }
        });
        if go && !self.query.trim().is_empty() && !self.searching {
            self.searching = true;
            *self.search.lock().unwrap() = None;
            let (slot, ctx, name) = (self.search.clone(), ui.ctx().clone(), self.query.clone());
            std::thread::spawn(move || {
                let found = isobar_core::forecast::search(isobar_core::forecast::SEARCH_URL, &name)
                    .map_err(|e| format!("Couldn't search for places: {e}"));
                *slot.lock().unwrap() = Some(found);
                ctx.request_repaint();
            });
        }
        let answer = self.search.lock().unwrap().clone();
        match answer {
            None => {}
            Some(Err(e)) => {
                self.searching = false;
                ui::small(ui, e, p.heat);
            }
            Some(Ok(places)) => {
                self.searching = false;
                if places.is_empty() {
                    ui::small(ui, "No places by that name. Try the nearest town.", p.ink2);
                }
                let mut picked = None;
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(6.0, 6.0);
                    for (k, place) in places.iter().enumerate() {
                        if ui::chip(ui, &place.label(), false).clicked() {
                            picked = Some(k);
                        }
                    }
                });
                if let Some(k) = picked {
                    let place = &places[k];
                    self.draft.latitude = format!("{:.3}", place.latitude);
                    self.draft.longitude = format!("{:.3}", place.longitude);
                    self.draft.place = place.label();
                    *self.search.lock().unwrap() = None;
                    self.query.clear();
                }
            }
        }
    }

    fn start_find(&mut self, ctx: &egui::Context) {
        *self.find.lock().unwrap() = Some(Finding::Running);
        let slot = self.find.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let me = isobar_core::mx::local_address();
            let found = isobar_core::mx::find_stations(
                &isobar_core::mx::neighbours(me),
                isobar_core::mx::MX_PORT,
            );
            *slot.lock().unwrap() = Some(Finding::Done(found, me));
            ctx.request_repaint();
        });
    }

    /// What "Find my station" found, each with a button to use it.
    fn found(&mut self, ui: &mut Ui, p: &Palette) {
        let mut pick: Option<String> = None;
        {
            let state = self.find.lock().unwrap();
            match state.as_ref() {
                None => {}
                Some(Finding::Running) => {
                    ui::text(
                        ui,
                        "Looking for Cumulus MX on this computer and the local network. This takes a few seconds…",
                        theme::body(14.0),
                        p.ink2,
                    );
                }
                Some(Finding::Done(found, me)) if found.is_empty() => {
                    let net = me.map_or("this computer".to_string(), |ip| {
                        let [a, b, c, _] = ip.octets();
                        format!("this computer and the network {a}.{b}.{c}.x")
                    });
                    ui::para(
                        ui,
                        format!(
                            "No Cumulus MX found on {net} at port 8998. Check MX is running, and that its computer is on the same network as this one. If MX uses another port, or the station is somewhere else, type its address above."
                        ),
                        theme::body(14.0),
                        p.heat,
                        700.0,
                    );
                }
                Some(Finding::Done(found, _)) => {
                    ui::text(
                        ui,
                        if found.len() == 1 {
                            "Found Cumulus MX:"
                        } else {
                            "Found these:"
                        },
                        theme::medium(14.0),
                        p.ok,
                    );
                    for f in found {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 12.0;
                            ui::text(ui, &f.url, theme::medium(14.0), p.ink);
                            let about = match (&f.version, &f.reading) {
                                (Some(v), Some(t)) => format!("MX {v}, {t} now"),
                                (Some(v), None) => format!("MX {v}"),
                                _ => "asks for a login".into(),
                            };
                            ui::small(ui, about, p.ink2);
                            let using = self.draft.url.trim() == f.url;
                            if ui::chip(ui, if using { "In use" } else { "Use this" }, using)
                                .clicked()
                            {
                                pick = Some(f.url.clone());
                            }
                        });
                    }
                }
            }
        }
        if let Some(url) = pick {
            self.draft.url = url;
        }
    }

    fn start_test(&mut self, ctx: &egui::Context) {
        let url = self.draft.url.trim().to_string();
        if url.is_empty() {
            *self.test.lock().unwrap() = Some(Test::Done(Box::new(Err(
                "Enter your station's address first".into(),
            ))));
            return;
        }
        let user = (!self.draft.username.trim().is_empty())
            .then(|| self.draft.username.trim().to_string());
        let pass = (!self.draft.password.is_empty()).then(|| self.draft.password.clone());
        *self.test.lock().unwrap() = Some(Test::Running);
        let slot = self.test.clone();
        let ctx = ctx.clone();
        std::thread::spawn(move || {
            let result = MxClient::new(&url, user, pass)
                .and_then(|c| c.current())
                .map_err(|e| e.to_string());
            *slot.lock().unwrap() = Some(Test::Done(Box::new(result)));
            ctx.request_repaint();
        });
    }

    fn history(&mut self, ui: &mut Ui, snap: &Snapshot, worker: &Handle, p: &Palette) {
        let outcome = worker.lock().history_outcome.clone();
        if outcome.is_some() {
            self.busy_since = None;
        }
        ui::panel(ui, |ui| {
            ui::h2(ui, "History");
            let s = &snap.status;
            let line = match s.sync_progress {
                Some((d, t)) if s.syncing => format!("Downloading {d} of {t} days…"),
                _ => format!(
                    "{} days stored. Last updated {}.",
                    s.day_count,
                    format::ago(s.last_sync, snap.now_ms)
                ),
            };
            ui::muted(ui, line);
            if let Some(b) = &s.backfill {
                let when = format::ago(Some(b.at), snap.now_ms);
                let text = match (b.points, b.failed.is_empty()) {
                    (0, false) => format!(
                        "MX didn't send its recent detail ({when}), so the 24-hour charts only show what Isobar recorded itself."
                    ),
                    (n, _) => format!("Recent detail: {n} readings from MX's graph data, {when}."),
                };
                let resp = ui::muted(ui, text);
                if !b.failed.is_empty() {
                    let why: Vec<String> = b
                        .failed
                        .iter()
                        .map(|(f, e)| format!("{f}.json: {e}"))
                        .collect();
                    resp.on_hover_text(why.join("\n"));
                }
            }
            ui::field(
                ui,
                "Dayfile on this computer",
                Some("Use this instead of a station address to read dayfile.txt directly, for example from a shared folder. Isobar re-reads it when it changes."),
                |ui| {
                    ui.horizontal(|ui| {
                        let w = ui.available_width() - 130.0;
                        ui::text_input(ui, &mut self.draft.dayfile, "Only needed without a station address", w);
                        if ui::button(ui, "Choose file", Kind::Secondary).clicked() {
                            if let Some(path) = pick_dayfile() {
                                self.draft.dayfile = path.display().to_string();
                            }
                        }
                    });
                },
            );
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if ui::button(ui, "Download history again", Kind::Secondary).clicked() {
                    worker.lock().history_outcome = None;
                    self.busy_since = Some(Instant::now());
                    worker.send(Cmd::Sync { force: true });
                }
                if ui::button(ui, "Import a dayfile", Kind::Secondary).clicked() {
                    if let Some(path) = pick_dayfile() {
                        worker.lock().history_outcome = None;
                        self.busy_since = Some(Instant::now());
                        worker.send(Cmd::Import(path));
                    }
                }
                if ui::button(ui, "Delete local history", Kind::Danger).clicked() {
                    self.confirm_clear = true;
                }
            });
            if self.confirm_clear {
                ui::para(
                    ui,
                    "Delete all daily history stored by Isobar on this computer? Your station's own files are not touched, and the history downloads again from the station.",
                    theme::body(14.0),
                    p.ink,
                    640.0,
                );
                ui.horizontal(|ui| {
                    if ui::button(ui, "Delete it", Kind::Danger).clicked() {
                        worker.lock().history_outcome = None;
                        worker.send(Cmd::ClearHistory);
                        self.confirm_clear = false;
                    }
                    if ui::button(ui, "Keep it", Kind::Secondary).clicked() {
                        self.confirm_clear = false;
                    }
                });
            }
            if self.busy_since.is_some() {
                ui::text(ui, "Working…", theme::body(14.0), p.ink2);
            } else if let Some(o) = outcome {
                ui::para(
                    ui,
                    o.text,
                    theme::medium(14.0),
                    if o.ok { p.ok } else { p.heat },
                    700.0,
                );
            }
        });
    }

    fn tanks(&mut self, ui: &mut Ui, snap: &Snapshot, worker: &Handle, p: &Palette) {
        let outcome = worker.lock().tank_outcome.clone();
        let unsaved = self.draft.tanks != self.saved.tanks;
        ui::panel(ui, |ui| {
            ui::h2(ui, "Rainwater tanks");

            ui::para(ui, "For the Tanks page: how much the roof catches and how full the tanks are, worked out day by day from the rain and what the house uses. Leave these empty if you don't have tanks.", theme::body(14.0), p.ink2, 600.0);
            let t = &mut self.draft.tanks;
            {
                let mut fields = [
                    ("Roof area (m²)", &mut t.roof, "e.g. 385"),
                    ("Use a day (litres)", &mut t.use_per_day, "e.g. 290"),
                    ("Keep above (litres)", &mut t.keep_above, "e.g. 3000"),
                ]
                .map(Some);
                ui::columns(ui, 3, 16.0, false, |i, ui| {
                    let w = ui.available_width();
                    if let Some((label, value, hint)) = fields[i].take() {
                        ui::field(ui, label, None, |ui| ui::text_input(ui, value, hint, w));
                    }
                });
            }
            ui::field(ui, "Tanks", None, |ui| {
                let opts: Vec<(usize, String)> = (1..=MAX_TANKS)
                    .map(|n| {
                        (
                            n,
                            if n == 1 {
                                "1 tank".to_string()
                            } else {
                                format!("{n} tanks")
                            },
                        )
                    })
                    .collect();
                ui::select(ui, "tank-count", &mut t.count, &opts, 180.0)
            });
            for k in 0..t.count.clamp(1, MAX_TANKS) {
                let (litres, diameter) = (&mut t.litres[k], &mut t.diameter[k]);
                let mut fields = [
                    (format!("Tank {} litres", k + 1), litres, "e.g. 22500"),
                    (
                        format!("Tank {} inside diameter (mm)", k + 1),
                        diameter,
                        "Optional",
                    ),
                ]
                .map(Some);
                ui::columns(ui, 3, 16.0, false, |i, ui| {
                    let w = ui.available_width();
                    if let Some((label, value, hint)) = fields.get_mut(i).and_then(Option::take) {
                        ui::field(ui, &label, None, |ui| ui::text_input(ui, value, hint, w));
                    }
                });
            }
            ui.add_space(-6.0);
            ui::para(ui, "Isobar treats the tanks as linked, filling and emptying together. Keep above is the level to plan around, such as where the pump starts drawing air. The diameters are only needed to give the level as a depth of water.", theme::body(13.0), p.ink2, 600.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui.vertical(|ui| {
                    ui::field(ui, "Known level", None, |ui| {
                        ui::text_input(ui, &mut t.known, "e.g. full, 26400 or 1350 mm", 220.0)
                    });
                });
                ui.vertical(|ui| {
                    ui::field(ui, "At the end of", None, |ui| {
                        let y = chrono::Local::now().year();
                        ui::date_input(ui, "tank-known", &mut t.known_date, 2000..=y)
                    });
                });
            });
            ui.add_space(-6.0);
            ui::para(ui, "The level on a day you know it: \"full\" after the tanks overflowed, litres, or a depth you measured such as 1350 mm. Isobar works forward from it.", theme::body(13.0), p.ink2, 600.0);

            // Below the boxes, so appearing mid-typing doesn't move them.
            if unsaved {
                ui::notice(ui, "These tank details aren't saved yet. Press Save settings at the bottom to keep them.");
            }
            let log = &snap.tank_log;
            let line = match (log.first(), log.last()) {
                (Some(a), Some(b)) => format!(
                    "Tank record: {} days, {} to {}{}. Isobar uses its rain wherever your station has no day of its own, and its daily use and adjustments.",
                    crate::views::tanks::litres(log.len() as f64),
                    format::nice_date(a.date),
                    format::nice_date(b.date),
                    log.iter()
                        .rev()
                        .find(|d| d.rain.is_some())
                        .filter(|d| d.date != b.date)
                        .map_or(String::new(), |d| format!(", with rain to {}", format::nice_date(d.date)))
                ),
                _ => "No tank record. Import a spreadsheet you've kept (Excel, LibreOffice or CSV) with a Date column and an mm column, and optionally Use (litres a day) and Adjust (litres added or taken out).".into(),
            };
            ui::para(ui, line, theme::body(14.0), p.ink2, 640.0);
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 10.0;
                if ui::button(ui, "Import a tank record", Kind::Secondary).clicked() {
                    if let Some(path) = rfd::FileDialog::new()
                        .set_title("Choose your tank or rainfall spreadsheet")
                        .add_filter("Spreadsheet or CSV", &["xlsx", "xlsm", "xls", "ods", "csv"])
                        .add_filter("All files", &["*"])
                        .pick_file()
                    {
                        worker.lock().tank_outcome = None;
                        worker.send(Cmd::ImportTankLog(path));
                    }
                }
                if !log.is_empty() && ui::button(ui, "Delete the record", Kind::Danger).clicked() {
                    worker.send(Cmd::ClearTankLog);
                }
            });
            if let Some(o) = outcome {
                ui::para(
                    ui,
                    o.text,
                    theme::medium(14.0),
                    if o.ok { p.ok } else { p.heat },
                    700.0,
                );
            }
        });
    }

    fn now_cards(&mut self, ui: &mut Ui, settings: &Settings, p: &Palette) {
        ui::panel(ui, |ui| {
            ui::h2(ui, "Now screen");
            ui::para(ui, "The cards under the thermograph. Turn off the ones you don't need; to move a card, drag it by its name on Now.", theme::body(14.0), p.ink2, 600.0);
            let order: Vec<NowCard> = if self.draft.reset_order {
                NowCard::ALL.to_vec()
            } else {
                settings.cards().into_iter().map(|c| c.0).collect()
            };
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing = egui::vec2(18.0, 8.0);
                for card in order {
                    let mut on = !self.draft.hidden_cards.contains(&card);
                    let note = match card {
                        NowCard::Indoor => " (when the station has indoor readings)",
                        NowCard::Tanks => " (once tanks are set up)",
                        NowCard::Fire => " (indicative, from your own readings)",
                        _ => "",
                    };
                    if ui
                        .checkbox(
                            &mut on,
                            egui::RichText::new(format!("{}{note}", card.label()))
                                .font(theme::body(15.0)),
                        )
                        .changed()
                    {
                        if on {
                            self.draft.hidden_cards.retain(|c| *c != card);
                        } else {
                            self.draft.hidden_cards.push(card);
                            self.draft.hidden_cards.sort();
                        }
                    }
                }
            });
            ui.checkbox(
                &mut self.draft.reset_order,
                egui::RichText::new("Put the cards back in the usual order")
                    .font(theme::body(15.0)),
            );
        });
    }

    fn alerts(&mut self, ui: &mut Ui, p: &Palette) {
        ui::panel(ui, |ui| {
            ui::h2(ui, "Alerts");
            ui.checkbox(
                &mut self.draft.alerts_on,
                egui::RichText::new("Show desktop notifications").font(theme::body(15.0)),
            );
            ui::columns(ui, 3, 16.0, false, |i, ui| {
                let w = ui.available_width();
                let (label, value, hint) = match i {
                    0 => ("Gust at or above", &mut self.draft.gust, "Off"),
                    1 => ("Temperature at or below", &mut self.draft.frost, "Off"),
                    _ => ("Temperature at or above", &mut self.draft.heat, "Off"),
                };
                ui::field(ui, label, None, |ui| ui::text_input(ui, value, hint, w));
            });
            ui::para(
                ui,
                "In the units Isobar shows (Appearance, below). Leave a box empty to turn that alert off. Each alerts at most once a day, gusts at most every three hours.",
                theme::body(13.0),
                p.ink2,
                600.0,
            );
            ui.checkbox(
                &mut self.draft.rain_start,
                egui::RichText::new("Rain starting after three dry hours").font(theme::body(15.0)),
            );
            ui.checkbox(
                &mut self.draft.stopped,
                egui::RichText::new("The station stops sending data to MX").font(theme::body(15.0)),
            );
            ui.with_layout(Layout::top_down(Align::Min), |_| {});
        });
    }
}

fn pick_dayfile() -> Option<std::path::PathBuf> {
    rfd::FileDialog::new()
        .set_title("Choose a Cumulus dayfile")
        .add_filter("Cumulus dayfile", &["txt", "csv"])
        .add_filter("All files", &["*"])
        .pick_file()
}

/// The history this run of Isobar opened, which a move only changes at the
/// next start.
fn current_database() -> std::path::PathBuf {
    use std::sync::OnceLock;
    static AT_START: OnceLock<std::path::PathBuf> = OnceLock::new();
    AT_START
        .get_or_init(|| crate::settings::Paths::locate().database)
        .clone()
}

/// Start Isobar again: a new copy, then close this one.
fn restart(ctx: &egui::Context) {
    if let Ok(exe) = std::env::current_exe() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        if std::process::Command::new(exe).args(args).spawn().is_ok() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        }
    }
}

/// The version.
fn about(ui: &mut Ui, p: &Palette) {
    ui::panel(ui, |ui| {
        ui::h2(ui, "About Isobar");
        ui::text(
            ui,
            format!("Version {}", env!("CARGO_PKG_VERSION")),
            theme::semi(15.0),
            p.ink,
        );
        ui::small(
            ui,
            "A companion to Cumulus MX. Releases and the user guide are on GitHub: github.com/TimsterAudio/Isobar",
            p.ink2,
        );
    });
}

#[cfg(test)]
mod tests {
    use super::parse_latitude;

    #[test]
    fn reads_latitudes() {
        assert_eq!(parse_latitude(""), Ok(None));
        assert_eq!(parse_latitude("-33.9"), Ok(Some(-33.9)));
        assert_eq!(parse_latitude("33,9 S"), Ok(Some(-33.9)));
        assert_eq!(parse_latitude("51.5°N"), Ok(Some(51.5)));
        assert!(parse_latitude("123").is_err());
        assert!(parse_latitude("north").is_err());
    }

    #[test]
    fn reads_tank_fields() {
        use super::TankDraft;
        let mut d = TankDraft::from(None);
        assert_eq!(d.to_tanks(), Ok(None));
        d.roof = "385".into();
        assert!(d.to_tanks().is_err(), "needs the litres too");
        d.count = 2;
        d.litres[0] = "22,500".into();
        assert!(d.to_tanks().is_err(), "tank 2 needs its litres");
        d.litres[1] = "22500".into();
        d.litres[2] = "999".into();
        d.use_per_day = "290".into();
        d.known = "full".into();
        let t = d.to_tanks().unwrap().unwrap();
        assert_eq!(t.capacity(), 45_000.0);
        assert_eq!(t.known.unwrap().litres, 45_000.0);
        d.known = "1350 mm".into();
        assert!(d.to_tanks().is_err(), "a depth needs the diameter");
        d.diameter = ["3530".into(), "3530".into(), String::new(), String::new()];
        let l = d.to_tanks().unwrap().unwrap().known.unwrap().litres;
        assert!((l - 26_424.3).abs() < 0.1);
        assert_eq!(t.tanks.len(), 2, "only the tanks chosen count");
        let back = TankDraft::from(Some(&t));
        assert_eq!((back.known.as_str(), back.count), ("full", 2));
    }
}
