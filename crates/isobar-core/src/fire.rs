//! An indicative forest fire danger index from the station's own readings:
//! McArthur's Forest Fire Danger Index (FFDI, the Mark 5 meter as Noble and
//! others wrote it down), with the drought factor worked out from the
//! station's rain through the Keetch-Byram drought index and Griffiths'
//! formula.
//!
//! It is not the official rating. Fire agencies use gridded weather, fuel
//! loads and their own judgement, and since 2022 Australia rates fire danger
//! on a different scale. This is the old index and its bands, as a guide to
//! how the weather at the station is shaping up.

use chrono::NaiveDate;

use crate::dayfile::DayRecord;
use crate::live::Units;
use crate::units::Converter;

/// One day of the index.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FireDay {
    pub date: NaiveDate,
    /// Keetch-Byram drought index, mm of rain needed to wet the soil (0 to
    /// 203), at the end of the day.
    pub kbdi: f64,
    /// Drought factor, 0 to 10: how much of the fine fuel is dry enough to
    /// burn.
    pub drought: f64,
    /// The day's peak index from its highest temperature, lowest humidity
    /// and strongest average wind, when the station has them.
    pub ffdi: Option<f64>,
}

/// McArthur's index from the drought factor, temperature (°C), relative
/// humidity (%) and the 10-minute average wind (km/h).
pub fn ffdi(drought: f64, temp_c: f64, humidity: f64, wind_kmh: f64) -> f64 {
    let df = drought.clamp(0.0, 10.0);
    if df <= 0.0 {
        return 0.0;
    }
    2.0 * (-0.45 + 0.987 * df.ln() - 0.0345 * humidity.clamp(0.0, 100.0)
        + 0.0338 * temp_c
        + 0.0234 * wind_kmh.max(0.0))
    .exp()
}

/// The old fire danger bands, lowest first.
pub const BANDS: [(&str, f64); 6] = [
    ("Low–moderate", 0.0),
    ("High", 12.0),
    ("Very high", 25.0),
    ("Severe", 50.0),
    ("Extreme", 75.0),
    ("Catastrophic", 100.0),
];

/// Which band an index is in (an index into [`BANDS`]).
pub fn band(ffdi: f64) -> usize {
    BANDS
        .iter()
        .rposition(|(_, from)| ffdi >= *from)
        .unwrap_or(0)
}

/// The band's name.
pub fn band_name(ffdi: f64) -> &'static str {
    BANDS[band(ffdi)].0
}

/// The day's change in the Keetch-Byram index from drying, for a day's top
/// temperature (°C) and the place's mean yearly rain (mm). Crane's metric
/// form.
fn kbdi_drying(q: f64, max_c: f64, annual_mm: f64) -> f64 {
    let evap = 0.968 * (0.0875 * max_c + 1.5552).exp() - 8.30;
    let dq = (203.2 - q) * evap.max(0.0) / (1.0 + 10.88 * (-0.001736 * annual_mm).exp()) * 1e-3;
    dq.max(0.0)
}

/// Griffiths' drought factor from the drought index and recent rain:
/// `events` are (days since the event's wettest day, the event's total mm)
/// for the last 20 days.
fn drought_factor(kbdi: f64, events: &[(i64, f64)]) -> f64 {
    let mut x: f64 = 1.0;
    for &(n, p) in events {
        if p <= 2.0 {
            continue;
        }
        let age = if n < 1 { 0.8 } else { n as f64 };
        let a = age.powf(1.3);
        x = x.min(a / (a + p - 2.0));
    }
    let limit = if kbdi < 20.0 {
        1.0 / (1.0 + 0.1135 * kbdi)
    } else {
        75.0 / (270.525 - 1.267 * kbdi)
    };
    let x = x.min(limit.clamp(0.0, 1.0));
    let df = 10.5 * (1.0 - (-(kbdi + 30.0) / 40.0).exp()) * (41.0 * x * x + x)
        / (40.0 * x * x + x + 1.0);
    df.clamp(0.0, 10.0)
}

/// The mean yearly rain in mm, from days in metric units; 800 mm when
/// there's under a year to go on.
fn annual_rain(days: &[DayRecord]) -> f64 {
    let with: Vec<f64> = days.iter().filter_map(|d| d.rain).collect();
    if with.len() < 330 {
        return 800.0;
    }
    with.iter().sum::<f64>() / (with.len() as f64 / 365.25)
}

/// A run of rain days.
struct Event {
    wettest: NaiveDate,
    wettest_mm: f64,
    total: f64,
    last: NaiveDate,
}

/// The index for every day on record, oldest first. `u` is the units the
/// days are in. The drought index starts at 50 mm and settles within a few
/// months, so the first season is rough.
pub fn history(days: &[DayRecord], u: &Units) -> Vec<FireDay> {
    let c = Converter::new(u.clone(), Units::default());
    let metric: Vec<DayRecord> = days.iter().map(|d| c.day(d)).collect();
    let annual = annual_rain(&metric);
    let mut q: f64 = 50.0;
    // The current run of rain days: its running total and wettest day.
    let mut spell = 0.0;
    let mut events: Vec<Event> = Vec::new();
    let mut out = Vec::with_capacity(metric.len());
    let mut prev: Option<NaiveDate> = None;
    for d in &metric {
        // A gap in the record breaks a run of rain.
        if prev.is_some_and(|p| (d.date - p).num_days() > 1) {
            spell = 0.0;
        }
        prev = Some(d.date);
        let rain = d.rain.unwrap_or(0.0).max(0.0);
        if rain > 0.0 {
            // The first 5 mm of a run of rain wets the canopy and litter.
            let net = (spell + rain - 5.08).max(0.0) - (spell - 5.08f64).max(0.0);
            q = (q - net).max(0.0);
            spell += rain;
            match events.last_mut() {
                Some(e) if (d.date - e.last).num_days() == 1 => {
                    e.total += rain;
                    e.last = d.date;
                    if rain >= e.wettest_mm {
                        e.wettest = d.date;
                        e.wettest_mm = rain;
                    }
                }
                _ => events.push(Event {
                    wettest: d.date,
                    wettest_mm: rain,
                    total: rain,
                    last: d.date,
                }),
            }
        } else {
            spell = 0.0;
        }
        if let Some(t) = d.temp_max {
            q = (q + kbdi_drying(q, t, annual)).min(203.2);
        }
        events.retain(|e| (d.date - e.last).num_days() <= 20);
        let ev: Vec<(i64, f64)> = events
            .iter()
            .map(|e| ((d.date - e.wettest).num_days(), e.total))
            .collect();
        let df = drought_factor(q, &ev);
        let index = match (d.temp_max, d.hum_min, d.wind_avg_max) {
            (Some(t), Some(h), Some(w)) => Some(ffdi(df, t, h, w)),
            _ => None,
        };
        out.push(FireDay {
            date: d.date,
            kbdi: q,
            drought: df,
            ffdi: index,
        });
    }
    out
}

/// The index now, from the latest drought factor and a live reading in
/// units `u`.
pub fn now(drought: f64, temp: f64, humidity: f64, wind_avg: f64, u: &Units) -> f64 {
    let c = Converter::new(u.clone(), Units::default());
    ffdi(drought, c.temp(temp), humidity, c.wind(wind_avg))
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::Duration;

    #[test]
    fn mcarthur_index() {
        // Black Saturday at Kilmore East, 7 Feb 2009 (DF 10, 46 °C, 6 %,
        // about 60 km/h): well over 100.
        assert!(ffdi(10.0, 46.0, 6.0, 60.0) > 150.0);
        // A mild spring day.
        let mild = ffdi(5.0, 20.0, 60.0, 10.0);
        assert!(mild < 5.0, "{mild}");
        // DF 10, 35 °C, 10 %, 30 km/h: a severe day, about 58.
        let ex = ffdi(10.0, 35.0, 10.0, 30.0);
        assert!((ex - 57.7).abs() < 0.5, "{ex}");
        assert_eq!(band_name(11.9), "Low–moderate");
        assert_eq!(band_name(12.0), "High");
        assert_eq!(band_name(60.0), "Severe");
        assert_eq!(band_name(140.0), "Catastrophic");
    }

    #[test]
    fn drought_follows_the_rain() {
        let start = NaiveDate::from_ymd_opt(2025, 1, 1).unwrap();
        let day = |k: i64, rain: f64, max: f64| DayRecord {
            date: start + Duration::days(k),
            rain: Some(rain),
            temp_max: Some(max),
            hum_min: Some(20.0),
            wind_avg_max: Some(25.0),
            ..Default::default()
        };
        // Sixty hot dry days, then 40 mm.
        let mut days: Vec<DayRecord> = (0..60).map(|k| day(k, 0.0, 34.0)).collect();
        days.push(day(60, 40.0, 22.0));
        days.extend((61..64).map(|k| day(k, 0.0, 30.0)));
        let h = history(&days, &Units::default());
        assert!(h[59].kbdi > 100.0, "{}", h[59].kbdi);
        assert!(h[59].drought > 9.0, "{}", h[59].drought);
        assert!(h[60].kbdi < h[59].kbdi - 30.0);
        // Wet fuel the day after the rain.
        assert!(h[61].drought < 4.0, "{}", h[61].drought);
        assert!(h[59].ffdi.unwrap() > h[61].ffdi.unwrap());
    }
}
