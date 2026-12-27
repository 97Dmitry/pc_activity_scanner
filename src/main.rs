#![cfg_attr(target_os = "windows", windows_subsystem = "windows")]

mod alerts;
mod app;
#[cfg(any(target_os = "windows", test))]
mod autostart;
mod collector;
#[cfg(any(target_os = "linux", test))]
mod command;
mod connections;
mod cpu;
mod desktop_notifications;
mod disk;
mod export;
#[cfg(any(target_os = "linux", test))]
mod gpu;
mod history;
mod history_export;
mod icon;
mod metrics;
mod model;
mod network;
#[cfg(target_os = "linux")]
mod nvidia;
#[cfg(target_os = "windows")]
mod pdh;
mod process_details;
mod settings;
mod thermal;
mod tray;
mod ui;
#[cfg(any(target_os = "windows", test))]
mod windows_gpu;
#[cfg(any(target_os = "windows", test))]
mod windows_processes;

use eframe::egui;
use std::sync::Arc;

fn main() -> eframe::Result {
    #[cfg(target_os = "windows")]
    if network::run_windows_helper_if_requested() {
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    if std::env::args_os().nth(1).as_deref()
        == Some(std::ffi::OsStr::new("--windows-network-smoke-test"))
    {
        match network::run_windows_network_smoke_test() {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("Windows network smoke test failed: {error}");
                std::process::exit(1);
            }
        }
    }

    #[cfg(target_os = "linux")]
    if std::env::args_os().nth(1).as_deref() == Some(std::ffi::OsStr::new("--nethogs-helper")) {
        std::process::exit(network::run_nethogs_helper());
    }

    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("PC Activity Scanner")
            .with_inner_size(egui::vec2(1440.0, 900.0))
            .with_min_inner_size(egui::vec2(960.0, 600.0))
            .with_icon(Arc::new(icon::window())),
        ..Default::default()
    };
    eframe::run_native(
        "PC Activity Scanner",
        options,
        Box::new(|cc| Ok(Box::new(app::ActivityApp::new(cc)))),
    )
}
