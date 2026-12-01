#![windows_subsystem = "windows"]
mod app;
mod data;
mod icons;
mod keyboard;
mod keydata;
mod settings;
mod theme;
mod timectl;
mod ui_extra;
mod widgets;
mod mouse;

use eframe::egui;
use windows::core::HSTRING;
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent, WaitForSingleObject, INFINITE};

const SHOW_EVENT: &str = "Local\\KeyStatsUiShow";

fn single_instance() -> bool {
    unsafe {
        let h = CreateMutexW(None, true, &HSTRING::from("Local\\KeyStatsUi"));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        std::mem::forget(h);
        !already
    }
}

/// Une 2e instance (ex. « Ouvrir » depuis l'icône de la barre des tâches) réveille la première au lieu de s'ouvrir.
fn signal_existing() {
    unsafe {
        if let Ok(h) = CreateEventW(None, false, false, &HSTRING::from(SHOW_EVENT)) { let _ = SetEvent(h); }
    }
}

fn window_icon() -> egui::IconData {
    egui::IconData { rgba: include_bytes!("../assets/icon-256.rgba").to_vec(), width: 256, height: 256 }
}

fn main() -> eframe::Result<()> {
    if !single_instance() { signal_existing(); return Ok(()); }
    let mut path = keystats_db::default_path();
    let args: Vec<String> = std::env::args().collect();
    if let Some(i) = args.iter().position(|a| a == "--db") { if let Some(p) = args.get(i + 1) { path = p.into(); } }
    let opts = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_title("KeyStats")
            .with_icon(window_icon())
            .with_inner_size([1400.0, 820.0])
            .with_min_inner_size([1000.0, 620.0]),
        ..Default::default()
    };
    eframe::run_native("KeyStats", opts, Box::new(move |cc| {
        egui_extras::install_image_loaders(&cc.egui_ctx);
        let ctx = cc.egui_ctx.clone();
        std::thread::spawn(move || unsafe {
            let Ok(h) = CreateEventW(None, false, false, &HSTRING::from(SHOW_EVENT)) else { return };
            loop {
                WaitForSingleObject(h, INFINITE);
                ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(false));
                ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
                ctx.request_repaint();
            }
        });
        Ok(Box::new(app::App::new(cc, path)))
    }))
}
