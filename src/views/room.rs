//! Across the room: the main readings in very large type, filling the
//! window, for a screen on the far side of the room. Esc leaves; F11 fills
//! the screen.

use std::time::{Duration, Instant};

use chrono::{Local, TimeZone};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Painter, Pos2, Rect, Sense, Ui};
use isobar_core::analytics::{self as an, compass};
use isobar_core::live::LiveReading;

use crate::app::Snapshot;
use crate::format::{self, num, signed};
use crate::settings::Settings;
use crate::theme::{self, Palette};

#[derive(Default)]
pub struct Room {
    /// When the pointer last moved, to show the way out and then hide it
    /// with the cursor.
    moved: Option<Instant>,
    last_pointer: Option<Pos2>,
}

/// Text drawn at a point; returns the rect it took.
fn put(painter: &Painter, at: Pos2, align: Align2, text: &str, font: FontId, c: Color32) -> Rect {
    painter.text(at, align, text, font, c)
}

impl Room {
    /// Draw the view; true when the person asks to leave it.
    pub fn ui(&mut self, ui: &mut Ui, snap: &Snapshot, settings: &Settings) -> bool {
        let p = Palette::of(ui.ctx());
        let full = ui.max_rect();
        let (_, response) = ui.allocate_exact_size(full.size(), Sense::click());
        let painter = ui.painter_at(full);
        painter.rect_filled(full, 0.0, p.paper);

        // Show the way out for a few seconds after the pointer moves.
        let pointer = ui.ctx().pointer_latest_pos();
        if pointer != self.last_pointer {
            self.last_pointer = pointer;
            self.moved = Some(Instant::now());
        }
        let awake = self
            .moved
            .is_some_and(|t| t.elapsed() < Duration::from_secs(3));
        if awake {
            ui.ctx().request_repaint_after(Duration::from_millis(500));
        } else {
            ui.ctx().set_cursor_icon(egui::CursorIcon::None);
        }

        let s = (full.width() / 1600.0)
            .min(full.height() / 1000.0)
            .max(0.35);
        let m = 56.0 * s;
        let r = full.shrink(m);

        // ----- the clock, the date and the station
        let now = Local
            .timestamp_millis_opt(snap.now_ms)
            .single()
            .unwrap_or_else(Local::now);
        let clock = put(
            &painter,
            r.left_top(),
            Align2::LEFT_TOP,
            &format::time_of(snap.now_ms),
            theme::display(84.0 * s),
            p.ink,
        );
        put(
            &painter,
            pos2(r.left(), clock.bottom() + 4.0 * s),
            Align2::LEFT_TOP,
            &format::long_day(now.date_naive()),
            theme::body(30.0 * s),
            p.ink2,
        );
        let name = if snap.demo {
            "Demo station"
        } else if settings.station_name.trim().is_empty() {
            "My station"
        } else {
            settings.station_name.trim()
        };
        let station = put(
            &painter,
            r.right_top() + vec2(0.0, 10.0 * s),
            Align2::RIGHT_TOP,
            name,
            theme::semi(34.0 * s),
            p.ink,
        );
        let fetched = snap.status.last_ok;
        let stale = fetched.is_none_or(|f| snap.now_ms - f > 5 * 60_000);
        put(
            &painter,
            pos2(r.right(), station.bottom() + 6.0 * s),
            Align2::RIGHT_TOP,
            &format!("Updated {}", format::ago(fetched, snap.now_ms)),
            theme::body(24.0 * s),
            if stale { p.warn } else { p.ink2 },
        );

        match snap.live.as_ref() {
            Some(live) => self.readings(&painter, &p, r, s, snap, live),
            None => {
                put(
                    &painter,
                    r.center(),
                    Align2::CENTER_CENTER,
                    "Waiting for the station",
                    theme::display(72.0 * s),
                    p.ink2,
                );
            }
        }

        // ----- the way out
        let mut leave = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if awake {
            let hint = put(
                &painter,
                full.right_bottom() - vec2(m, 18.0 * s),
                Align2::RIGHT_BOTTOM,
                "Esc or double-click to leave · F11 for full screen",
                theme::body(18.0 * s.max(0.7)),
                p.ink2,
            );
            let _ = hint;
        }
        if response.double_clicked() {
            leave = true;
        }
        if ui.input(|i| i.key_pressed(egui::Key::F11)) {
            let on = ui.ctx().input(|i| i.viewport().fullscreen.unwrap_or(false));
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(!on));
        }
        if leave {
            ui.ctx()
                .send_viewport_cmd(egui::ViewportCommand::Fullscreen(false));
            self.moved = None;
        }
        leave
    }

    fn readings(
        &self,
        painter: &Painter,
        p: &Palette,
        r: Rect,
        s: f32,
        snap: &Snapshot,
        live: &LiveReading,
    ) {
        let u = &live.units;

        // ----- the temperature, as big as it will go
        let mid = r.top() + r.height() * 0.43;
        let temp = put(
            painter,
            pos2(r.left() - 8.0 * s, mid),
            Align2::LEFT_CENTER,
            &num(live.temp, 1),
            theme::display(330.0 * s),
            p.ink,
        );
        put(
            painter,
            pos2(temp.right() + 10.0 * s, temp.top() + 52.0 * s),
            Align2::LEFT_TOP,
            &u.temp,
            theme::display(110.0 * s),
            p.ink2,
        );
        let side = (temp.right() + 190.0 * s).max(r.left() + r.width() * 0.56);
        let line = 70.0 * s;
        let mut y = mid - line * 1.5;
        let mut row = |label: &str, value: String, time: String, c: Color32| {
            let l = put(
                painter,
                pos2(side, y),
                Align2::LEFT_CENTER,
                label,
                theme::body(34.0 * s),
                p.ink2,
            );
            let v = put(
                painter,
                pos2(l.right().max(side + 190.0 * s) + 16.0 * s, y),
                Align2::LEFT_CENTER,
                &value,
                theme::display(58.0 * s),
                c,
            );
            if !time.is_empty() {
                put(
                    painter,
                    pos2(v.right() + 16.0 * s, v.bottom() - 8.0 * s),
                    Align2::LEFT_BOTTOM,
                    &time,
                    theme::body(30.0 * s),
                    p.ink2,
                );
            }
            y += line;
        };
        let at = |t: &Option<String>| {
            t.as_deref()
                .map(|t| format!("at {}", format::clock(t)))
                .unwrap_or_default()
        };
        let feels = live.feels_like.or(live.apparent);
        if feels.is_some() {
            row(
                "Feels like",
                format!("{}{}", num(feels, 1), u.temp),
                String::new(),
                p.ink,
            );
        }
        row(
            "High",
            format!("{}{}", num(live.temp_high, 1), u.temp),
            at(&live.temp_high_time),
            p.heat,
        );
        row(
            "Low",
            format!("{}{}", num(live.temp_low, 1), u.temp),
            at(&live.temp_low_time),
            p.cold,
        );

        // ----- four tiles along the bottom
        let tiles_top = r.bottom() - 220.0 * s;
        painter.line_segment(
            [pos2(r.left(), tiles_top), pos2(r.right(), tiles_top)],
            egui::Stroke::new(1.0, p.grid),
        );
        let w = r.width() / 4.0;
        let shown = live.shown_bearing();
        let from = match shown {
            Some((b, false)) => live
                .bearing_compass
                .clone()
                .unwrap_or_else(|| compass(b).to_string()),
            Some((b, true)) => compass(b).to_string(),
            None => String::new(),
        };
        let wind_detail = match (live.gust_recent, from.is_empty()) {
            (Some(g), false) => format!("Gusts {}, from {from}", num(Some(g), 0)),
            (Some(g), true) => format!("Gusts {}", num(Some(g), 0)),
            (None, false) => format!("From {from}"),
            (None, true) => String::new(),
        };
        let rd = format::rain_digits(&u.rain);
        let rate = live.rain_rate.unwrap_or(0.0);
        let rain_detail = if rate > 0.0 {
            format!("Raining, {} {}/h", num(Some(rate), rd), u.rain)
        } else if let Some(mth) = live.rain_month {
            format!("{} {} this month", num(Some(mth), rd), u.rain)
        } else {
            String::new()
        };
        let pd = format::press_digits(&u.press);
        let pts = snap.samples.get("press").map(Vec::as_slice).unwrap_or(&[]);
        let press_detail = match (an::three_hour_change(pts), live.press_trend) {
            (Some(c), _) => an::pressure_tendency(c * an::hpa_per_unit(&u.press)),
            (None, Some(t)) => format!("{} per hour", signed(Some(t), 1)),
            _ => live.press_trend_text.clone().unwrap_or_default(),
        };
        let hum_detail = live
            .dew_point
            .map(|d| format!("Dew point {}{}", num(Some(d), 1), u.temp))
            .unwrap_or_default();
        let tiles: [(&str, String, &str, String, Color32); 4] = [
            ("Wind", num(live.wind_avg, 0), &u.wind, wind_detail, p.wind),
            (
                "Rain today",
                num(live.rain_today, rd),
                &u.rain,
                rain_detail,
                p.rain,
            ),
            (
                "Pressure",
                num(live.pressure, pd),
                &u.press,
                press_detail,
                p.ink,
            ),
            ("Humidity", num(live.humidity, 0), "%", hum_detail, p.ink),
        ];
        for (k, (label, value, unit, detail, c)) in tiles.iter().enumerate() {
            let x = r.left() + w * k as f32;
            if k > 0 {
                painter.line_segment(
                    [
                        pos2(x - 24.0 * s, tiles_top + 24.0 * s),
                        pos2(x - 24.0 * s, r.bottom()),
                    ],
                    egui::Stroke::new(1.0, p.grid),
                );
            }
            put(
                painter,
                pos2(x, tiles_top + 22.0 * s),
                Align2::LEFT_TOP,
                label,
                theme::body(28.0 * s),
                p.ink2,
            );
            let v = put(
                painter,
                pos2(x - 3.0 * s, tiles_top + 58.0 * s),
                Align2::LEFT_TOP,
                value,
                theme::display(100.0 * s),
                *c,
            );
            put(
                painter,
                pos2(v.right() + 8.0 * s, v.bottom() - 18.0 * s),
                Align2::LEFT_BOTTOM,
                unit,
                theme::display(40.0 * s),
                p.ink2,
            );
            put(
                painter,
                pos2(x, r.bottom()),
                Align2::LEFT_BOTTOM,
                detail,
                theme::body(26.0 * s),
                p.ink2,
            );
        }
    }
}
