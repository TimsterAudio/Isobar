//! Isobar: a desktop companion for Cumulus MX weather stations.
//!
//! Run `isobar` to use your station (set it up in Settings), or
//! `isobar --demo` to look around with a synthetic one.

// No console window on Windows.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod alerts;
mod app;
mod autostart;
mod chart;
mod dial;
mod format;
mod keychain;
mod pdf;
mod picture;
mod settings;
mod theme;
mod tray;
mod ui;
mod views;
mod window;
mod worker;

use eframe::egui;
use isobar_core::Store;

use settings::{Paths, Settings};

fn main() -> eframe::Result {
    let demo = std::env::args().any(|a| a == "--demo");
    // Started with the computer: give it time to settle first.
    let delayed = autostart::delay_arg();
    if let Some(wait) = delayed.filter(|w| *w > 0) {
        std::thread::sleep(std::time::Duration::from_secs(wait.into()));
    }
    // Opened by hand while that start waited: this one steps aside.
    let _running = if demo { None } else { autostart::running() };
    if !demo && _running.is_none() && delayed.is_some() {
        return Ok(());
    }
    if !demo {
        autostart::refresh();
    }
    let (settings, paths, store) = if demo {
        let s = Settings {
            station_name: "Demo station".into(),
            latitude: Some(isobar_core::demo::LATITUDE),
            longitude: Some(isobar_core::demo::LONGITUDE),
            place: Some("Sydney, New South Wales, Australia".into()),
            tanks: Some(isobar_core::demo::tanks()),
            ..Default::default()
        };
        (s, None, None)
    } else {
        let paths = Paths::locate();
        // A move of Isobar's files to another folder finishes here, before
        // the history opens. If it can't, it tries again next time, and
        // Settings says so.
        if let Some(problem) = paths.finish_move() {
            eprintln!("{problem}");
        }
        let (settings, problem) = Settings::load_from(&paths);
        if let Some(p) = &problem {
            eprintln!("{p}");
        }
        settings::set_shared_problem(problem);
        if let Some(dir) = paths.database.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        let store = match Store::open(&paths.database) {
            Ok(s) => s,
            Err(e) => {
                eprintln!(
                    "Isobar couldn't open its database at {}: {e}",
                    paths.database.display()
                );
                Store::open_in_memory().expect("an in-memory database always opens")
            }
        };
        (settings, Some(paths), Some(store))
    };

    let icon = eframe::icon_data::from_png_bytes(include_bytes!("../assets/icons/icon.png")).ok();
    let mut viewport = egui::ViewportBuilder::default()
        .with_title("Isobar")
        .with_app_id("isobar")
        .with_inner_size(window::USUAL)
        .with_min_inner_size([900.0, 600.0]);
    let place = window::load().filter(|_| settings.remember_window);
    if let Some(place) = &place {
        viewport = window::apply(viewport, place);
    }
    if let Some(icon) = icon {
        viewport = viewport.with_icon(icon);
    }
    eframe::run_native(
        "Isobar",
        eframe::NativeOptions {
            viewport,
            ..Default::default()
        },
        Box::new(move |cc| {
            let handle = worker::spawn(cc.egui_ctx.clone(), settings.clone(), store);
            Ok(Box::new(app::IsobarApp::new(cc, settings, paths, handle)))
        }),
    )
}
