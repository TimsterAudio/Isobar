//! Insights: unusual days measured against the seasonal normal for that date,
//! a records board, a monthly climate table and prevailing-wind roses.

use chrono::{Datelike, Duration, NaiveDate, TimeZone};
use eframe::egui::{self, vec2, Align, Layout, Ui};
use isobar_core::analytics::{
    self as an, Anomaly, Field, MonthClimate, RecordRow, RecordUnit, RecordWhen, Tone, COMPASS16,
};

use isobar_core::seasons::{self as se, Hemisphere};
use isobar_core::trends as tr;

use crate::app::{Route, Snapshot};
use crate::chart::{Chart, Series, XAxis};
use crate::dial;
use crate::format::{self, nice_date, num, signed, MONTHS};
use crate::settings::Settings;
use crate::theme::{self, Palette};
use crate::ui::{self, cell, col};

struct Cache {
    key: (u64, usize, bool),
    anomalies: Option<Vec<Anomaly>>,
    records: Vec<RecordRow>,
    climate: Vec<MonthClimate>,
    rose_all: ([usize; 16], usize),
    rose_year: ([usize; 16], usize),
    intensity: Vec<an::IntensityYear>,
    wettest_hours: Vec<(NaiveDate, f64)>,
    spells: Vec<an::DrySpell>,
    dry_now: Option<an::DrySpell>,
    last_rain: Option<(NaiveDate, f64)>,
    falls: Vec<an::PressureFall>,
    rose_seasons: [([usize; 16], usize); 4],
    gusts: Vec<an::GustDay>,
    gust_months: ([Option<f64>; 12], Option<f64>),
    hemisphere: Hemisphere,
    trend: Option<isobar_core::trends::TempTrend>,
    run_months: Vec<tr::RunMonth>,
    windiest: Vec<(NaiveDate, f64)>,
    run_years: Vec<(i32, f64, usize)>,
    year_records: Vec<tr::YearRecords>,
    ranges: Vec<tr::RangeMonth>,
    year: i32,
}

pub struct Insights {
    window: usize,
    this_year: bool,
    /// The wind roses by season rather than by year.
    by_season: bool,
    cache: Option<Cache>,
    /// The long view, for the model's and the history's versions and the
    /// units.
    long: Option<((u64, u64, String), Option<isobar_core::model::LongView>)>,
}

impl Default for Insights {
    fn default() -> Self {
        Insights {
            window: 90,
            this_year: false,
            by_season: false,
            cache: None,
            long: None,
        }
    }
}

impl Insights {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        settings: &Settings,
        worker: &crate::worker::Handle,
        go: &mut Option<Route>,
    ) {
        ui::h1(ui, "Insights");
        let days = snap.days.as_slice();
        let Some(last) = days.last().map(|d| d.date) else {
            ui::panel(ui, |ui| {
                if ui::empty(
                    ui,
                    "No history yet",
                    "Records, anomalies and climate summaries appear once Isobar has your station's daily history.",
                    Some("Open settings"),
                ) {
                    *go = Some(Route::Settings);
                }
            });
            return;
        };
        let year_start = format::first_of_year(last);
        let key = (snap.days_version, self.window, self.this_year);
        if self.cache.as_ref().is_none_or(|c| c.key != key) {
            let year_days = an::in_range(days, year_start, last);
            let gusts = an::gust_days(days, min_average(&snap.units().wind));
            self.cache = Some(Cache {
                key,
                anomalies: (an::years_covered(days) >= 2.0).then(|| {
                    let mut a = an::anomalies(
                        days,
                        last - Duration::days(self.window as i64 - 1),
                        last,
                        1.5,
                    );
                    a.truncate(14);
                    a
                }),
                records: an::records(if self.this_year { year_days } else { days }),
                climate: an::monthly_climate(days),
                rose_all: an::wind_rose(days),
                rose_year: an::wind_rose(year_days),
                intensity: an::rain_intensity(
                    days,
                    if snap.units().rain.trim().eq_ignore_ascii_case("in") {
                        25.4
                    } else {
                        1.0
                    },
                ),
                wettest_hours: an::wettest_hours(days, 5),
                spells: an::dry_spells(days),
                dry_now: an::current_dry_spell(days),
                last_rain: days
                    .iter()
                    .rev()
                    .find(|d| an::is_rain_day(d))
                    .map(|d| (d.date, d.rain.unwrap_or(0.0))),
                falls: an::biggest_pressure_falls(days, 10),
                rose_seasons: an::seasonal_wind_roses(days),
                gust_months: an::gust_factor_by_month(&gusts),
                gusts,
                hemisphere: se::hemisphere(days, settings.latitude),
                trend: isobar_core::trends::temperature_trend(days),
                run_months: tr::wind_run_months(days, last.year()),
                windiest: tr::windiest_days(days, 5),
                run_years: tr::wind_run_years(days),
                year_records: tr::records_by_year(days),
                ranges: tr::range_months(days, last.year()),
                year: last.year(),
            });
        }

        let wide = ui.available_width() >= 1100.0;
        if wide {
            ui::split_with(
                ui,
                0.6,
                24.0,
                self,
                |ui, s| s.unusual(ui, snap),
                |ui, s| s.records(ui, snap),
            );
        } else {
            self.unusual(ui, snap);
            self.records(ui, snap);
        }
        if wide {
            ui::split_with(
                ui,
                0.6,
                24.0,
                self,
                |ui, s| s.intensity(ui, snap),
                |ui, s| s.dry_spell(ui, snap, last),
            );
        } else {
            self.intensity(ui, snap);
            self.dry_spell(ui, snap, last);
        }
        self.pressure_falls(ui, snap);
        self.climate(ui, snap, days[0].date, last);
        self.range(ui, snap);
        self.trend(ui, snap);
        self.long_view(ui, snap, settings, worker, go);
        self.year_records(ui);
        self.wind(ui, last);
        self.gust_factor(ui, snap);
        self.wind_run(ui, snap);
    }

    fn unusual(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let u = snap.units();
        ui::panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui::h2(ui, "Unusual days");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let opts = [(365, "12 months"), (90, "90 days"), (30, "30 days")];
                    ui.spacing_mut().item_spacing.x = 6.0;
                    for (n, label) in opts {
                        if ui::chip(ui, label, self.window == n).clicked() {
                            self.window = n;
                        }
                    }
                });
            });
            ui::para(
                ui,
                "Each day is compared with the normal for that time of year: the average of the same dates, a week either side, in every other year.",
                theme::body(14.0),
                p.ink2,
                640.0,
            );
            let Some(list) = self.cache.as_ref().and_then(|c| c.anomalies.as_ref()) else {
                ui::text(
                    ui,
                    "This needs at least two years of history to know what normal looks like.",
                    theme::body(15.0),
                    p.ink,
                );
                return;
            };
            if list.is_empty() {
                ui::text(ui, "Nothing unusual. Every day in this window was within 1.5 standard deviations of normal.", theme::body(15.0), p.ink);
                return;
            }
            ui.spacing_mut().item_spacing.y = 0.0;
            for a in list {
                let warm = a.z > 0.0;
                let what = match (a.field, warm) {
                    (Field::TempMax, true) => "Hot day",
                    (Field::TempMax, false) => "Cold day",
                    (_, true) => "Warm night",
                    (_, false) => "Cold night",
                };
                let row_w = ui.available_width();
                ui.horizontal(|ui| {
                    ui.set_height(34.0);
                    ui.spacing_mut().item_spacing.x = 12.0;
                    let fixed = |ui: &mut Ui, w: f32, right: bool, add: &dyn Fn(&mut Ui)| {
                        let layout = if right {
                            Layout::right_to_left(Align::Center)
                        } else {
                            Layout::left_to_right(Align::Center)
                        };
                        ui.allocate_ui_with_layout(vec2(w, 34.0), layout, |ui| {
                            ui.set_min_width(w);
                            add(ui);
                        });
                    };
                    fixed(ui, 92.0, false, &|ui| {
                        ui::text(ui, nice_date(a.date), theme::body(14.0), p.ink);
                    });
                    fixed(ui, 84.0, false, &|ui| {
                        ui::text(ui, what, theme::body(14.0), p.ink2);
                    });
                    fixed(ui, 60.0, true, &|ui| {
                        ui::text(
                            ui,
                            format!("{}{}", num(Some(a.value), 1), u.temp),
                            theme::semi(14.0),
                            p.ink,
                        );
                    });
                    let rest = (row_w - 92.0 - 84.0 - 60.0 - 200.0 - 12.0 * 4.0).max(120.0);
                    fixed(ui, rest, false, &|ui| {
                        ui::text(
                            ui,
                            format!(
                                "normal {}{}, {}",
                                num(Some(a.normal), 1),
                                u.temp,
                                signed(Some(a.value - a.normal), 1)
                            ),
                            theme::body(13.0),
                            p.ink2,
                        );
                    });
                    ui::meter(
                        ui,
                        140.0,
                        (a.z.abs() / 3.5) as f32,
                        if warm { p.heat } else { p.cold },
                    );
                    fixed(ui, 48.0, true, &|ui| {
                        ui::text(
                            ui,
                            format!("{}σ", signed(Some(a.z), 1)),
                            theme::body(13.0),
                            p.ink,
                        );
                    });
                });
                ui::rule(ui, p.faint);
            }
        });
    }

    fn records(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let u = snap.units();
        ui::panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui::h2(ui, "Records");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui::chip(ui, "This year", self.this_year).clicked() {
                        self.this_year = true;
                    }
                    if ui::chip(ui, "All time", !self.this_year).clicked() {
                        self.this_year = false;
                    }
                });
            });
            let Some(c) = self.cache.as_ref() else { return };
            let rows = &c.records;
            for pair in rows.chunks(2) {
                ui::columns(ui, 2, 24.0, false, |i, ui| {
                    let Some(r) = pair.get(i) else { return };
                    ui.spacing_mut().item_spacing.y = 1.0;
                    ui::small(ui, r.label, p.ink2);
                    let unit = match r.unit {
                        RecordUnit::Temp => u.temp.clone(),
                        RecordUnit::Rain => format!(" {}", u.rain),
                        RecordUnit::Rate => format!(" {}/h", u.rain),
                        RecordUnit::Wind => format!(" {}", u.wind),
                        RecordUnit::Press => format!(" {}", u.press),
                        RecordUnit::Days => " days".into(),
                    };
                    let digits = if matches!(r.unit, RecordUnit::Days | RecordUnit::Wind) {
                        0
                    } else {
                        1
                    };
                    let color = match (r.tone, r.unit) {
                        (Tone::Warm, _) => p.heat,
                        (Tone::Cool, _) => p.cold,
                        (_, RecordUnit::Rain | RecordUnit::Rate) => p.rain,
                        (_, RecordUnit::Wind) => p.wind,
                        _ => p.ink,
                    };
                    let value = r
                        .value
                        .map_or("–".into(), |v| format!("{}{unit}", num(Some(v), digits)));
                    ui::text(ui, value, theme::display(25.0), color);
                    let when = match &r.when {
                        RecordWhen::None => String::new(),
                        RecordWhen::Day(d, Some(t)) => {
                            format!("{} at {}", nice_date(*d), format::clock(t))
                        }
                        RecordWhen::Day(d, None) => nice_date(*d),
                        RecordWhen::Month(d) => format::month_year(*d),
                        RecordWhen::Span(a, b) => format!("{} to {}", nice_date(*a), nice_date(*b)),
                    };
                    ui::small(ui, when, p.ink2);
                    ui.add_space(6.0);
                    ui::rule(ui, p.faint);
                });
            }
        });
    }

    fn intensity(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let u = snap.units();
        let Some(c) = self.cache.as_ref() else { return };
        ui::panel(ui, |ui| {
            ui::h2(ui, "Rain intensity");
            let inches = u.rain.trim().eq_ignore_ascii_case("in");
            let edges: Vec<String> = an::INTENSITY_MM
                .iter()
                .map(|mm| {
                    if inches {
                        num(Some(mm / 25.4), 2)
                    } else {
                        num(Some(*mm), if *mm < 1.0 { 1 } else { 0 })
                    }
                })
                .collect();
            ui::para(
                ui,
                format!(
                    "How each year's rain fell: the share that came on light days (under {} {u}), moderate ({} to {}), heavy ({} to {}) and very heavy days ({} or more). Heavy days do the most for tanks and dams; light ones mostly wet the surface.",
                    edges[1], edges[1], edges[2], edges[2], edges[3], edges[3],
                    u = u.rain
                ),
                theme::body(14.0),
                p.ink2,
                640.0,
            );
            let pct = |part: f64, total: f64| {
                if total > 0.0 {
                    format!("{}%", num(Some(part / total * 100.0), 0))
                } else {
                    "–".into()
                }
            };
            let mut rows = Vec::new();
            for y in c.intensity.iter().rev() {
                let mut r = vec![
                    cell(y.year.to_string()).strong(),
                    cell(format!("{} {}", num(Some(y.total), 0), u.rain)).color(p.rain),
                ];
                for k in 0..4 {
                    r.push(
                        cell(pct(y.rain[k], y.total))
                            .color(if k >= 2 { p.rain } else { p.ink })
                            .tooltip(format!(
                                "{} {} on {} days",
                                num(Some(y.rain[k]), 1),
                                u.rain,
                                y.days[k]
                            )),
                    );
                }
                rows.push(r);
            }
            let cols = [
                col("Year", 70.0, false),
                col("Rain", 0.0, true),
                col("Light", 0.0, true),
                col("Moderate", 0.0, true),
                col("Heavy", 0.0, true),
                col("Very heavy", 0.0, true),
            ];
            ui::table(ui, &cols, &rows, 14.0);
            if !c.wettest_hours.is_empty() {
                let list: Vec<String> = c
                    .wettest_hours
                    .iter()
                    .map(|(d, r)| format!("{} {} on {}", num(Some(*r), 1), u.rain, nice_date(*d)))
                    .collect();
                ui::para(
                    ui,
                    format!("Wettest hours on record: {}.", list.join("; ")),
                    theme::body(14.0),
                    p.ink,
                    640.0,
                );
            }
            let bursts = &snap.log_summary.bursts;
            if !bursts.is_empty() {
                ui.add_space(6.0);
                ui::text(ui, "By how hard it fell", theme::semi(15.0), p.ink);
                ui::para(
                    ui,
                    "From MX's detailed logs: the share of each year's rain that fell at under 2.5 mm an hour (light), up to 10 (moderate), up to 50 (heavy) and over 50 (violent). Rain logged across a gap of over an hour can't be timed and is left out.",
                    theme::body(14.0),
                    p.ink2,
                    640.0,
                );
                let mut rows = Vec::new();
                for y in bursts.iter().rev() {
                    let timed: f64 = y.rain.iter().sum();
                    let mut r = vec![
                        cell(y.year.to_string()).strong(),
                        cell(format!("{} {}", num(Some(timed), 0), u.rain)).color(p.rain),
                    ];
                    for (k, &mm) in y.rain.iter().enumerate() {
                        r.push(
                            cell(pct(mm, timed))
                                .color(if k >= 2 { p.rain } else { p.ink })
                                .tooltip(format!("{} {}", num(Some(mm), 1), u.rain)),
                        );
                    }
                    rows.push(r);
                }
                let cols = [
                    col("Year", 70.0, false),
                    col("Timed rain", 0.0, true),
                    col("Light", 0.0, true),
                    col("Moderate", 0.0, true),
                    col("Heavy", 0.0, true),
                    col("Violent", 0.0, true),
                ];
                ui::table(ui, &cols, &rows, 14.0);
            }
        });
    }

    fn dry_spell(&mut self, ui: &mut Ui, snap: &Snapshot, last: NaiveDate) {
        let p = Palette::of(ui.ctx());
        let u = snap.units();
        let Some(c) = self.cache.as_ref() else { return };
        ui::panel(ui, |ui| {
            ui::h2(ui, "Dry spell");
            let len = c.dry_now.map_or(0, |s| s.days());
            let (near, years) = an::dry_spell_context(&c.spells, c.dry_now, last, len.max(1));
            let longest = c
                .spells
                .iter()
                .filter(|s| Some(**s) != c.dry_now)
                .max_by_key(|s| s.days())
                .copied();
            let span = |s: an::DrySpell| format!("{} to {}", nice_date(s.first), nice_date(s.last));
            let n_years = c.intensity.len();
            let stats = vec![
                ui::Stat::new(
                    "Dry days in a row",
                    format!("{len} {}", if len == 1 { "day" } else { "days" }),
                    if len >= 14 { p.heat } else { p.ink },
                )
                .detail(
                    match c.last_rain {
                        Some((d, r)) if len > 0 => format!(
                            "To {}; last rain {} {} on {}",
                            nice_date(last),
                            num(Some(r), 1),
                            u.rain,
                            nice_date(d)
                        ),
                        Some((d, r)) => {
                            format!("{} {} on {}", num(Some(r), 1), u.rain, nice_date(d))
                        }
                        None => String::new(),
                    },
                    p.ink2,
                ),
                ui::Stat::new(
                    "Longest at this time of year",
                    near.map_or("–".into(), |s| format!("{} days", s.days())),
                    p.ink,
                )
                .detail(near.map_or(String::new(), span), p.ink2),
                ui::Stat::new(
                    "This long, this time of year",
                    if len < 3 {
                        "–".into()
                    } else {
                        format!("{years} of {n_years} years")
                    },
                    p.ink,
                )
                .detail(
                    match len {
                        0 => "Rain on the last day on record",
                        1 | 2 => "Too short a spell to compare",
                        _ => "Years with a dry spell at least as long, within a fortnight of now",
                    },
                    p.ink2,
                ),
                ui::Stat::new(
                    "Longest on record",
                    longest.map_or("–".into(), |s| format!("{} days", s.days())),
                    p.ink,
                )
                .detail(longest.map_or(String::new(), span), p.ink2),
            ];
            ui::stats(ui, &stats);
            if snap
                .live
                .as_ref()
                .and_then(|r| r.rain_today)
                .is_some_and(|r| r >= an::RAIN_DAY)
            {
                ui::small(ui, "It has rained today, so this spell ends today.", p.rain);
            }
            ui::small(
                ui,
                format!(
                    "A dry day has less than {} {} of rain.",
                    num(Some(an::RAIN_DAY), 1),
                    u.rain
                ),
                p.ink2,
            );
        });
    }

    fn pressure_falls(&mut self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let u = snap.units();
        let Some(c) = self.cache.as_ref() else { return };
        let logged = &snap.log_summary.falls;
        if !logged.is_empty() {
            let digits = if an::hpa_per_unit(&u.press) > 5.0 {
                2
            } else {
                1
            };
            let when = |ms: i64| {
                chrono::Local.timestamp_millis_opt(ms).single().map(|t| {
                    (
                        t.date_naive(),
                        format!(
                            "{} {}",
                            nice_date(t.date_naive()),
                            format::clock(&t.format("%H:%M").to_string())
                        ),
                    )
                })
            };
            ui::panel(ui, |ui| {
                ui::h2(ui, "Biggest pressure falls");
                ui::para(
                    ui,
                    "Your stormiest days: the deepest falls within 24 hours, from MX's detailed logs. Falls within two days of a bigger one count once, as one storm.",
                    theme::body(14.0),
                    p.ink2,
                    760.0,
                );
                let rows: Vec<Vec<ui::Cell>> = logged
                    .iter()
                    .map(|f| {
                        let end = when(f.to_ts);
                        let day = end
                            .as_ref()
                            .and_then(|(d, _)| snap.days.iter().find(|r| r.date == *d));
                        let hours = (f.to_ts - f.from_ts) as f64 / 3_600_000.0;
                        vec![
                            cell(end.map_or("–".into(), |e| e.1)).strong(),
                            cell(format!("{} {}", num(Some(f.fall()), digits), u.press))
                                .color(p.heat),
                            cell(format!("{} h", num(Some(hours), 0))),
                            cell(format!(
                                "{} to {}",
                                num(Some(f.from), digits),
                                num(Some(f.to), digits)
                            )),
                            cell(day.and_then(|d| d.gust_max).map_or("–".into(), |g| {
                                format!("{} {}", num(Some(g), 0), u.wind)
                            }))
                            .color(p.wind),
                            cell(day.and_then(|d| d.rain).map_or("–".into(), |r| {
                                format!("{} {}", num(Some(r), 1), u.rain)
                            }))
                            .color(p.rain),
                        ]
                    })
                    .collect();
                let cols = [
                    col("Lowest at", 170.0, false),
                    col("Fall", 0.0, true),
                    col("Over", 0.0, true),
                    col("From and to", 0.0, true),
                    col("Peak gust that day", 0.0, true),
                    col("Rain that day", 0.0, true),
                ];
                ui::table(ui, &cols, &rows, 14.0);
            });
            return;
        }
        if c.falls.is_empty() {
            return;
        }
        ui::panel(ui, |ui| {
            ui::h2(ui, "Biggest pressure falls");
            ui::para(
                ui,
                "Your stormiest days: the deepest drops from one day's highest pressure to the next day's lowest. Falls a day or two apart count once, as one storm. Once Isobar has MX's detailed logs, this shows true 24-hour falls.",
                theme::body(14.0),
                p.ink2,
                760.0,
            );
            let digits = if an::hpa_per_unit(&u.press) > 5.0 {
                2
            } else {
                1
            };
            let rows: Vec<Vec<ui::Cell>> =
                c.falls
                    .iter()
                    .map(|f| {
                        vec![
                            cell(nice_date(f.date)).strong(),
                            cell(format!("{} {}", num(Some(f.fall()), digits), u.press))
                                .color(p.heat),
                            cell(num(Some(f.from), digits)),
                            cell(num(Some(f.to), digits)),
                            cell(f.gust.map_or("–".into(), |g| {
                                format!("{} {}", num(Some(g), 0), u.wind)
                            }))
                            .color(p.wind),
                            cell(f.rain.map_or("–".into(), |r| {
                                format!("{} {}", num(Some(r), 1), u.rain)
                            }))
                            .color(p.rain),
                        ]
                    })
                    .collect();
            let cols = [
                col("Day", 130.0, false),
                col("Fall", 0.0, true),
                col("From", 0.0, true),
                col("To", 0.0, true),
                col("Peak gust", 0.0, true),
                col("Rain", 0.0, true),
            ];
            ui::table(ui, &cols, &rows, 14.0);
        });
    }

    fn climate(&self, ui: &mut Ui, snap: &Snapshot, first: NaiveDate, last: NaiveDate) {
        let p = Palette::of(ui.ctx());
        let u = snap.units();
        let Some(c) = self.cache.as_ref() else { return };
        let clim = &c.climate;
        ui::panel(ui, |ui| {
            ui::h2(ui, "Your station's climate");
            ui::muted(
                ui,
                format!(
                    "Monthly averages from {} to {}. Rain figures only count months with at least 25 days of data.",
                    nice_date(first),
                    nice_date(last)
                ),
            );
            let row = |label: &str,
                       values: Vec<String>,
                       color: egui::Color32,
                       tips: Option<Vec<String>>| {
                let mut r = vec![cell(label).strong().color(p.ink2)];
                for (i, v) in values.into_iter().enumerate() {
                    let mut c = cell(v).color(color);
                    if let Some(t) = tips
                        .as_ref()
                        .and_then(|t| t.get(i))
                        .filter(|t| !t.is_empty())
                    {
                        c = c.tooltip(t.clone());
                    }
                    r.push(c);
                }
                r
            };
            let date_tips = |f: &dyn Fn(&MonthClimate) -> Option<NaiveDate>| {
                clim.iter()
                    .map(|c| f(c).map(nice_date).unwrap_or_default())
                    .collect::<Vec<_>>()
            };
            let rows = vec![
                row(
                    "Average max",
                    clim.iter().map(|c| num(c.mean_max, 1)).collect(),
                    p.heat,
                    None,
                ),
                row(
                    "Average min",
                    clim.iter().map(|c| num(c.mean_min, 1)).collect(),
                    p.cold,
                    None,
                ),
                row(
                    "Highest",
                    clim.iter()
                        .map(|c| num(c.record_high.as_ref().map(|e| e.value), 1))
                        .collect(),
                    p.ink,
                    Some(date_tips(&|c| c.record_high.as_ref().map(|e| e.date))),
                ),
                row(
                    "Lowest",
                    clim.iter()
                        .map(|c| num(c.record_low.as_ref().map(|e| e.value), 1))
                        .collect(),
                    p.ink,
                    Some(date_tips(&|c| c.record_low.as_ref().map(|e| e.date))),
                ),
                row(
                    &format!("Rain ({})", u.rain),
                    clim.iter().map(|c| num(c.mean_rain, 1)).collect(),
                    p.rain,
                    None,
                ),
                row(
                    "Rain days",
                    clim.iter().map(|c| num(c.mean_rain_days, 0)).collect(),
                    p.ink,
                    None,
                ),
                row(
                    "Years",
                    clim.iter().map(|c| c.years.to_string()).collect(),
                    p.ink2,
                    None,
                ),
            ];
            let mut cols = vec![col("", 120.0, false)];
            cols.extend(MONTHS.iter().map(|m| col(m, 0.0, true)));
            ui::table(ui, &cols, &rows, 14.0);
        });
    }

    fn wind(&mut self, ui: &mut Ui, last: NaiveDate) {
        let p = Palette::of(ui.ctx());
        let Some(c) = self.cache.as_ref() else { return };
        let mut by_season = self.by_season;
        ui::panel(ui, |ui| {
            ui.horizontal(|ui| {
                ui::h2(ui, "Prevailing wind");
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    if ui::chip(ui, "By season", by_season).clicked() {
                        by_season = true;
                    }
                    if ui::chip(ui, "By year", !by_season).clicked() {
                        by_season = false;
                    }
                });
            });
            let top = |r: &([usize; 16], usize)| {
                if r.1 == 0 {
                    "–"
                } else {
                    COMPASS16[(0..16).max_by_key(|i| r.0[*i]).unwrap_or(0)]
                }
            };
            if by_season {
                ui::muted(
                    ui,
                    "Share of days by dominant wind direction in each season, across every year on record.",
                );
                let roses: Vec<&([usize; 16], usize)> = c.rose_seasons.iter().collect();
                let max = dial::shared_max(&roses);
                // Start the row with summer.
                let first = if c.hemisphere == Hemisphere::South {
                    0
                } else {
                    2
                };
                ui::columns(ui, 4, 18.0, false, |i, ui| {
                    let k = (first + i) % 4;
                    let rose = &c.rose_seasons[k];
                    let name = se::season_name([12, 3, 6, 9][k], c.hemisphere);
                    ui.vertical_centered(|ui| {
                        dial::wind_rose(ui, 200.0, &rose.0, rose.1, max);
                        ui::small(ui, format!("{name}, mostly {}", top(rose)), p.ink2);
                    });
                });
                return;
            }
            ui::muted(ui, "Share of days by dominant wind direction.");
            let max = dial::shared_max(&[&c.rose_all, &c.rose_year]);
            ui::columns(ui, 2, 24.0, false, |i, ui| {
                ui.vertical_centered(|ui| {
                    let (rose, label) = if i == 0 {
                        (
                            &c.rose_all,
                            format!("All time, mostly {}", top(&c.rose_all)),
                        )
                    } else {
                        (
                            &c.rose_year,
                            format!("{}, mostly {}", last.year(), top(&c.rose_year)),
                        )
                    };
                    dial::wind_rose(ui, 250.0, &rose.0, rose.1, max);
                    ui::small(ui, label, p.ink2);
                });
            });
        });
        self.by_season = by_season;
    }

    fn trend(&self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let Some(t) = self.cache.as_ref().and_then(|c| c.trend.as_ref()) else {
            return;
        };
        let u = snap.units();
        let deg = |v: f64| format!("{}°", signed(Some(v), 1));
        ui::panel(ui, |ui| {
            ui::h2(ui, "Temperature trend");
            ui::muted(
                ui,
                format!(
                    "Each year's average temperature against your station's normal of {}{}. Every day is measured against the usual for its date, so a part year (the first and this one) compares fairly with a whole one. Bars up were warmer than normal, bars down cooler; the dashed line is the straight-line fit through every year with six months or more on record.",
                    num(Some(t.normal), 1),
                    u.temp
                ),
            );
            let warmest = t
                .years
                .iter()
                .filter(|y| !y.partial())
                .max_by(|a, b| a.anomaly.total_cmp(&b.anomaly));
            let coolest = t
                .years
                .iter()
                .filter(|y| !y.partial())
                .min_by(|a, b| a.anomaly.total_cmp(&b.anomaly));
            let year_stat = |label: &str, y: Option<&isobar_core::trends::YearTemp>, c| match y {
                Some(y) => ui::Stat::new(label, y.year.to_string(), c)
                    .detail(format!("{} against normal", deg(y.anomaly)), p.ink2),
                None => ui::Stat::new(label, "–", p.ink2).detail("Needs a whole year", p.ink2),
            };
            let fit = match t.per_decade {
                Some((s, _)) => {
                    let verdict = if t.clear() {
                        "More than the swings from year to year"
                    } else {
                        "Within the swings from year to year: could be chance"
                    };
                    ui::Stat::new("Fitted line", format!("{} a decade", deg(s)), p.ink)
                        .detail(verdict, p.ink2)
                }
                None => ui::Stat::new("Fitted line", "–", p.ink2)
                    .detail("Needs five years with six months or more", p.ink2),
            };
            ui::stats(
                ui,
                &[
                    year_stat("Warmest year", warmest, p.heat),
                    year_stat("Coolest year", coolest, p.cold),
                    fit,
                ],
            );
            let xs: Vec<f64> = t.years.iter().map(|y| y.year as f64).collect();
            let up: Vec<Option<f64>> = t
                .years
                .iter()
                .map(|y| (y.anomaly >= 0.0).then_some(y.anomaly))
                .collect();
            let down: Vec<Option<f64>> = t
                .years
                .iter()
                .map(|y| (y.anomaly < 0.0).then_some(y.anomaly))
                .collect();
            let info: Vec<(i32, usize, bool, f64)> = t
                .years
                .iter()
                .map(|y| (y.year, y.days, y.partial(), y.mean))
                .collect();
            let unit = u.temp.clone();
            let mut chart = Chart::new(
                "temp-trend",
                220.0,
                xs,
                XAxis::Index {
                    splits: None,
                    label: Box::new(|x| format!("{}", x.round() as i64)),
                },
            )
            .title(move |x| {
                let y = x.round() as i32;
                match info.iter().find(|i| i.0 == y) {
                    Some(i) if i.2 => format!(
                        "{y} (part year, {} days): average {}{unit}",
                        i.1,
                        num(Some(i.3), 1)
                    ),
                    Some(i) => format!("{y}: average {}{unit}", num(Some(i.3), 1)),
                    None => y.to_string(),
                }
            })
            .series(
                Series::line("Warmer than normal", up, p.heat)
                    .bars()
                    .unit("°", 2),
            )
            .series(
                Series::line("Cooler than normal", down, p.cold)
                    .bars()
                    .unit("°", 2),
            );
            if t.per_decade.is_some() {
                chart = chart.series(
                    Series::line("Fitted line", t.fit.clone(), p.ink2)
                        .dashed()
                        .no_points()
                        .width(1.5)
                        .unit("°", 2),
                );
            }
            chart.show(ui);
            let partial: Vec<String> = t
                .years
                .iter()
                .filter(|y| y.partial())
                .map(|y| format!("{} ({} days)", y.year, y.days))
                .collect();
            if !partial.is_empty() {
                ui::small(
                    ui,
                    format!(
                        "Part years: {}. They aren't counted for warmest and coolest.",
                        partial.join(", ")
                    ),
                    p.ink2,
                );
            }
        });
    }

    /// The model's history back to 1940 for the station's spot, adjusted to
    /// the station: a 30-year normal and a long trend.
    fn long_view(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        settings: &Settings,
        worker: &crate::worker::Handle,
        go: &mut Option<Route>,
    ) {
        use isobar_core::model;
        let p = Palette::of(ui.ctx());
        let (archive, version, loading, error) = {
            let s = worker.lock();
            (
                s.model.archive.clone(),
                s.model.version,
                s.model.loading,
                s.model.error.clone(),
            )
        };
        let u = snap.units();
        let key = (version, snap.days_version, format!("{u:?}"));
        if self.long.as_ref().is_none_or(|l| l.0 != key) {
            self.long = Some((key, model::long_view(&snap.days, &archive, &u)));
        }
        ui::panel(ui, |ui| {
            ui::h2(ui, "The long view");
            let Some(l) = self.long.as_ref().and_then(|l| l.1.as_ref()) else {
                if settings.longitude.is_none() {
                    ui::muted(ui, "With your station's location in Settings → Station, Isobar fetches the weather model's history for your spot back to 1940, for a proper 30-year normal and a longer trend beside your own records.");
                    if ui::button(ui, "Open settings", ui::Kind::Secondary).clicked() {
                        *go = Some(Route::Settings);
                    }
                } else if let Some(e) = error {
                    ui::muted(ui, e);
                } else if loading || archive.is_empty() {
                    ui::muted(ui, "Fetching the weather model's history for your spot back to 1940 from Open-Meteo. It's a big download, a minute or so the first time…");
                } else {
                    ui::muted(ui, "Not enough of the model's history for your spot yet.");
                }
                return;
            };
            let first = l.years.first().map_or(1940, |y| y.year);
            let rain_word = if l.rain_ratio > 1.005 {
                format!("{}% more rain", num(Some((l.rain_ratio - 1.0) * 100.0), 0))
            } else if l.rain_ratio < 0.995 {
                format!("{}% less rain", num(Some((1.0 - l.rain_ratio) * 100.0), 0))
            } else {
                "the same rain".into()
            };
            ui::muted(
                ui,
                format!(
                    "A weather model's reconstruction of every day since {first} for your spot (ERA5, about 10 km across), set beside your own records. Over the {} days both have, your station ran {} on highs and {} on lows, with {rain_word}, so the model's figures below are adjusted by that much to read like your station.",
                    format::thousands(l.overlap_days as f64),
                    signed_deg(l.offset_max),
                    signed_deg(l.offset_min),
                ),
            );
            let normal_mean: Vec<f64> = l
                .normals
                .iter()
                .filter_map(|n| Some((n.max? + n.min?) / 2.0))
                .collect();
            let normal = (normal_mean.len() == 12).then(|| normal_mean.iter().sum::<f64>() / 12.0);
            let normal_rain: Option<f64> = l.normals.iter().map(|n| n.rain).sum();
            let mine: Vec<f64> = l.years.iter().filter_map(|y| y.station_mean).collect();
            let mine_mean =
                (!mine.is_empty()).then(|| mine.iter().sum::<f64>() / mine.len() as f64);
            let trend = |v: Option<f64>| {
                v.map_or("–".into(), |t| {
                    format!("{}° a decade", signed(Some(t), 2))
                })
            };
            ui::stats(
                ui,
                &[
                    ui::Stat::new(format!("Since {first}"), trend(l.trend_all), p.heat)
                        .detail("Straight-line fit through each year", p.ink2),
                    ui::Stat::new("Since 1970", trend(l.trend_recent), p.heat)
                        .detail("The faster recent warming", p.ink2),
                    ui::Stat::new(
                        "Normal, 1991–2020",
                        format!("{}{}", num(normal, 1), u.temp),
                        p.ink,
                    )
                    .detail(
                        format!("{} {} of rain a year", num(normal_rain, 0), u.rain),
                        p.ink2,
                    ),
                    ui::Stat::new(
                        "Your years",
                        mine_mean.zip(normal).map_or("–".into(), |(m, n)| {
                            format!("{}°", signed(Some(m - n), 1))
                        }),
                        p.trace,
                    )
                    .detail(
                        format!("Against that normal, over {} whole years", mine.len()),
                        p.ink2,
                    ),
                ],
            );
            // Each year's mean temperature, the model's and the station's.
            let xs: Vec<f64> = l.years.iter().map(|y| y.year as f64).collect();
            let pts: Vec<(f64, f64)> = l.years.iter().map(|y| (y.year as f64, y.mean)).collect();
            let n = pts.len() as f64;
            let (mx, my) = (
                pts.iter().map(|q| q.0).sum::<f64>() / n,
                pts.iter().map(|q| q.1).sum::<f64>() / n,
            );
            let fit: Vec<Option<f64>> = l
                .trend_all
                .map(|t| xs.iter().map(|x| Some(my + t / 10.0 * (x - mx))).collect())
                .unwrap_or_default();
            let mut chart = Chart::new(
                "long-temp",
                220.0,
                xs.clone(),
                XAxis::Index {
                    splits: None,
                    label: Box::new(|x| format!("{}", x.round() as i64)),
                },
            )
            .series(
                Series::line(
                    "Model, adjusted",
                    l.years.iter().map(|y| Some(y.mean)).collect(),
                    p.ink2,
                )
                .width(1.5)
                .no_points()
                .unit(&u.temp, 1),
            )
            .series(
                Series::line(
                    "Your station",
                    l.years.iter().map(|y| y.station_mean).collect(),
                    p.trace,
                )
                .width(2.5)
                .unit(&u.temp, 1),
            )
            .title(|x| format!("{}", x.round() as i64));
            if !fit.is_empty() {
                chart = chart.series(
                    Series::line("Fitted line", fit, p.heat)
                        .dashed()
                        .width(1.5)
                        .no_points()
                        .unit(&u.temp, 1),
                );
            }
            chart.show(ui);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui::key(
                    ui,
                    "Each year's average, from the model",
                    p.ink2,
                    ui::KeyMark::Line,
                );
                ui::key(ui, "Your station's whole years", p.trace, ui::KeyMark::Line);
                ui::key(ui, "Fitted line", p.heat, ui::KeyMark::Dashed);
            });
            Chart::new(
                "long-rain",
                160.0,
                xs,
                XAxis::Index {
                    splits: None,
                    label: Box::new(|x| format!("{}", x.round() as i64)),
                },
            )
            .series(
                Series::line(
                    "Model, adjusted",
                    l.years.iter().map(|y| Some(y.rain)).collect(),
                    crate::theme::alpha(p.rain, 0.6),
                )
                .bars()
                .unit(format!(" {}", u.rain), 0),
            )
            .series(
                Series::line(
                    "Your station",
                    l.years.iter().map(|y| y.station_rain).collect(),
                    p.trace,
                )
                .width(2.0)
                .unit(format!(" {}", u.rain), 0),
            )
            .left_from_zero()
            .title(|x| format!("{}", x.round() as i64))
            .show(ui);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui::key(
                    ui,
                    "Each year's rain, from the model",
                    p.rain,
                    ui::KeyMark::Square,
                );
                ui::key(ui, "Your station's", p.trace, ui::KeyMark::Line);
            });
            // The month-by-month normals beside the station's own.
            let mut rows = Vec::new();
            for (k, (n, s)) in l.normals.iter().zip(l.station_normals.iter()).enumerate() {
                rows.push(vec![
                    cell(format::MONTHS_LONG[k]).strong(),
                    cell(num(n.max, 1)).color(p.heat),
                    cell(num(n.min, 1)).color(p.cold),
                    cell(num(n.rain, 0)).color(p.rain),
                    cell(num(s.max, 1)).color(p.ink2),
                    cell(num(s.min, 1)).color(p.ink2),
                    cell(num(s.rain, 0)).color(p.ink2),
                ]);
            }
            ui::table(
                ui,
                &[
                    col("Month", 130.0, false),
                    col("Normal high", 0.0, true),
                    col("Normal low", 0.0, true),
                    col("Normal rain", 0.0, true),
                    col("Your high", 0.0, true),
                    col("Your low", 0.0, true),
                    col("Your rain", 0.0, true),
                ],
                &rows,
                14.0,
            );
            ui::small(
                ui,
                format!(
                    "Normals are the 1991–2020 averages, the standard 30 years weather services use. Yours are from every year on record. A model blurs a valley, a hilltop or the coast, and its rain is spread over its grid square, so the adjustment matters more than the exact figures. Historical weather data by Open-Meteo.com (ERA5 from the Copernicus Climate Change Service), under CC BY 4.0. Temperatures in {}, rain in {}.",
                    u.temp, u.rain
                ),
                p.ink2,
            );
        });
    }

    fn range(&self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let Some(c) = self.cache.as_ref() else { return };
        if c.ranges.iter().all(|m| m.normal.is_none()) {
            return;
        }
        let u = snap.units();
        let deg = |v: Option<f64>| format!("{}°", num(v, 1));
        ui::panel(ui, |ui| {
            ui::h2(ui, "Daily temperature range");
            ui::muted(
                ui,
                "How far each day climbs from its low to its high, month by month. Clear, dry weather gives the widest ranges: the sun heats the day and the night sky lets the warmth out. Cloud, humidity and sea breezes squeeze it.",
            );
            let widest = c
                .ranges
                .iter()
                .filter_map(|m| m.widest)
                .max_by(|a, b| a.1.total_cmp(&b.1));
            let narrowest = c
                .ranges
                .iter()
                .filter_map(|m| m.narrowest)
                .min_by(|a, b| a.1.total_cmp(&b.1));
            let wide_month = c
                .ranges
                .iter()
                .enumerate()
                .filter_map(|(i, m)| m.normal.map(|n| (i, n)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            ui::stats(
                ui,
                &[
                    ui::Stat::new(
                        "Widest day on record",
                        widest.map_or("–".into(), |w| deg(Some(w.1))),
                        p.heat,
                    )
                    .detail(widest.map_or(String::new(), |w| nice_date(w.0)), p.ink2),
                    ui::Stat::new(
                        "Narrowest day",
                        narrowest.map_or("–".into(), |w| deg(Some(w.1))),
                        p.cold,
                    )
                    .detail(narrowest.map_or(String::new(), |w| nice_date(w.0)), p.ink2),
                    ui::Stat::new(
                        "Widest month",
                        wide_month.map_or("–".into(), |m| {
                            crate::format::MONTHS_LONG[m.0].to_string()
                        }),
                        p.ink,
                    )
                    .detail(
                        wide_month
                            .map_or(String::new(), |m| format!("{} on average", deg(Some(m.1)))),
                        p.ink2,
                    ),
                ],
            );
            let xs: Vec<f64> = (0..12).map(|i| i as f64).collect();
            let unit = u.temp.clone();
            Chart::new(
                "temp-range",
                200.0,
                xs,
                XAxis::Index {
                    splits: None,
                    label: Box::new(|i| MONTHS[(i.round() as usize).min(11)].to_string()),
                },
            )
            .title(|i| crate::format::MONTHS_LONG[(i.round() as usize).min(11)].to_string())
            .series(
                Series::line(
                    "Normal",
                    c.ranges.iter().map(|m| m.normal).collect(),
                    p.ink2,
                )
                .bars()
                .unit(&unit, 1),
            )
            .series(
                Series::line(
                    format!("{}", c.year),
                    c.ranges.iter().map(|m| m.this_year).collect(),
                    p.trace,
                )
                .unit(&unit, 1),
            )
            .show(ui);
        });
    }

    fn year_records(&self, ui: &mut Ui) {
        let p = Palette::of(ui.ctx());
        let Some(c) = self.cache.as_ref() else { return };
        let years: Vec<&tr::YearRecords> = c.year_records.iter().filter(|y| y.days >= 30).collect();
        if years.len() < 3 {
            return;
        }
        ui::panel(ui, |ui| {
            ui::h2(ui, "Records set each year");
            ui::muted(
                ui,
                format!(
                    "For each date of the year, the year that still holds the record: the warmest high and warmest low, the coolest high and coldest low. With {} years on record, a whole year would hold about {} of each by chance; a year with far more warm records than cold ones ran warm. Ties count for each year sharing them, and part years have fewer dates to win.",
                    years.len(),
                    (366.0 / years.len() as f64).round()
                ),
            );
            let xs: Vec<f64> = years.iter().map(|y| y.year as f64).collect();
            Chart::new(
                "year-records",
                200.0,
                xs,
                XAxis::Index {
                    splits: None,
                    label: Box::new(|x| format!("{}", x.round() as i64)),
                },
            )
            .title(|x| format!("{}", x.round() as i64))
            .series(
                Series::line(
                    "Warm records (highs and lows)",
                    years
                        .iter()
                        .map(|y| Some((y.warm_days + y.warm_nights) as f64))
                        .collect(),
                    p.heat,
                )
                .bars()
                .unit("", 0),
            )
            .series(
                Series::line(
                    "Cold records (highs and lows)",
                    years
                        .iter()
                        .map(|y| Some(-((y.cool_days + y.cold_nights) as f64)))
                        .collect(),
                    p.cold,
                )
                .bars()
                .unit("", 0),
            )
            .left_ticks(|v, _| format!("{:.0}", v.abs()))
            .show(ui);
            let rows: Vec<Vec<ui::Cell>> =
                years
                    .iter()
                    .rev()
                    .map(|y| {
                        let warm = y.warm_days + y.warm_nights;
                        let cold = y.cool_days + y.cold_nights;
                        vec![
                            cell(y.year.to_string()).strong(),
                            cell(y.warm_days.to_string()).color(p.heat),
                            cell(y.warm_nights.to_string()).color(p.heat),
                            cell(y.cool_days.to_string()).color(p.cold),
                            cell(y.cold_nights.to_string()).color(p.cold),
                            cell(signed(Some(warm as f64 - cold as f64), 0))
                                .color(if warm >= cold { p.heat } else { p.cold }),
                            cell(y.days.to_string()).color(p.ink2),
                        ]
                    })
                    .collect();
            let cols = [
                col("Year", 70.0, false),
                col("Warmest highs", 0.0, true),
                col("Warmest lows", 0.0, true),
                col("Coolest highs", 0.0, true),
                col("Coldest lows", 0.0, true),
                col("Warm less cold", 0.0, true),
                col("Days", 60.0, true),
            ];
            ui::table(ui, &cols, &rows, 14.0);
        });
    }

    fn wind_run(&self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let Some(c) = self.cache.as_ref() else { return };
        if c.run_months.iter().all(|m| m.normal_daily.is_none()) {
            return;
        }
        let u = snap.units();
        let run = isobar_core::export::run_unit(&u.wind);
        let big = |v: Option<f64>| v.map_or("–".to_string(), crate::views::tanks::litres);
        let dist = |v: Option<f64>| format!("{} {run}", big(v));
        ui::panel(ui, |ui| {
            ui::h2(ui, "Wind run");
            ui::muted(
                ui,
                format!(
                    "How far the air travelled past the station: each day's average speed times 24 hours. It sums up a day's wind better than any one gust, and it's what dries washing, crops and soil. Bars are the average day's run in each month; the line is {}.",
                    c.year
                ),
            );
            let this = c.run_years.iter().find(|y| y.0 == c.year);
            let whole: Vec<&(i32, f64, usize)> = c
                .run_years
                .iter()
                .filter(|y| y.2 >= 330 && y.0 != c.year)
                .collect();
            let avg_year = (!whole.is_empty())
                .then(|| whole.iter().map(|y| y.1).sum::<f64>() / whole.len() as f64);
            let windiest_month = c
                .run_months
                .iter()
                .enumerate()
                .filter_map(|(i, m)| m.normal_daily.map(|n| (i, n)))
                .max_by(|a, b| a.1.total_cmp(&b.1));
            ui::stats(
                ui,
                &[
                    ui::Stat::new(
                        format!("{} so far", c.year),
                        dist(this.map(|t| t.1)),
                        p.wind,
                    )
                    .detail(
                        match (this, avg_year) {
                            (Some(t), Some(a)) => format!(
                                "{} a day; a whole year averages {}",
                                dist(Some(t.1 / t.2 as f64)),
                                dist(Some(a))
                            ),
                            (Some(t), None) => format!("{} a day", dist(Some(t.1 / t.2 as f64))),
                            _ => String::new(),
                        },
                        p.ink2,
                    ),
                    ui::Stat::new(
                        "Windiest month",
                        windiest_month.map_or("–".into(), |m| {
                            crate::format::MONTHS_LONG[m.0].to_string()
                        }),
                        p.wind,
                    )
                    .detail(
                        windiest_month
                            .map_or(String::new(), |m| format!("{} a day", dist(Some(m.1)))),
                        p.ink2,
                    ),
                    ui::Stat::new(
                        "Windiest day",
                        c.windiest.first().map_or("–".into(), |w| dist(Some(w.1))),
                        p.ink,
                    )
                    .detail(
                        c.windiest.first().map_or(String::new(), |w| nice_date(w.0)),
                        p.ink2,
                    ),
                ],
            );
            let xs: Vec<f64> = (0..12).map(|i| i as f64).collect();
            Chart::new(
                "wind-run",
                200.0,
                xs,
                XAxis::Index {
                    splits: None,
                    label: Box::new(|i| MONTHS[(i.round() as usize).min(11)].to_string()),
                },
            )
            .title(|i| crate::format::MONTHS_LONG[(i.round() as usize).min(11)].to_string())
            .series(
                Series::line(
                    "Average day",
                    c.run_months.iter().map(|m| m.normal_daily).collect(),
                    p.wind,
                )
                .bars()
                .unit(run, 0),
            )
            .series(
                Series::line(
                    format!("{}", c.year),
                    c.run_months.iter().map(|m| m.this_daily).collect(),
                    p.trace,
                )
                .unit(run, 0),
            )
            .show(ui);
            let rows: Vec<Vec<ui::Cell>> = c
                .run_months
                .iter()
                .enumerate()
                .filter(|(_, m)| m.this_total.is_some() || m.normal_total.is_some())
                .map(|(i, m)| {
                    let days_in = chrono::NaiveDate::from_ymd_opt(c.year, i as u32 + 1, 1)
                        .and_then(|d| d.checked_add_months(chrono::Months::new(1)))
                        .and_then(|e| e.pred_opt())
                        .map_or(31, |e| e.day() as usize);
                    let part = m.this_total.is_some() && m.this_days < days_in;
                    let name = if part {
                        format!("{} (so far)", crate::format::MONTHS_LONG[i])
                    } else {
                        crate::format::MONTHS_LONG[i].to_string()
                    };
                    vec![
                        cell(name).strong(),
                        cell(big(m.this_total)).color(p.wind),
                        cell(big(m.normal_total)).color(p.ink2),
                        cell(num(m.this_daily, 0)),
                        cell(num(m.normal_daily, 0)).color(p.ink2),
                    ]
                })
                .collect();
            let cols = [
                col("Month", 110.0, false),
                col("This year", 0.0, true),
                col("Normal month", 0.0, true),
                col("A day this year", 0.0, true),
                col("A normal day", 0.0, true),
            ];
            ui::table(ui, &cols, &rows, 14.0);
            if c.windiest.len() > 1 {
                let list: Vec<String> = c
                    .windiest
                    .iter()
                    .map(|(d, r)| format!("{} on {}", dist(Some(*r)), nice_date(*d)))
                    .collect();
                ui::small(ui, format!("Windiest days: {}.", list.join("; ")), p.ink2);
            }
        });
    }

    fn gust_factor(&self, ui: &mut Ui, snap: &Snapshot) {
        let p = Palette::of(ui.ctx());
        let Some(c) = self.cache.as_ref() else { return };
        let u = snap.units();
        ui::panel(ui, |ui| {
            ui::h2(ui, "Gust factor");
            ui::muted(
                ui,
                format!(
                    "Each day's peak gust over its highest average speed. Around 1.4 is usual in open country; trees, buildings, hills and squally storms push it higher. Days with an average under {} {} are left out, as light air makes the ratio meaningless.",
                    num(Some(min_average(&u.wind)), 0),
                    u.wind
                ),
            );
            let (months, all) = &c.gust_months;
            if all.is_none() {
                ui::text(
                    ui,
                    "Not enough windy days on record yet.",
                    theme::body(15.0),
                    p.ink,
                );
                return;
            }
            let ranked: Vec<(usize, f64)> = months
                .iter()
                .enumerate()
                .filter_map(|(m, v)| v.map(|v| (m, v)))
                .collect();
            let gustiest = ranked.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1));
            let steadiest = ranked.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1));
            let name = |m: Option<(usize, f64)>| {
                m.map_or("–".to_string(), |m| {
                    crate::format::MONTHS_LONG[m.0].to_string()
                })
            };
            let factor =
                |m: Option<(usize, f64)>| m.map_or("–".to_string(), |m| num(Some(m.1), 2));
            ui::stats(
                ui,
                &[
                    ui::Stat::new("Typical day", num(Some(all.unwrap_or(0.0)), 2), p.ink)
                        .detail(format!("Median of {} windy days", c.gusts.len()), p.ink2),
                    ui::Stat::new("Gustiest month", name(gustiest), p.wind)
                        .detail(format!("Median {}", factor(gustiest)), p.ink2),
                    ui::Stat::new("Steadiest month", name(steadiest), p.ink)
                        .detail(format!("Median {}", factor(steadiest)), p.ink2),
                ],
            );
            let xs: Vec<f64> = (0..12).map(|i| i as f64).collect();
            Chart::new(
                "gust-months",
                200.0,
                xs,
                XAxis::Index {
                    splits: None,
                    label: Box::new(|i| MONTHS[(i.round() as usize).min(11)].to_string()),
                },
            )
            .title(|i| crate::format::MONTHS_LONG[(i.round() as usize).min(11)].to_string())
            .series(
                Series::line("Median gust factor", months.to_vec(), p.wind)
                    .bars()
                    .unit("", 2),
            )
            .series(
                Series::line("All months", vec![*all; 12], p.ink2)
                    .dashed()
                    .no_points()
                    .width(1.5)
                    .unit("", 2),
            )
            .show(ui);
            let mut top: Vec<an::GustDay> = c.gusts.clone();
            top.sort_by(|a, b| b.factor.total_cmp(&a.factor));
            top.truncate(5);
            if !top.is_empty() {
                let list: Vec<String> = top
                    .iter()
                    .map(|g| {
                        format!(
                            "{} ({}: {} gusting {} {})",
                            nice_date(g.date),
                            num(Some(g.factor), 2),
                            num(Some(g.average), 0),
                            num(Some(g.gust), 0),
                            u.wind
                        )
                    })
                    .collect();
                ui::small(ui, format!("Gustiest days: {}.", list.join("; ")), p.ink2);
            }
        });
    }
}

/// The lightest highest-average that counts for the gust factor: about
/// 10 km/h in the station's units.
fn min_average(wind_unit: &str) -> f64 {
    match wind_unit.trim().to_ascii_lowercase().as_str() {
        "m/s" => 3.0,
        "mph" => 6.0,
        "kts" | "kt" | "knots" => 5.0,
        _ => 10.0,
    }
}

/// "+1.2°" or "−0.4°".
fn signed_deg(v: f64) -> String {
    format!("{}°", signed(Some(v), 1))
}
