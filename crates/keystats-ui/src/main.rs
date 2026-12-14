#![windows_subsystem = "windows"]
mod app;
mod data;
mod icons;
mod keyboard;
mod keydata;
mod migration;
mod mouse;
mod settings;
mod theme;
mod timectl;
mod ui_extra;
mod widgets;

use eframe::egui::{self, Color32, Id, Margin};
use keystats_db::DbStatus;
use migration::{MigAction, MigrationScreen};
use std::path::PathBuf;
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

enum RootApp {
    Migration(MigrationScreen),
    Dashboard(app::App),
    Error(String),
}

impl RootApp {
    fn new(ctx: egui::Context, path: PathBuf) -> Self {
        theme::apply(&ctx);
        match keystats_db::inspect(&path) {
            Ok(DbStatus::Current) => Self::Dashboard(app::App::new(ctx, path)),
            Ok(DbStatus::Fresh) => match keystats_db::open_or_create(&path) {
                Ok(_) => Self::Dashboard(app::App::new(ctx, path)),
                Err(e) => Self::Error(e.to_string()),
            },
            Ok(DbStatus::NeedsLayoutMigration { from }) => Self::Migration(MigrationScreen::new(path, from)),
            Ok(DbStatus::Unsupported(msg)) => Self::Error(msg),
            Err(e) => Self::Error(e.to_string()),
        }
    }
}

impl eframe::App for RootApp {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) {
        let mut next: Option<PathBuf> = None;
        match self {
            RootApp::Dashboard(a) => a.update_inner(ctx),
            RootApp::Migration(m) => {
                if let MigAction::OpenDashboard(path) = m.ui(ctx) {
                    next = Some(path);
                }
            }
            RootApp::Error(msg) => {
                egui::CentralPanel::default()
                    .frame(egui::Frame::none().fill(theme::BG0).inner_margin(Margin::same(32.0)))
                    .show(ctx, |ui| {
                        ui.label(egui::RichText::new("Base inaccessible").size(20.0).color(Color32::LIGHT_RED));
                        ui.add_space(8.0);
                        ui.label(egui::RichText::new(msg.as_str()).size(13.0).color(theme::TEXT));
                        ui.add_space(16.0);
                        if widgets::flat_button(ui, Id::new("err_quit"), "Quitter") {
                            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
                        }
                    });
            }
        }
        if let Some(path) = next {
            *self = RootApp::Dashboard(app::App::new(ctx.clone(), path));
        }
    }
}

fn main() -> eframe::Result<()> {
    let mut path = keystats_db::default_path();
    let args: Vec<String> = std::env::args().collect();
    let custom_db = args.iter().position(|a| a == "--db").and_then(|i| args.get(i + 1)).cloned();
    if let Some(p) = &custom_db {
        path = p.into();
    } else if !single_instance() {
        signal_existing();
        return Ok(());
    }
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
        if custom_db.is_none() {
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
        }
        Ok(Box::new(RootApp::new(cc.egui_ctx.clone(), path)))
    }))
}
