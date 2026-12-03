//! How dates are written in the printed reports: day or month first. Set
//! from the app's settings. (Reports and exports keep the decimal point, as
//! spreadsheets and other programs read them.)

use std::sync::atomic::{AtomicBool, Ordering};

use chrono::{Datelike, NaiveDate};

static MONTH_FIRST: AtomicBool = AtomicBool::new(false);

pub fn set(month_first: bool) {
    MONTH_FIRST.store(month_first, Ordering::Relaxed);
}

pub fn month_first() -> bool {
    MONTH_FIRST.load(Ordering::Relaxed)
}

const MONTHS: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// "14 Oct" or "Oct 14".
pub fn short(d: NaiveDate) -> String {
    if month_first() {
        format!("{} {}", MONTHS[d.month0() as usize], d.day())
    } else {
        format!("{} {}", d.day(), MONTHS[d.month0() as usize])
    }
}
