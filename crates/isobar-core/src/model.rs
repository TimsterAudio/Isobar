//! The weather model's view of the station's spot, from Open-Meteo: its
//! history back to 1940 (the ERA5 reanalysis, through the archive API), the
//! forecasts it made for each past day (the historical forecast API), and
//! the air-quality forecast. And what Isobar makes of them: how good the
//! forecast is here, the long view, and a check on the station's sensors.
//!
//! Model days are kept in metric units (°C, mm, km/h) and converted to the
//! units shown when compared.

use chrono::{DateTime, Datelike, NaiveDate};
use serde_json::Value;

use crate::dayfile::DayRecord;
use crate::error::{CoreError, Result};
use crate::forecast::{at, column, get};
use crate::live::Units;
use crate::units::Converter;

pub const ARCHIVE_URL: &str = "https://archive-api.open-meteo.com/v1/archive";
pub const PAST_FORECAST_URL: &str = "https://historical-forecast-api.open-meteo.com/v1/forecast";
pub const AIR_URL: &str = "https://air-quality-api.open-meteo.com/v1/air-quality";

/// The archive starts here.
pub fn archive_start() -> NaiveDate {
    NaiveDate::from_ymd_opt(1940, 1, 1).unwrap()
}

/// The archive runs about five days behind.
pub const ARCHIVE_LAG_DAYS: i64 = 6;

/// One day from the model, in °C, mm and km/h.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ModelDay {
    pub date: NaiveDate,
    pub max: Option<f64>,
    pub min: Option<f64>,
    pub rain: Option<f64>,
    /// The day's strongest hourly wind at 10 m.
    pub wind: Option<f64>,
}

/// The daily figures from `from` to `to` (inclusive) at a place. `base` is
/// [`ARCHIVE_URL`] or [`PAST_FORECAST_URL`] (or a test server).
pub fn days_url(
    base: &str,
    latitude: f64,
    longitude: f64,
    from: NaiveDate,
    to: NaiveDate,
) -> String {
    format!(
        "{base}?latitude={latitude:.4}&longitude={longitude:.4}&start_date={from}&end_date={to}\
         &daily=temperature_2m_max,temperature_2m_min,precipitation_sum,wind_speed_10m_max\
         &timezone=auto"
    )
}

pub fn fetch_days(
    base: &str,
    latitude: f64,
    longitude: f64,
    from: NaiveDate,
    to: NaiveDate,
) -> Result<Vec<ModelDay>> {
    parse_days(&get(&days_url(base, latitude, longitude, from, to))?)
}

/// A daily response (dates as "2026-12-03").
pub fn parse_days(v: &Value) -> Result<Vec<ModelDay>> {
    let daily = v
        .get("daily")
        .ok_or_else(|| CoreError::Service("Open-Meteo's reply had no daily figures".into()))?;
    let times = column(daily, "time");
    let cols: Vec<Vec<&Value>> = [
        "temperature_2m_max",
        "temperature_2m_min",
        "precipitation_sum",
        "wind_speed_10m_max",
    ]
    .iter()
    .map(|k| column(daily, k))
    .collect();
    Ok(times
        .iter()
        .enumerate()
        .filter_map(|(i, t)| {
            let date = NaiveDate::parse_from_str(t.as_str()?, "%Y-%m-%d").ok()?;
            Some(ModelDay {
                date,
                max: at(&cols[0], i),
                min: at(&cols[1], i),
                rain: at(&cols[2], i),
                wind: at(&cols[3], i),
            })
        })
        .collect())
}

// ---------------------------------------------------------------- air

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct AirHour {
    /// Unix ms.
    pub ts: i64,
    /// Fine particles, µg/m³: smoke, mostly.
    pub pm2_5: Option<f64>,
    pub pm10: Option<f64>,
    pub uv: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Air {
    pub fetched_at: i64,
    /// The place's offset from UTC, seconds, for telling days apart.
    pub utc_offset: i64,
    pub hours: Vec<AirHour>,
}

pub fn air_url(base: &str, latitude: f64, longitude: f64) -> String {
    format!(
        "{base}?latitude={latitude:.4}&longitude={longitude:.4}\
         &hourly=pm2_5,pm10,uv_index&past_days=1&forecast_days=3\
         &timezone=auto&timeformat=unixtime"
    )
}

pub fn fetch_air(base: &str, latitude: f64, longitude: f64, now_ms: i64) -> Result<Air> {
    parse_air(&get(&air_url(base, latitude, longitude))?, now_ms)
}

pub fn parse_air(v: &Value, now_ms: i64) -> Result<Air> {
    let hourly = v.get("hourly").ok_or_else(|| {
        CoreError::Service("Open-Meteo's air forecast had no hourly figures".into())
    })?;
    let times = column(hourly, "time");
    let cols: Vec<Vec<&Value>> = ["pm2_5", "pm10", "uv_index"]
        .iter()
        .map(|k| column(hourly, k))
        .collect();
    Ok(Air {
        fetched_at: now_ms,
        utc_offset: v
            .get("utc_offset_seconds")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        hours: times
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                Some(AirHour {
                    ts: t.as_i64()? * 1000,
                    pm2_5: at(&cols[0], i),
                    pm10: at(&cols[1], i),
                    uv: at(&cols[2], i),
                })
            })
            .collect(),
    })
}

/// Hourly fine-particle bands as Australian air-quality sites use them
/// (µg/m³), lowest first.
pub const PM25_BANDS: [(&str, f64); 5] = [
    ("Good", 0.0),
    ("Fair", 25.0),
    ("Poor", 50.0),
    ("Very poor", 100.0),
    ("Hazardous", 300.0),
];

pub fn pm25_band(v: f64) -> usize {
    PM25_BANDS
        .iter()
        .rposition(|(_, from)| v >= *from)
        .unwrap_or(0)
}

/// The UV index's bands (WHO), lowest first.
pub const UV_BANDS: [(&str, f64); 5] = [
    ("Low", 0.0),
    ("Moderate", 3.0),
    ("High", 6.0),
    ("Very high", 8.0),
    ("Extreme", 11.0),
];

pub fn uv_band(v: f64) -> usize {
    // Bands start at whole numbers of the rounded index.
    let v = v.round();
    UV_BANDS
        .iter()
        .rposition(|(_, from)| v >= *from)
        .unwrap_or(0)
}

impl Air {
    /// The hour that holds `now_ms`.
    pub fn now(&self, now_ms: i64) -> Option<&AirHour> {
        self.hours
            .iter()
            .rev()
            .find(|h| h.ts <= now_ms && now_ms - h.ts < 3_600_000)
    }

    /// The hour with the most fine particles in the next `hours` hours.
    pub fn peak(&self, now_ms: i64, hours: i64) -> Option<&AirHour> {
        self.hours
            .iter()
            .filter(|h| h.ts + 3_600_000 > now_ms && h.ts < now_ms + hours * 3_600_000)
            .filter(|h| h.pm2_5.is_some())
            .max_by(|a, b| a.pm2_5.unwrap_or(0.0).total_cmp(&b.pm2_5.unwrap_or(0.0)))
    }

    fn date_of(&self, ts: i64) -> Option<NaiveDate> {
        DateTime::from_timestamp(ts / 1000 + self.utc_offset, 0).map(|t| t.date_naive())
    }

    /// The highest UV index forecast on a day.
    pub fn uv_max(&self, date: NaiveDate) -> Option<f64> {
        self.hours
            .iter()
            .filter(|h| self.date_of(h.ts) == Some(date))
            .filter_map(|h| h.uv)
            .reduce(f64::max)
    }
}

// ---------------------------------------------------------------- shared

fn converter(u: &Units) -> Converter {
    Converter::new(Units::default(), u.clone())
}

/// The model's days in units `u`, by date.
fn shown(model: &[ModelDay], u: &Units) -> std::collections::BTreeMap<NaiveDate, ModelDay> {
    let c = converter(u);
    model
        .iter()
        .map(|m| {
            (
                m.date,
                ModelDay {
                    date: m.date,
                    max: m.max.map(|v| c.temp(v)),
                    min: m.min.map(|v| c.temp(v)),
                    rain: m.rain.map(|v| c.rain(v)),
                    wind: m.wind.map(|v| c.wind(v)),
                },
            )
        })
        .collect()
}

fn mean(v: &[f64]) -> Option<f64> {
    (!v.is_empty()).then(|| v.iter().sum::<f64>() / v.len() as f64)
}

// ---------------------------------------------------------------- skill

/// How the forecast for the day ahead has done against the station.
#[derive(Debug, Clone, PartialEq)]
pub struct Skill {
    pub from: NaiveDate,
    pub to: NaiveDate,
    /// Days with both a forecast and a record.
    pub days: usize,
    /// Forecast minus recorded, on average: above zero, the forecast runs
    /// warm.
    pub max_bias: f64,
    pub min_bias: f64,
    /// The typical miss, either way (mean absolute error).
    pub max_miss: f64,
    pub min_miss: f64,
    /// Days of 1 mm or more recorded, and how many of them were forecast.
    pub rain_days: usize,
    pub rain_caught: usize,
    /// Days forecast wet (1 mm or more) that stayed dry.
    pub false_alarms: usize,
    /// Days called right, wet or dry.
    pub rain_right: usize,
    /// The highs' and lows' bias each month (Jan first), with enough days.
    pub month_max: [Option<f64>; 12],
    pub month_min: [Option<f64>; 12],
}

/// The wet-day line, mm.
const WET_MM: f64 = 1.0;

/// Score `past` (the model's forecasts for past days) against the station's
/// `days`, both in units `u`. Needs a month of overlap.
pub fn skill(days: &[DayRecord], past: &[ModelDay], u: &Units) -> Option<Skill> {
    let model = shown(past, u);
    let wet = converter(u).rain(WET_MM);
    let (mut emax, mut emin) = (Vec::new(), Vec::new());
    let mut months_max: [Vec<f64>; 12] = Default::default();
    let mut months_min: [Vec<f64>; 12] = Default::default();
    let (mut rain_days, mut caught, mut false_alarms, mut right) = (0, 0, 0, 0);
    let (mut from, mut to) = (None, None);
    let mut n = 0;
    for d in days {
        let Some(m) = model.get(&d.date) else {
            continue;
        };
        let mut used = false;
        if let (Some(f), Some(r)) = (m.max, d.temp_max) {
            emax.push(f - r);
            months_max[d.date.month0() as usize].push(f - r);
            used = true;
        }
        if let (Some(f), Some(r)) = (m.min, d.temp_min) {
            emin.push(f - r);
            months_min[d.date.month0() as usize].push(f - r);
            used = true;
        }
        if let (Some(f), Some(r)) = (m.rain, d.rain) {
            let (fw, rw) = (f >= wet, r >= wet);
            rain_days += rw as usize;
            caught += (fw && rw) as usize;
            false_alarms += (fw && !rw) as usize;
            right += (fw == rw) as usize;
            used = true;
        }
        if used {
            n += 1;
            from.get_or_insert(d.date);
            to = Some(d.date);
        }
    }
    if n < 30 || emax.len() < 30 {
        return None;
    }
    let abs = |v: &[f64]| mean(&v.iter().map(|x| x.abs()).collect::<Vec<_>>());
    let by_month = |m: &[Vec<f64>; 12]| {
        let mut out = [None; 12];
        for (k, v) in m.iter().enumerate() {
            if v.len() >= 10 {
                out[k] = mean(v);
            }
        }
        out
    };
    Some(Skill {
        from: from?,
        to: to?,
        days: n,
        max_bias: mean(&emax)?,
        min_bias: mean(&emin).unwrap_or(0.0),
        max_miss: abs(&emax)?,
        min_miss: abs(&emin).unwrap_or(0.0),
        rain_days,
        rain_caught: caught,
        false_alarms,
        rain_right: right,
        month_max: by_month(&months_max),
        month_min: by_month(&months_min),
    })
}

impl Skill {
    /// What to take off a forecast high in a month (0 is January): that
    /// month's bias where there's enough of it, else the overall one.
    pub fn max_fix(&self, month0: usize) -> f64 {
        self.month_max[month0 % 12].unwrap_or(self.max_bias)
    }

    pub fn min_fix(&self, month0: usize) -> f64 {
        self.month_min[month0 % 12].unwrap_or(self.min_bias)
    }
}

// ---------------------------------------------------------------- long view

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct LongYear {
    pub year: i32,
    /// The model's mean temperature and rain for the year, adjusted to the
    /// station.
    pub mean: f64,
    pub rain: f64,
    /// The station's own, for years it recorded in full.
    pub station_mean: Option<f64>,
    pub station_rain: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct MonthNormal {
    pub max: Option<f64>,
    pub min: Option<f64>,
    pub rain: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct LongView {
    /// Full years, oldest first.
    pub years: Vec<LongYear>,
    /// The 1991–2020 normals from the model, adjusted to the station.
    pub normals: [MonthNormal; 12],
    /// The station's own normals, from its records.
    pub station_normals: [MonthNormal; 12],
    /// Station minus model over the days both have: what the adjustment
    /// adds to the model's highs and lows.
    pub offset_max: f64,
    pub offset_min: f64,
    /// The station's rain over the model's, on the same days.
    pub rain_ratio: f64,
    pub overlap_days: usize,
    /// Warming in degrees a decade, over all the years and since 1970.
    pub trend_all: Option<f64>,
    pub trend_recent: Option<f64>,
}

/// Least-squares slope of (x, y), per unit of x.
fn slope(points: &[(f64, f64)]) -> Option<f64> {
    if points.len() < 10 {
        return None;
    }
    let n = points.len() as f64;
    let mx = points.iter().map(|p| p.0).sum::<f64>() / n;
    let my = points.iter().map(|p| p.1).sum::<f64>() / n;
    let sxx: f64 = points.iter().map(|p| (p.0 - mx).powi(2)).sum();
    let sxy: f64 = points.iter().map(|p| (p.0 - mx) * (p.1 - my)).sum();
    (sxx > 0.0).then(|| sxy / sxx)
}

/// The long view from the archive and the station's days, both shown in
/// units `u`. Needs a few full years of archive.
pub fn long_view(days: &[DayRecord], archive: &[ModelDay], u: &Units) -> Option<LongView> {
    let model = shown(archive, u);
    // How the station differs from the model where both have the day.
    let (mut dmax, mut dmin) = (Vec::new(), Vec::new());
    let (mut rain_s, mut rain_m) = (0.0, 0.0);
    let mut overlap = 0;
    for d in days {
        let Some(m) = model.get(&d.date) else {
            continue;
        };
        overlap += 1;
        if let (Some(s), Some(x)) = (d.temp_max, m.max) {
            dmax.push(s - x);
        }
        if let (Some(s), Some(x)) = (d.temp_min, m.min) {
            dmin.push(s - x);
        }
        if let (Some(s), Some(x)) = (d.rain, m.rain) {
            rain_s += s;
            rain_m += x;
        }
    }
    let offset_max = if dmax.len() >= 60 { mean(&dmax)? } else { 0.0 };
    let offset_min = if dmin.len() >= 60 { mean(&dmin)? } else { 0.0 };
    let rain_ratio = if overlap >= 365 && rain_m > converter(u).rain(100.0) {
        (rain_s / rain_m).clamp(0.5, 2.0)
    } else {
        1.0
    };
    let adj = |m: &ModelDay| ModelDay {
        max: m.max.map(|v| v + offset_max),
        min: m.min.map(|v| v + offset_min),
        rain: m.rain.map(|v| v * rain_ratio),
        ..*m
    };
    // Years.
    let mut by_year: std::collections::BTreeMap<i32, (Vec<f64>, f64, usize)> = Default::default();
    for m in model.values().map(adj) {
        let e = by_year.entry(m.date.year()).or_default();
        if let (Some(a), Some(b)) = (m.max, m.min) {
            e.0.push((a + b) / 2.0);
        }
        e.1 += m.rain.unwrap_or(0.0);
        e.2 += m.rain.is_some() as usize;
    }
    let mut station_year: std::collections::BTreeMap<i32, (Vec<f64>, f64, usize)> =
        Default::default();
    for d in days {
        let e = station_year.entry(d.date.year()).or_default();
        if let (Some(a), Some(b)) = (d.temp_max, d.temp_min) {
            e.0.push((a + b) / 2.0);
        }
        e.1 += d.rain.unwrap_or(0.0);
        e.2 += d.rain.is_some() as usize;
    }
    let years: Vec<LongYear> = by_year
        .iter()
        .filter(|(_, v)| v.0.len() >= 360 && v.2 >= 360)
        .filter_map(|(y, v)| {
            let s = station_year
                .get(y)
                .filter(|s| s.0.len() >= 330 && s.2 >= 330);
            Some(LongYear {
                year: *y,
                mean: mean(&v.0)?,
                rain: v.1,
                station_mean: s.and_then(|s| mean(&s.0)),
                station_rain: s.map(|s| s.1),
            })
        })
        .collect();
    if years.len() < 5 {
        return None;
    }
    // Normals, 1991–2020.
    let mut normals = [MonthNormal::default(); 12];
    for (k, n) in normals.iter_mut().enumerate() {
        let in_month: Vec<ModelDay> = model
            .values()
            .filter(|m| (1991..=2020).contains(&m.date.year()) && m.date.month0() as usize == k)
            .map(adj)
            .collect();
        let maxes: Vec<f64> = in_month.iter().filter_map(|m| m.max).collect();
        let mins: Vec<f64> = in_month.iter().filter_map(|m| m.min).collect();
        let rain: f64 = in_month.iter().filter_map(|m| m.rain).sum();
        let ys = in_month
            .iter()
            .map(|m| m.date.year())
            .collect::<std::collections::BTreeSet<_>>()
            .len();
        *n = MonthNormal {
            max: mean(&maxes),
            min: mean(&mins),
            rain: (ys >= 20).then(|| rain / ys as f64),
        };
    }
    let mut station_normals = [MonthNormal::default(); 12];
    for (k, n) in station_normals.iter_mut().enumerate() {
        let in_month: Vec<&DayRecord> = days
            .iter()
            .filter(|d| d.date.month0() as usize == k)
            .collect();
        let maxes: Vec<f64> = in_month.iter().filter_map(|d| d.temp_max).collect();
        let mins: Vec<f64> = in_month.iter().filter_map(|d| d.temp_min).collect();
        // Rain per month from months with most days recorded.
        let mut totals: std::collections::BTreeMap<i32, (f64, usize)> = Default::default();
        for d in &in_month {
            if let Some(r) = d.rain {
                let e = totals.entry(d.date.year()).or_default();
                e.0 += r;
                e.1 += 1;
            }
        }
        let full: Vec<f64> = totals.values().filter(|t| t.1 >= 25).map(|t| t.0).collect();
        *n = MonthNormal {
            max: (maxes.len() >= 25).then(|| mean(&maxes)).flatten(),
            min: (mins.len() >= 25).then(|| mean(&mins)).flatten(),
            rain: mean(&full),
        };
    }
    let pts = |from: i32| -> Vec<(f64, f64)> {
        years
            .iter()
            .filter(|y| y.year >= from)
            .map(|y| (y.year as f64, y.mean))
            .collect()
    };
    Some(LongView {
        trend_all: slope(&pts(i32::MIN)).map(|s| s * 10.0),
        trend_recent: slope(&pts(1970)).map(|s| s * 10.0),
        years,
        normals,
        station_normals,
        offset_max,
        offset_min,
        rain_ratio,
        overlap_days: overlap,
    })
}

// ---------------------------------------------------------------- sensors

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Verdict {
    /// In line with how the station usually compares.
    Fine,
    /// Worth a look.
    Look,
    /// Not enough to go on.
    Unknown,
}

/// One sensor: how it compares with the model lately and usually.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Check {
    pub verdict: Verdict,
    /// Temperature: station minus model, in degrees. Rain and wind: station
    /// over model, as a ratio.
    pub recent: Option<f64>,
    pub usual: Option<f64>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SensorCheck {
    /// The last day the model has.
    pub to: NaiveDate,
    pub temp: Check,
    pub rain: Check,
    pub wind: Check,
}

/// A station day and the model's day for the same date.
type Pair<'a> = (&'a DayRecord, &'a ModelDay);

/// A station figure and the model's to compare.
type Figures = dyn Fn(&DayRecord, &ModelDay) -> Option<(f64, f64)>;

/// How far the recent window reaches back, days.
pub const RECENT_DAYS: i64 = 60;
/// Rain needs longer to say anything.
pub const RECENT_RAIN_DAYS: i64 = 90;

/// Compare the station's last weeks with the model, against how the two
/// usually compare. Both in units `u`.
pub fn sensor_check(days: &[DayRecord], archive: &[ModelDay], u: &Units) -> Option<SensorCheck> {
    let model = shown(archive, u);
    let to = *model.keys().next_back()?;
    let pairs: Vec<(&DayRecord, &ModelDay)> = days
        .iter()
        .filter_map(|d| model.get(&d.date).map(|m| (d, m)))
        .collect();
    if pairs.is_empty() {
        return None;
    }
    let split = |window: i64| -> (Vec<Pair>, Vec<Pair>) {
        let from = to - chrono::Duration::days(window);
        pairs.iter().partition(|(d, _)| d.date > from)
    };
    // Temperature: the mean of highs and lows, station minus model.
    let temp = {
        let (recent, before) = split(RECENT_DAYS);
        let diff = |v: &[(&DayRecord, &ModelDay)]| -> Vec<f64> {
            v.iter()
                .filter_map(|(d, m)| {
                    Some((d.temp_max? + d.temp_min?) / 2.0 - (m.max? + m.min?) / 2.0)
                })
                .collect()
        };
        let (r, b) = (diff(&recent), diff(&before));
        let recent = (r.len() >= 30).then(|| mean(&r)).flatten();
        let usual = (b.len() >= 180).then(|| mean(&b)).flatten();
        let limit = converter(u).temp_delta(1.5);
        Check {
            verdict: match (recent, usual) {
                (Some(r), Some(b)) if (r - b).abs() > limit => Verdict::Look,
                (Some(_), Some(_)) => Verdict::Fine,
                _ => Verdict::Unknown,
            },
            recent,
            usual,
        }
    };
    let ratio_check = |window: i64, get: &Figures, enough: f64, low: f64, high: f64| {
        let (recent, before) = split(window);
        let ratio = |v: &[(&DayRecord, &ModelDay)], days: usize| -> Option<f64> {
            let got: Vec<(f64, f64)> = v.iter().filter_map(|(d, m)| get(d, m)).collect();
            let (s, m): (f64, f64) = got.iter().fold((0.0, 0.0), |a, p| (a.0 + p.0, a.1 + p.1));
            (got.len() >= days && m >= enough).then(|| s / m)
        };
        let recent = ratio(&recent, window as usize / 2);
        let usual = ratio(&before, 180);
        Check {
            verdict: match (recent, usual) {
                (Some(r), Some(b)) if b > 0.0 && (r / b < low || r / b > high) => Verdict::Look,
                (Some(_), Some(_)) => Verdict::Fine,
                _ => Verdict::Unknown,
            },
            recent,
            usual,
        }
    };
    let c = converter(u);
    let rain = ratio_check(
        RECENT_RAIN_DAYS,
        &|d, m| Some((d.rain?, m.rain?)),
        c.rain(30.0),
        0.6,
        1.6,
    );
    let wind = ratio_check(
        RECENT_DAYS,
        &|d, m| Some((d.wind_avg_max?, m.wind?)),
        c.wind(100.0),
        0.7,
        1.4,
    );
    Some(SensorCheck {
        to,
        temp,
        rain,
        wind,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    fn date(y: i32, m: u32, d: u32) -> NaiveDate {
        NaiveDate::from_ymd_opt(y, m, d).unwrap()
    }

    #[test]
    fn parses_daily_and_air() {
        let v: Value = serde_json::from_str(
            r#"{"latitude":-38.6,"longitude":145.9,"utc_offset_seconds":39600,
            "daily_units":{"temperature_2m_max":"°C"},
            "daily":{"time":["2026-11-30","2026-12-01"],
              "temperature_2m_max":[21.4,null],"temperature_2m_min":[9.1,10.2],
              "precipitation_sum":[0.0,4.6],"wind_speed_10m_max":[18.7,25.2]}}"#,
        )
        .unwrap();
        let d = parse_days(&v).unwrap();
        assert_eq!(d.len(), 2);
        assert_eq!(d[0].date, date(2026, 11, 30));
        assert_eq!(d[0].max, Some(21.4));
        assert_eq!(d[1].max, None);
        assert_eq!(d[1].rain, Some(4.6));
        assert!(days_url(
            ARCHIVE_URL,
            -38.6,
            145.9,
            date(1940, 1, 1),
            date(2026, 11, 27)
        )
        .contains("start_date=1940-01-01&end_date=2026-11-27"));

        let v: Value = serde_json::from_str(
            r#"{"utc_offset_seconds":39600,"hourly":{"time":[1764766800,1764770400,1764774000],
            "pm2_5":[8.0,62.5,null],"pm10":[12.0,80.0,null],"uv_index":[0.0,7.4,9.6]}}"#,
        )
        .unwrap();
        let a = parse_air(&v, 0).unwrap();
        assert_eq!(a.hours.len(), 3);
        let now = 1764766800 * 1000 + 600_000;
        assert_eq!(a.now(now).unwrap().pm2_5, Some(8.0));
        assert_eq!(a.peak(now, 48).unwrap().pm2_5, Some(62.5));
        assert_eq!(PM25_BANDS[pm25_band(62.5)].0, "Poor");
        assert_eq!(UV_BANDS[uv_band(7.4)].0, "High");
        assert_eq!(UV_BANDS[uv_band(10.6)].0, "Extreme");
        // 1764766800 is 0:00 on 4 Dec 2025 at UTC+11.
        assert_eq!(a.uv_max(date(2025, 12, 4)), Some(9.6));
    }

    fn station(from: NaiveDate, n: i64, f: impl Fn(i64) -> (f64, f64, f64, f64)) -> Vec<DayRecord> {
        (0..n)
            .map(|k| {
                let (max, min, rain, wind) = f(k);
                DayRecord {
                    date: from + Duration::days(k),
                    temp_max: Some(max),
                    temp_min: Some(min),
                    rain: Some(rain),
                    wind_avg_max: Some(wind),
                    ..Default::default()
                }
            })
            .collect()
    }

    fn model(from: NaiveDate, n: i64, f: impl Fn(i64) -> (f64, f64, f64, f64)) -> Vec<ModelDay> {
        (0..n)
            .map(|k| {
                let (max, min, rain, wind) = f(k);
                ModelDay {
                    date: from + Duration::days(k),
                    max: Some(max),
                    min: Some(min),
                    rain: Some(rain),
                    wind: Some(wind),
                }
            })
            .collect()
    }

    #[test]
    fn scores_the_forecast() {
        let from = date(2025, 12, 1);
        let wave = |k: i64| 20.0 + 5.0 * ((k as f64) / 9.0).sin();
        let days = station(from, 365, |k| {
            (
                wave(k),
                wave(k) - 10.0,
                if k % 4 == 0 { 6.0 } else { 0.0 },
                20.0,
            )
        });
        // The forecast runs 1.5° warm on highs, and calls every third day wet.
        let past = model(from, 365, |k| {
            (
                wave(k) + 1.5,
                wave(k) - 10.0,
                if k % 3 == 0 { 5.0 } else { 0.0 },
                30.0,
            )
        });
        let s = skill(&days, &past, &Units::default()).unwrap();
        assert_eq!(s.days, 365);
        assert!((s.max_bias - 1.5).abs() < 1e-9);
        assert!((s.max_miss - 1.5).abs() < 1e-9);
        assert!(s.min_bias.abs() < 1e-9);
        assert_eq!(s.rain_days, 92);
        // Days that are both multiples of 3 and 4.
        assert_eq!(s.rain_caught, 31);
        assert!((s.max_fix(0) - 1.5).abs() < 1e-9);
        // In °F the bias is 2.7°.
        let f = Units {
            temp: "°F".into(),
            ..Units::default()
        };
        let conv = Converter::new(Units::default(), f.clone());
        let days_f: Vec<DayRecord> = days.iter().map(|d| conv.day(d)).collect();
        let s = skill(&days_f, &past, &f).unwrap();
        assert!((s.max_bias - 2.7).abs() < 1e-9);
        assert!(skill(&days[..10], &past, &Units::default()).is_none());
    }

    #[test]
    fn long_view_adjusts_to_the_station() {
        // Forty years of model, warming 0.2° a decade; the station, 1° cooler
        // and 10 % wetter, for the last five.
        let from = date(1981, 1, 1);
        let n = (date(2020, 12, 31) - from).num_days() + 1;
        let t = |k: i64| 15.0 + 0.02 * k as f64 / 365.25;
        let archive = model(from, n, |k| {
            (
                t(k) + 5.0,
                t(k) - 5.0,
                if k % 5 == 0 { 10.0 } else { 0.0 },
                30.0,
            )
        });
        let sfrom = date(2016, 1, 1);
        let off = (sfrom - from).num_days();
        let days = station(sfrom, n - off, |k| {
            let k = k + off;
            (
                t(k) + 4.0,
                t(k) - 6.0,
                if k % 5 == 0 { 11.0 } else { 0.0 },
                20.0,
            )
        });
        let l = long_view(&days, &archive, &Units::default()).unwrap();
        assert!((l.offset_max + 1.0).abs() < 1e-9);
        assert!((l.offset_min + 1.0).abs() < 1e-9);
        assert!((l.rain_ratio - 1.1).abs() < 1e-9);
        assert_eq!(l.years.len(), 40);
        assert!(
            (l.trend_all.unwrap() - 0.2).abs() < 0.01,
            "{:?}",
            l.trend_all
        );
        assert!(l.years[0].station_mean.is_none());
        assert!(l.years[39].station_mean.is_some());
        // Normals are adjusted: January highs about 1° under the model's.
        let jan = l.normals[0].max.unwrap();
        assert!((jan - (t(365 * 25) + 4.0)).abs() < 0.2, "{jan}");
        assert!(l.station_normals[0].max.is_some());
    }

    #[test]
    fn spots_a_drifting_sensor() {
        let from = date(2025, 1, 1);
        let n = 400;
        let archive = model(from, n, |k| {
            (25.0, 12.0, if k % 3 == 0 { 6.0 } else { 0.0 }, 30.0)
        });
        // The thermometer reads 0.5° warm, then 3° warm for the last 50
        // days; the gauge catches nothing for the last 90; wind is fine.
        let days = station(from, n, |k| {
            let warm = if k >= n - 50 { 3.0 } else { 0.5 };
            let rain = if k % 3 == 0 && k < n - 90 { 6.0 } else { 0.0 };
            (25.0 + warm, 12.0 + warm, rain, 20.0)
        });
        let c = sensor_check(&days, &archive, &Units::default()).unwrap();
        assert_eq!(c.temp.verdict, Verdict::Look);
        assert!((c.temp.usual.unwrap() - 0.5).abs() < 1e-9);
        assert_eq!(c.rain.verdict, Verdict::Look);
        assert_eq!(c.rain.recent, Some(0.0));
        assert_eq!(c.wind.verdict, Verdict::Fine);
        // A healthy station.
        let good = station(from, n, |k| {
            (25.4, 12.4, if k % 3 == 0 { 5.5 } else { 0.0 }, 21.0)
        });
        let c = sensor_check(&good, &archive, &Units::default()).unwrap();
        assert_eq!(
            (c.temp.verdict, c.rain.verdict, c.wind.verdict),
            (Verdict::Fine, Verdict::Fine, Verdict::Fine)
        );
    }
}
