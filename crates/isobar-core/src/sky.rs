//! The moon's phase, and the sun's twilight and golden hour, worked out
//! from the date and the station's place. Positions use the short series
//! from the Astronomical Almanac, good to a fraction of a degree, which puts
//! the phases within an hour or so.

use chrono::{Datelike, NaiveDate};

use crate::seasons::declination;

/// The moon's month, in days, from new moon to new moon.
pub const SYNODIC: f64 = 29.530_588;

/// Days since noon UTC on 1 January 2000.
fn days_j2000(ms: i64) -> f64 {
    ms as f64 / 86_400_000.0 - 10_957.5
}

fn wrap(deg: f64) -> f64 {
    deg.rem_euclid(360.0)
}

fn sin_d(x: f64) -> f64 {
    x.to_radians().sin()
}

/// How far the moon is ahead of the sun along the sky, in degrees (0 at new
/// moon, 180 at full).
pub fn elongation(ms: i64) -> f64 {
    let d = days_j2000(ms);
    // The sun.
    let l = 280.460 + 0.985_647_4 * d;
    let g = 357.528 + 0.985_600_3 * d;
    let sun = l + 1.915 * sin_d(g) + 0.020 * sin_d(2.0 * g);
    // The moon, with its largest wobbles.
    let lm = 218.316 + 13.176_396 * d;
    let mm = 134.963 + 13.064_993 * d;
    let dd = lm - l;
    let f = 93.272 + 13.229_350 * d;
    let moon = lm
        + 6.289 * sin_d(mm)
        + 1.274 * sin_d(2.0 * dd - mm)
        + 0.658 * sin_d(2.0 * dd)
        + 0.214 * sin_d(2.0 * mm)
        - 0.185 * sin_d(g)
        - 0.114 * sin_d(2.0 * f)
        + 0.059 * sin_d(2.0 * dd - 2.0 * mm)
        + 0.057 * sin_d(2.0 * dd - g - mm)
        + 0.053 * sin_d(2.0 * dd + mm)
        + 0.046 * sin_d(2.0 * dd - g)
        - 0.041 * sin_d(g - mm)
        - 0.035 * sin_d(dd)
        - 0.030 * sin_d(g + mm);
    wrap(moon - sun)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Phase {
    New,
    WaxingCrescent,
    FirstQuarter,
    WaxingGibbous,
    Full,
    WaningGibbous,
    LastQuarter,
    WaningCrescent,
}

impl Phase {
    pub fn name(self) -> &'static str {
        match self {
            Phase::New => "New moon",
            Phase::WaxingCrescent => "Waxing crescent",
            Phase::FirstQuarter => "First quarter",
            Phase::WaxingGibbous => "Waxing gibbous",
            Phase::Full => "Full moon",
            Phase::WaningGibbous => "Waning gibbous",
            Phase::LastQuarter => "Last quarter",
            Phase::WaningCrescent => "Waning crescent",
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Moon {
    /// Degrees ahead of the sun: 0 new, 90 first quarter, 180 full.
    pub elongation: f64,
    /// The part of the face lit, 0 to 1.
    pub lit: f64,
    /// Days since new moon.
    pub age: f64,
    pub phase: Phase,
    /// Unix ms of the next new and full moons.
    pub next_new: i64,
    pub next_full: i64,
}

impl Moon {
    pub fn waxing(&self) -> bool {
        self.elongation < 180.0
    }
}

fn phase_of(e: f64) -> Phase {
    // A named quarter, full or new is about a day either side of the moment.
    match e {
        e if !(6.0..354.0).contains(&e) => Phase::New,
        e if e < 84.0 => Phase::WaxingCrescent,
        e if e < 96.0 => Phase::FirstQuarter,
        e if e < 174.0 => Phase::WaxingGibbous,
        e if e < 186.0 => Phase::Full,
        e if e < 264.0 => Phase::WaningGibbous,
        e if e < 276.0 => Phase::LastQuarter,
        _ => Phase::WaningCrescent,
    }
}

/// The next moment after `ms` the moon is `target` degrees ahead of the sun.
fn next_at(ms: i64, target: f64) -> i64 {
    let ahead = |t: i64| wrap(target - elongation(t));
    // About 12.2° a day: step there, then close in.
    let mut t = ms + (ahead(ms) / 12.19 * 86_400_000.0) as i64;
    for _ in 0..8 {
        let a = ahead(t);
        let step = if a > 180.0 { a - 360.0 } else { a };
        t += (step / 12.19 * 86_400_000.0) as i64;
    }
    if t <= ms {
        t += (SYNODIC * 86_400_000.0) as i64;
        return next_at(t - 86_400_000, target);
    }
    t
}

/// The moon at a moment (Unix ms).
pub fn moon(ms: i64) -> Moon {
    let e = elongation(ms);
    Moon {
        elongation: e,
        lit: (1.0 - e.to_radians().cos()) / 2.0,
        age: e / 360.0 * SYNODIC,
        phase: phase_of(e),
        next_new: next_at(ms, 0.0),
        next_full: next_at(ms, 180.0),
    }
}

/// The sun's day at a place, in minutes after local midnight.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct SunDay {
    pub noon: f64,
    /// First light (civil dawn, sun 6° below the horizon) and last light.
    pub first_light: Option<f64>,
    pub last_light: Option<f64>,
    pub sunrise: Option<f64>,
    pub sunset: Option<f64>,
    /// Golden hour: the sun lower than 6° above the horizon. The morning's
    /// ends and the evening's starts at these times.
    pub golden_morning_end: Option<f64>,
    pub golden_evening_start: Option<f64>,
}

/// Half the time, in minutes, that the sun's centre is above `altitude`
/// degrees; None if it never rises that high, 720 if it never sets.
fn half_above(latitude: f64, date: NaiveDate, altitude: f64) -> Option<f64> {
    let phi = latitude.to_radians();
    let d = declination(date);
    let c = (altitude.to_radians().sin() - phi.sin() * d.sin()) / (phi.cos() * d.cos());
    if c >= 1.0 {
        None
    } else if c <= -1.0 {
        Some(720.0)
    } else {
        Some(c.acos().to_degrees() * 4.0)
    }
}

/// The equation of time in minutes: how far sundial noon runs ahead of
/// clock noon.
pub fn equation_of_time(date: NaiveDate) -> f64 {
    let g = 2.0 * std::f64::consts::PI / 365.0 * date.ordinal0() as f64;
    229.18
        * (0.000_075 + 0.001_868 * g.cos()
            - 0.032_077 * g.sin()
            - 0.014_615 * (2.0 * g).cos()
            - 0.040_849 * (2.0 * g).sin())
}

/// Solar noon in minutes after local midnight, from the longitude (east
/// positive) and the clock's offset from UTC in minutes.
pub fn solar_noon(longitude: f64, date: NaiveDate, utc_offset_min: f64) -> f64 {
    720.0 - 4.0 * longitude - equation_of_time(date) + utc_offset_min
}

/// The sun's day at a latitude, around a solar noon in local minutes (from
/// [`solar_noon`], or halfway between the station's sunrise and sunset).
pub fn sun_day(latitude: f64, date: NaiveDate, noon: f64) -> SunDay {
    let pair = |alt: f64| {
        half_above(latitude, date, alt)
            .filter(|h| *h < 720.0)
            .map(|h| (noon - h, noon + h))
    };
    let civil = pair(-6.0);
    let rise = pair(-0.833);
    let golden = pair(6.0);
    SunDay {
        noon,
        first_light: civil.map(|p| p.0),
        last_light: civil.map(|p| p.1),
        sunrise: rise.map(|p| p.0),
        sunset: rise.map(|p| p.1),
        golden_morning_end: golden.map(|p| p.0),
        golden_evening_start: golden.map(|p| p.1),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use chrono::{TimeZone, Utc};

    fn ms(y: i32, m: u32, d: u32, h: u32, min: u32) -> i64 {
        Utc.with_ymd_and_hms(y, m, d, h, min, 0)
            .unwrap()
            .timestamp_millis()
    }

    #[test]
    fn moon_phases() {
        // Full moon 25 Dec 2015 11:11 UTC; new moon 13 Nov 2023 09:27 UTC.
        let full = moon(ms(2015, 12, 25, 11, 11));
        assert_eq!(full.phase, Phase::Full);
        assert!(full.lit > 0.99, "{}", full.lit);
        let new = moon(ms(2023, 11, 15, 9, 27));
        assert_eq!(new.phase, Phase::WaxingCrescent);
        assert!((new.age - 2.0).abs() < 0.15, "{}", new.age);
        // The next full moon after 20 Dec 2015, within an hour.
        let m = moon(ms(2015, 12, 20, 0, 0));
        assert!(m.waxing());
        assert!((m.next_full - ms(2015, 12, 25, 11, 11)).abs() < 3_600_000);
        // First quarter 18 Dec 2015 15:14 UTC.
        assert_eq!(moon(ms(2015, 12, 18, 15, 14)).phase, Phase::FirstQuarter);
        let nn = moon(ms(2023, 11, 1, 0, 0)).next_new;
        assert!((nn - ms(2023, 11, 13, 9, 27)).abs() < 3_600_000, "{nn}");
    }

    #[test]
    fn twilight_in_sydney() {
        // Sydney on 21 Dec: sunrise 5:41, sunset 20:05, first light 5:12,
        // last light 20:34 (AEDT, UTC+11).
        let date = NaiveDate::from_ymd_opt(2026, 12, 21).unwrap();
        let noon = solar_noon(151.21, date, 660.0);
        let s = sun_day(-33.87, date, noon);
        let near = |v: Option<f64>, h: f64, m: f64| (v.unwrap() - (h * 60.0 + m)).abs() < 4.0;
        assert!(near(s.sunrise, 5.0, 41.0), "{:?}", s.sunrise);
        assert!(near(s.sunset, 20.0, 5.0), "{:?}", s.sunset);
        assert!(near(s.first_light, 5.0, 12.0), "{:?}", s.first_light);
        assert!(near(s.last_light, 20.0, 34.0), "{:?}", s.last_light);
        assert!(s.golden_evening_start.unwrap() < s.sunset.unwrap());
        // No night in the far north at midsummer.
        let north = sun_day(78.0, NaiveDate::from_ymd_opt(2026, 6, 21).unwrap(), 720.0);
        assert_eq!(north.sunrise, None);
    }
}
