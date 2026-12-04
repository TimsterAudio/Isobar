//! Forecast: the week ahead from Open-Meteo for the station's location, and
//! the months ahead from the station's own history (a pattern analysis).

use chrono::Datelike;
use eframe::egui::{Align, Layout, Ui};
use isobar_core::analytics::compass;
use isobar_core::forecast::{self as fc, Forecast};
use isobar_core::model::{self, Skill};
use isobar_core::outlook::{self as ol, Outlook};

use crate::app::{Route, Snapshot};
use crate::chart::{self, Chart, Series, XAxis};
use crate::format::{self, num, signed, MONTHS, MONTHS_LONG};
use crate::settings::Settings;
use crate::theme::{self, alpha, Palette};
use crate::ui::{self, cell, col, KeyMark, Stat};
use crate::worker::{Cmd, Handle};

#[derive(Default)]
pub struct ForecastView {
    outlook: Option<(u64, Option<Outlook>)>,
    /// How the forecast has done here, for the model's and the history's
    /// versions and the units.
    skill: Option<((u64, u64, String), Option<Skill>)>,
    /// The correction was turned on or off, for the app to save.
    pub correct: Option<bool>,
}

impl ForecastView {
    pub fn ui(
        &mut self,
        ui: &mut Ui,
        snap: &Snapshot,
        settings: &Settings,
        worker: &Handle,
        go: &mut Option<Route>,
    ) {
        ui::h1(ui, "Forecast");
        let (past, version, air) = {
            let s = worker.lock();
            (s.model.past.clone(), s.model.version, s.air.clone())
        };
        let key = (version, snap.days_version, format!("{:?}", snap.units()));
        if self.skill.as_ref().is_none_or(|s| s.0 != key) {
            self.skill = Some((key, model::skill(&snap.days, &past, &snap.units())));
        }
        let skill = self.skill.as_ref().and_then(|s| s.1.clone());
        let fix = skill.as_ref().filter(|_| settings.forecast_correct);
        week(ui, snap, settings, worker, go, fix);
        if settings.latitude.is_some() && settings.longitude.is_some() {
            if let Some(on) = skill_panel(ui, snap, settings, skill.as_ref(), past.is_empty()) {
                self.correct = Some(on);
            }
            air_panel(ui, snap, &air);
        }
        if self
            .outlook
            .as_ref()
            .is_none_or(|o| o.0 != snap.days_version)
        {
            self.outlook = Some((snap.days_version, ol::outlook(&snap.days)));
        }
        let o = self.outlook.as_ref().and_then(|o| o.1.as_ref());
        months_ahead(ui, snap, o);
    }
}

fn day_name(d: chrono::NaiveDate, today: chrono::NaiveDate) -> String {
    match (d - today).num_days() {
        0 => "Today".into(),
        1 => "Tomorrow".into(),
        _ => format!("{} {}", d.format("%a"), d.day()),
    }
}

/// The week ahead from Open-Meteo.
fn week(
    ui: &mut Ui,
    snap: &Snapshot,
    settings: &Settings,
    worker: &Handle,
    go: &mut Option<Route>,
    fix: Option<&Skill>,
) {
    let p = Palette::of(ui.ctx());
    let state = worker.shared.lock().unwrap().forecast.clone();
    // The forecast as shown, for the next 48 hours' panel.
    let mut shown: Option<Forecast> = None;
    ui::panel(ui, |ui| {
        ui.horizontal(|ui| {
            ui::h2(ui, "The week ahead");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if !snap.demo
                    && settings.longitude.is_some()
                    && ui::chip(
                        ui,
                        if state.loading {
                            "Fetching…"
                        } else {
                            "Refresh"
                        },
                        false,
                    )
                    .clicked()
                {
                    worker.send(Cmd::RefreshForecast);
                }
            });
        });
        if settings.latitude.is_none() || settings.longitude.is_none() {
            if ui::empty(
                ui,
                "Where's the station?",
                "The forecast needs the station's latitude and longitude. In Settings → Station, find your town to fill them in, then save.",
                Some("Open settings"),
            ) {
                *go = Some(Route::Settings);
            }
            return;
        }
        let Some(f) = state.data.as_ref() else {
            let text = state
                .error
                .clone()
                .unwrap_or_else(|| "Fetching the forecast from Open-Meteo…".into());
            ui::text(
                ui,
                text,
                theme::body(15.0),
                if state.error.is_some() {
                    p.heat
                } else {
                    p.ink2
                },
            );
            return;
        };
        let place = settings
            .place
            .clone()
            .unwrap_or_else(|| format!("{:.2}, {:.2}", f.latitude, f.longitude));
        ui::muted(
            ui,
            format!(
                "For {place}, updated {}. A computer model's forecast for the area, so it won't match your backyard exactly.",
                format::ago(Some(f.fetched_at), snap.now_ms)
            ),
        );
        if let Some(e) = &state.error {
            ui::small(ui, e, p.heat);
        }
        // Take the usual bias here off the highs and lows.
        let fixed;
        let f = match fix {
            Some(k) => {
                let mut c = (**f).clone();
                for d in &mut c.days {
                    let m = d.date.month0() as usize;
                    d.max = d.max.map(|v| v - k.max_fix(m));
                    d.min = d.min.map(|v| v - k.min_fix(m));
                }
                fixed = c;
                &fixed
            }
            None => &**f,
        };
        if fix.is_some() {
            ui::small(
                ui,
                "Highs and lows corrected by how the forecast usually misses here (see below).",
                p.trace,
            );
        }
        days(ui, snap, f, &p);
        ui::small(
            ui,
            "Weather forecast by Open-Meteo.com, under CC BY 4.0.",
            p.ink2,
        );
        shown = Some(f.clone());
    });
    // Hour by hour in a panel of its own, so it doesn't look lined up with
    // the seven days above.
    if let Some(f) = shown.filter(|f| {
        f.hours
            .iter()
            .filter(|h| h.ts >= snap.now_ms - 3_600_000)
            .count()
            >= 2
    }) {
        ui::panel(ui, |ui| {
            ui::h2(ui, "The next 48 hours");
            ui::muted(
                ui,
                "Hour by hour: the temperature, and the chance of rain in each hour.",
            );
            hours(ui, snap, &f, &p);
        });
    }
}

fn days(ui: &mut Ui, snap: &Snapshot, f: &Forecast, p: &Palette) {
    let u = snap.units();
    let today = chrono::Local::now().date_naive();
    let shown: Vec<&fc::ForecastDay> = f.days.iter().filter(|d| d.date >= today).take(7).collect();
    let cols = if ui.available_width() >= 900.0 {
        shown.len().max(1)
    } else {
        4
    };
    for row in shown.chunks(cols) {
        ui::columns(ui, cols, 14.0, true, |i, ui| {
            let Some(d) = row.get(i) else { return };
            ui.spacing_mut().item_spacing.y = 2.0;
            ui::text(
                ui,
                day_name(d.date, today),
                theme::display_medium(17.0),
                p.ink,
            );
            ui::small(ui, d.code.map_or("–", fc::words), p.ink2);
            ui.add_space(4.0);
            ui.horizontal(|ui| {
                ui::text(
                    ui,
                    format!("{}°", num(d.max, 0)),
                    theme::display(26.0),
                    p.heat,
                );
                ui::text(
                    ui,
                    format!("{}°", num(d.min, 0)),
                    theme::display(20.0),
                    p.cold,
                );
            });
            let rain = d.rain.unwrap_or(0.0);
            let chance = d.rain_chance.unwrap_or(0.0);
            ui::text(
                ui,
                if rain >= 0.1 || chance >= 20.0 {
                    format!(
                        "{} {} · {}%",
                        num(Some(rain), 1),
                        u.rain,
                        num(Some(chance), 0)
                    )
                } else {
                    "Dry".into()
                },
                theme::body(13.0),
                if chance >= 50.0 { p.rain } else { p.ink2 },
            )
            .on_hover_text("The day's rain, and the highest chance of rain in any hour.");
            ui::text(
                ui,
                format!(
                    "{} {}{}",
                    d.dir.map_or("", compass),
                    num(d.wind, 0),
                    d.gust
                        .map_or(String::new(), |g| format!(", gusts {}", num(Some(g), 0)))
                ),
                theme::body(13.0),
                p.ink2,
            )
            .on_hover_text(format!(
                "Wind in {}: where it comes from, its strongest average and gusts.",
                u.wind
            ));
            if let Some(uv) = d.uv {
                ui::small(ui, format!("UV {}", num(Some(uv), 0)), p.ink2);
            }
        });
    }
}

fn hours(ui: &mut Ui, snap: &Snapshot, f: &Forecast, p: &Palette) {
    let u = snap.units();
    let pts: Vec<&fc::ForecastHour> = f
        .hours
        .iter()
        .filter(|h| h.ts >= snap.now_ms - 3_600_000)
        .collect();
    if pts.len() < 2 {
        return;
    }
    let xs: Vec<f64> = pts.iter().map(|h| h.ts as f64 / 1000.0).collect();
    Chart::new("forecast-hours", 170.0, xs, XAxis::Time)
        .series(
            Series::line(
                "Chance of rain",
                pts.iter().map(|h| h.rain_chance).collect(),
                alpha(p.rain, 0.55),
            )
            .bars()
            .right()
            .unit("%", 0),
        )
        .series(
            Series::line("Temperature", pts.iter().map(|h| h.temp).collect(), p.trace)
                .width(2.0)
                .no_points()
                .unit(&u.temp, 1),
        )
        .right_from_zero()
        .left_ticks(|v, step| format!("{}°", chart::plain_tick(v, step)))
        .title(|x| {
            format!(
                "{}, {}",
                format::nice_date(chart::ts_day(x)),
                chart::ts_time(x)
            )
        })
        .show(ui);
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 16.0;
        ui::key(ui, "Temperature", p.trace, KeyMark::Line);
        ui::key(ui, "Chance of rain (%, right)", p.rain, KeyMark::Square);
    });
}

/// "1.2° too warm".
fn bias_words(v: f64) -> String {
    if v.abs() < 0.25 {
        "About right".into()
    } else if v > 0.0 {
        format!("{}° too warm", num(Some(v), 1))
    } else {
        format!("{}° too cool", num(Some(-v), 1))
    }
}

/// How good the forecast is here: the model's forecasts for the last year's
/// days against what the station recorded. Returns a new choice for the
/// correction when it's changed.
fn skill_panel(
    ui: &mut Ui,
    snap: &Snapshot,
    settings: &Settings,
    skill: Option<&Skill>,
    nothing_yet: bool,
) -> Option<bool> {
    let p = Palette::of(ui.ctx());
    let u = snap.units();
    let mut out = None;
    ui::panel(ui, |ui| {
        ui.horizontal(|ui| {
            ui::h2(ui, "How good is the forecast here?");
            if skill.is_some() {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui::chip(ui, "Correct the week ahead", settings.forecast_correct)
                        .on_hover_text("Take the usual bias for the month off the forecast highs and lows above.")
                        .clicked()
                    {
                        out = Some(!settings.forecast_correct);
                    }
                });
            }
        });
        let Some(k) = skill else {
            ui::muted(
                ui,
                if nothing_yet {
                    "Isobar fetches the forecasts Open-Meteo made for the last year's days and scores them against your station. Waiting for them…"
                } else {
                    "Needs at least a month of days with both a forecast and your station's record."
                },
            );
            return;
        };
        ui::para(
            ui,
            format!(
                "Open-Meteo's forecast for each day, made the day before, against what your station recorded: {} days from {} to {}. A model forecasts for an area a few kilometres across, so a valley, the coast or a sheltered yard can sit warmer or cooler than it every time. That steady part is the bias, and it can be taken off.",
                k.days,
                format::nice_date(k.from),
                format::nice_date(k.to)
            ),
            theme::body(14.0),
            p.ink2,
            1000.0,
        );
        let pct = |a: usize, b: usize| {
            if b == 0 {
                "–".to_string()
            } else {
                format!("{}%", num(Some(a as f64 / b as f64 * 100.0), 0))
            }
        };
        ui::stats(
            ui,
            &[
                Stat::new("Highs", bias_words(k.max_bias), p.heat).detail(
                    format!("Typically out by {}°", num(Some(k.max_miss), 1)),
                    p.ink2,
                ),
                Stat::new("Lows", bias_words(k.min_bias), p.cold).detail(
                    format!("Typically out by {}°", num(Some(k.min_miss), 1)),
                    p.ink2,
                ),
                Stat::new(
                    "Rain days forecast",
                    pct(k.rain_caught, k.rain_days),
                    p.rain,
                )
                .detail(
                    format!(
                        "{} of {} days with 1 {} or more",
                        k.rain_caught,
                        k.rain_days,
                        if u.rain.trim() == "in" {
                            "mm (0.04 in)"
                        } else {
                            "mm"
                        }
                    ),
                    p.ink2,
                ),
                Stat::new("Wet or dry called right", pct(k.rain_right, k.days), p.ink).detail(
                    format!("{} false alarms: forecast wet, stayed dry", k.false_alarms),
                    p.ink2,
                ),
            ],
        );
        // The bias month by month.
        let xs: Vec<f64> = (0..12).map(|m| m as f64).collect();
        Chart::new(
            "forecast-bias",
            150.0,
            xs,
            XAxis::Index {
                splits: Some((0..12).map(|m| m as f64).collect()),
                label: Box::new(|x| MONTHS[(x.round() as usize).min(11)].to_string()),
            },
        )
        .series(
            Series::line("Highs", k.month_max.to_vec(), p.heat)
                .bars()
                .unit("°", 1),
        )
        .series(
            Series::line("Lows", k.month_min.to_vec(), p.cold)
                .bars()
                .unit("°", 1),
        )
        .left_ticks(|v, step| format::signed(Some(v), if step < 1.0 { 1 } else { 0 }) + "°")
        .title(|x| MONTHS_LONG[(x.round() as usize).min(11)].to_string())
        .show(ui);
        ui.horizontal_wrapped(|ui| {
            ui.spacing_mut().item_spacing.x = 16.0;
            ui::key(
                ui,
                "Highs: forecast minus recorded, each month",
                p.heat,
                KeyMark::Square,
            );
            ui::key(ui, "Lows", p.cold, KeyMark::Square);
        });
        ui::small(
            ui,
            "Above zero the forecast ran warm that month. Months with under ten days scored use the year's figure when correcting. Past forecasts from Open-Meteo.com's historical forecast data, under CC BY 4.0.",
            p.ink2,
        );
    });
    out
}

/// Air quality and smoke, and tomorrow's UV, from Open-Meteo's air-quality
/// forecast.
fn air_panel(ui: &mut Ui, snap: &Snapshot, air: &crate::worker::AirState) {
    let p = Palette::of(ui.ctx());
    ui::panel(ui, |ui| {
        ui::h2(ui, "Air quality and smoke");
        let Some(a) = air.data.as_ref() else {
            ui::muted(
                ui,
                air.error
                    .clone()
                    .unwrap_or_else(|| "Fetching the air-quality forecast…".into()),
            );
            return;
        };
        let band_color = |b: usize| match b {
            0 => p.ok,
            1 => p.warn,
            _ => p.heat,
        };
        let now = a.now(snap.now_ms);
        let peak = a.peak(snap.now_ms, 48);
        let today = chrono::Local::now().date_naive();
        let tomorrow = today + chrono::Duration::days(1);
        let uv = a.uv_max(tomorrow);
        let smoke = peak.and_then(|h| h.pm2_5).unwrap_or(0.0);
        ui::para(
            ui,
            match smoke {
                v if v >= 50.0 => "Smoke or dust is forecast to make the air poor in the next two days. People with asthma or heart conditions should keep reliever medication handy and stay indoors with windows shut when it's thick.".to_string(),
                v if v >= 25.0 => "Some haze is forecast in the next two days: the air could get to fair, worth knowing if you're sensitive to smoke.".to_string(),
                _ => "No smoke or dust is forecast in the next two days.".to_string(),
            },
            theme::body(15.0),
            p.ink,
            900.0,
        );
        let pm = |h: Option<&model::AirHour>| h.and_then(|h| h.pm2_5);
        ui::stats(
            ui,
            &[
                Stat::new(
                    "Fine particles now",
                    pm(now).map_or("–".into(), |v| format!("{} µg/m³", num(Some(v), 0))),
                    pm(now).map_or(p.ink, |v| band_color(model::pm25_band(v))),
                )
                .detail(
                    pm(now).map_or(String::new(), |v| {
                        format!(
                            "PM2.5, {}",
                            model::PM25_BANDS[model::pm25_band(v)].0.to_lowercase()
                        )
                    }),
                    p.ink2,
                ),
                Stat::new(
                    "Worst in the next 48 hours",
                    pm(peak).map_or("–".into(), |v| format!("{} µg/m³", num(Some(v), 0))),
                    pm(peak).map_or(p.ink, |v| band_color(model::pm25_band(v))),
                )
                .detail(
                    peak.map_or(String::new(), |h| {
                        format!(
                            "{}, {}",
                            model::PM25_BANDS[model::pm25_band(h.pm2_5.unwrap_or(0.0))].0,
                            format::time_and_date(h.ts)
                        )
                    }),
                    p.ink2,
                ),
                Stat::new(
                    "Coarse particles now",
                    now.and_then(|h| h.pm10)
                        .map_or("–".into(), |v| format!("{} µg/m³", num(Some(v), 0))),
                    p.ink,
                )
                .detail("PM10: dust and pollen", p.ink2),
                Stat::new(
                    "UV tomorrow",
                    uv.map_or("–".into(), |v| num(Some(v), 0)),
                    uv.map_or(p.ink, |v| {
                        if v >= 8.0 {
                            p.heat
                        } else if v >= 3.0 {
                            p.warn
                        } else {
                            p.ok
                        }
                    }),
                )
                .detail(
                    uv.map_or(String::new(), |v| {
                        format!(
                            "{}{}",
                            model::UV_BANDS[model::uv_band(v)].0,
                            if v >= 3.0 { ": slip, slop, slap" } else { "" }
                        )
                    }),
                    p.ink2,
                ),
            ],
        );
        let pts: Vec<&model::AirHour> = a
            .hours
            .iter()
            .filter(|h| h.ts >= snap.now_ms - 3_600_000 && h.ts <= snap.now_ms + 48 * 3_600_000)
            .collect();
        if pts.len() > 2 {
            let xs: Vec<f64> = pts.iter().map(|h| h.ts as f64 / 1000.0).collect();
            let top = pts.iter().filter_map(|h| h.pm2_5).fold(0.0, f64::max);
            let mut c = Chart::new("air-hours", 150.0, xs.clone(), XAxis::Time)
                .series(
                    Series::line("PM2.5", pts.iter().map(|h| h.pm2_5).collect(), p.ink2)
                        .fill(alpha(p.ink2, 0.12))
                        .width(2.0)
                        .no_points()
                        .unit(" µg/m³", 0),
                )
                .left_from_zero()
                .title(|x| {
                    format!(
                        "{}, {}",
                        format::nice_date(chart::ts_day(x)),
                        chart::ts_time(x)
                    )
                });
            for (name, at) in model::PM25_BANDS.iter().skip(1) {
                if *at <= top * 1.3 + 5.0 {
                    c = c.series(
                        Series::line(*name, vec![Some(*at); xs.len()], alpha(p.heat, 0.5))
                            .width(1.0)
                            .dashed()
                            .no_points()
                            .hidden_in_readout(),
                    );
                }
            }
            c.show(ui);
            ui.horizontal_wrapped(|ui| {
                ui.spacing_mut().item_spacing.x = 16.0;
                ui::key(
                    ui,
                    "Fine particles (PM2.5), the next 48 hours",
                    p.ink2,
                    KeyMark::Square,
                );
                ui::key(
                    ui,
                    "Fair from 25, poor from 50",
                    alpha(p.heat, 0.7),
                    KeyMark::Dashed,
                );
            });
        }
        ui::small(
            ui,
            "A model forecast for the area, not a measurement: smoke from a nearby burn can come and go faster than it shows. Hourly bands as Australian air-quality sites use them. Air-quality forecast by Open-Meteo.com from the Copernicus Atmosphere Monitoring Service, under CC BY 4.0.",
            p.ink2,
        );
    });
}

fn month_name(y: i32, m: u32) -> String {
    format!("{} {}", MONTHS[m as usize - 1], y)
}

/// "Aug to Oct".
fn window_name(end: (i32, u32)) -> String {
    let start = (end.1 as i32 - 3).rem_euclid(12) as usize;
    format!(
        "{} to {}",
        MONTHS_LONG[start],
        MONTHS_LONG[end.1 as usize - 1]
    )
}

fn pct(r: f64) -> String {
    format!("{}% of normal", num(Some(r * 100.0), 0))
}

/// The months ahead from the station's history.
fn months_ahead(ui: &mut Ui, snap: &Snapshot, o: Option<&Outlook>) {
    let p = Palette::of(ui.ctx());
    let u = snap.units();
    ui::panel(ui, |ui| {
        ui::h2(ui, "The months ahead");
        let Some(o) = o else {
            ui::para(
                ui,
                "A look ahead from your station's own history, once it has four years of full months to compare. Each month needs at least 25 days on record.",
                theme::body(14.0),
                p.ink2,
                900.0,
            );
            return;
        };
        ui::para(
            ui,
            format!(
                "A pattern analysis from your station's {} years, not a weather forecast. {} was {} and {}. The past years most like it, and what came after them, give the odds below.",
                o.years,
                window_name(o.window_end),
                match o.recent_temp {
                    t if t > ol::NEAR_TEMP => format!("{}° warmer than normal", num(Some(t), 1)),
                    t if t < -ol::NEAR_TEMP => format!("{}° cooler than normal", num(Some(-t), 1)),
                    _ => "about as warm as normal".into(),
                },
                match o.recent_rain {
                    r if r > 1.0 + ol::NEAR_RAIN => format!("wetter, with {}", pct(r)),
                    r if r < 1.0 - ol::NEAR_RAIN => format!("drier, with {}", pct(r)),
                    r => format!("near normal for rain ({})", pct(r)),
                },
            ),
            theme::body(14.0),
            p.ink2,
            900.0,
        );
        let n = o.analogues.len();
        let stats: Vec<Stat> = o
            .stretches
            .iter()
            .map(|s| {
                let label = format!("Next {} months", s.months);
                match (s.temp, s.rain) {
                    (Some(t), Some(r)) => Stat::new(
                        label,
                        format!("{} · {}", short_temp(t), short_rain(r)),
                        if r > 1.0 + ol::NEAR_RAIN {
                            p.rain
                        } else if t > ol::NEAR_TEMP {
                            p.heat
                        } else {
                            p.ink
                        },
                    )
                    .detail(
                        format!(
                            "{}{}, {}. Warmer in {} of {}, wetter in {} of {}",
                            signed(Some(t), 1),
                            u.temp,
                            pct(r),
                            s.warmer,
                            s.n,
                            s.wetter,
                            s.n
                        ),
                        p.ink2,
                    ),
                    _ => Stat::new(label, "–", p.ink2).detail("Not enough years on record", p.ink2),
                }
            })
            .collect();
        ui::stats(ui, &stats);

        ui::text(ui, "Why", theme::semi(15.0), p.ink);
        let mut why: Vec<String> = Vec::new();
        why.push(format!(
            "The {n} years whose {} was most like this year's: {}.",
            window_name(o.window_end),
            o.analogues
                .iter()
                .map(|a| format!(
                    "{} ({}{}, {})",
                    a.year,
                    signed(Some(a.temp), 1),
                    u.temp,
                    pct(a.rain)
                ))
                .collect::<Vec<_>>()
                .join(", ")
        ));
        if let Some(s) = o.stretches.first().filter(|s| s.n > 0) {
            why.push(format!(
                "In the three months after, {} of them were wetter than normal and {} warmer.",
                s.wetter, s.warmer
            ));
        }
        if let Some(t) = o.trend {
            why.push(format!(
                "Your station's temperatures have {} by about {}° a decade over its records, which is added to the analogue years' figures (their temperatures are taken against that trend).",
                if t >= 0.0 { "risen" } else { "fallen" },
                num(Some(t.abs()), 1)
            ));
        }
        match &o.skill {
            Some(s) => {
                let t = s.temp_hits as f64 / s.temp_tries as f64 * 100.0;
                let r = s.rain_hits as f64 / s.rain_tries as f64 * 100.0;
                let verdict = |x: f64| {
                    if x >= 65.0 {
                        "a useful lean"
                    } else if x >= 55.0 {
                        "a slight lean, better than a coin toss"
                    } else {
                        "no better than a coin toss"
                    }
                };
                why.push(format!(
                    "How far to trust it: tried on {} past starts at your station, leaving each one's year out, this method called whether the next three months would be warmer or cooler right {}% of the time ({}), and wetter or drier {}% of the time ({}).",
                    s.temp_tries,
                    num(Some(t), 0),
                    verdict(t),
                    num(Some(r), 0),
                    verdict(r)
                ));
            }
            None => why.push(
                "There aren't enough years on record yet to test how often this method is right."
                    .into(),
            ),
        }
        why.push("Seasonal outlooks from weather services use ocean temperatures (El Niño and La Niña, the Indian Ocean Dipole) and climate models, which a single station can't see. They're the better guide; this shows what your own records suggest.".into());
        for w in why {
            ui.horizontal_top(|ui| {
                ui::text(ui, "·", theme::body(14.0), p.ink2);
                ui::para(ui, w, theme::body(14.0), p.ink, 860.0);
            });
        }

        let cols = [
            col("Month", 120.0, false),
            col("Temperature", 0.0, false),
            col("", 0.0, true),
            col("Rain", 0.0, false),
            col("", 0.0, true),
            col("Similar years", 0.0, true),
            col("Normal", 0.0, true),
        ];
        let rows: Vec<Vec<ui::Cell>> = o
            .months
            .iter()
            .map(|m| {
                let tc = |t: f64| {
                    if t > ol::NEAR_TEMP {
                        p.heat
                    } else if t < -ol::NEAR_TEMP {
                        p.cold
                    } else {
                        p.ink2
                    }
                };
                let rc = |r: f64| {
                    if r > 1.0 + ol::NEAR_RAIN {
                        p.rain
                    } else if r < 1.0 - ol::NEAR_RAIN {
                        p.warn
                    } else {
                        p.ink2
                    }
                };
                vec![
                    cell(month_name(m.year, m.month)).strong().color(p.ink),
                    cell(m.temp.map_or("–".into(), |t| short_temp(t).to_string()))
                        .color(m.temp.map_or(p.ink2, tc)),
                    cell(m.temp.map_or(String::new(), |t| {
                        format!("{}{}", signed(Some(t), 1), u.temp)
                    }))
                    .color(p.ink2),
                    cell(m.rain.map_or("–".into(), |r| short_rain(r).to_string()))
                        .color(m.rain.map_or(p.ink2, rc)),
                    cell(
                        m.rain
                            .map_or(String::new(), |r| format!("{}%", num(Some(r * 100.0), 0))),
                    )
                    .color(p.ink2),
                    cell(format!(
                        "{} warmer, {} wetter of {}",
                        m.warmer, m.wetter, m.n
                    ))
                    .color(p.ink2),
                    cell(format!(
                        "{}{}, {} {}",
                        num(Some(m.normal_temp), 1),
                        u.temp,
                        num(Some(m.normal_rain), 0),
                        u.rain
                    ))
                    .color(p.ink2),
                ]
            })
            .collect();
        ui::table(ui, &cols, &rows, 13.0);
        ui::small(
            ui,
            "Month by month, the middle of the similar years, with the station's warming trend added. Temperatures within 0.3° and rain within 15% of normal count as near normal.",
            p.ink2,
        );
    });
}

fn short_temp(t: f64) -> &'static str {
    if t > ol::NEAR_TEMP {
        "Warmer"
    } else if t < -ol::NEAR_TEMP {
        "Cooler"
    } else {
        "Near normal"
    }
}

fn short_rain(r: f64) -> &'static str {
    if r > 1.0 + ol::NEAR_RAIN {
        "Wetter"
    } else if r < 1.0 - ol::NEAR_RAIN {
        "Drier"
    } else {
        "Normal rain"
    }
}
