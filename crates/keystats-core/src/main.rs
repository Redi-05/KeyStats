#![windows_subsystem = "windows"]
//! Collecteur KeyStats : icône de zone de notification + hooks + écriture par lots.
//! Un clic sur l'icône lance `keystats-ui.exe` (situé à côté de cet exécutable).

mod hooks;
mod worker;
mod winapp;
mod autostart;

use std::sync::atomic::{AtomicBool, Ordering};
use tray_icon::{menu::{Menu, MenuEvent, MenuItem}, Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::Win32::UI::WindowsAndMessaging::*;

pub static QUIT: AtomicBool = AtomicBool::new(false);

fn log(msg: &str) {
    use std::io::Write;
    let p = keystats_db::default_path().with_file_name("error.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "[{}] {msg}", keystats_db::now_secs());
    }
}

fn icon() -> Icon {
    let (w, h) = (32u32, 32u32);
    let mut px = Vec::with_capacity((w * h * 4) as usize);
    for y in 0..h { for x in 0..w {
        let edge = x < 2 || y < 2 || x >= w - 2 || y >= h - 2;
        let c = if edge { [0x00, 0xcc, 0xff, 0xff] } else { [0x2b, 0x2d, 0x31, 0xff] };
        px.extend_from_slice(&c);
    }}
    Icon::from_rgba(px, w, h).expect("icône")
}

fn launch_ui() {
    if let Ok(exe) = std::env::current_exe() {
        let ui = exe.with_file_name("keystats-ui.exe");
        let _ = std::process::Command::new(ui).spawn(); // l'UI gère elle-même l'instance unique
    }
}

fn main() {
    std::panic::set_hook(Box::new(|i| log(&format!("PANIC: {i}"))));
    log("démarrage");
    if !winapp::single_instance("Local\\KeyStatsCore") { return; }

    // Migration automatique et transparente avant toute collecte.
    let path = keystats_db::default_path();
    let conn = match keystats_db::open_and_migrate(&path) {
        Ok((c, rep)) => { if let Some(b) = rep.backup { log(&format!("migré v{}->v{}, sauvegarde {}", rep.from, rep.to, b.display())); } c }
        Err(e) => { log(&format!("base : {e}")); return; }
    };

    let rx = match hooks::install() {
        Ok(rx) => { log("hooks installés"); rx }
        Err(e) => { log(&format!("hooks: {e}")); return; }
    };
    std::thread::Builder::new().name("writer".into()).spawn(move || worker::run(conn, rx)).unwrap();

    let menu = Menu::new();
    let open = MenuItem::new("Ouvrir", true, None);
    let auto = tray_icon::menu::CheckMenuItem::new("Lancer au démarrage de Windows", true, autostart::is_enabled(), None);
    let quit = MenuItem::new("Quitter", true, None);
    let _ = menu.append_items(&[&open, &auto, &quit]);
    let (open_id, auto_id, quit_id) = (open.id().clone(), auto.id().clone(), quit.id().clone());
    let _tray = TrayIconBuilder::new().with_icon(icon()).with_tooltip("KeyStats").with_menu(Box::new(menu))
        .with_menu_on_left_click(false).build().expect("tray");

    TrayIconEvent::set_event_handler(Some(|e: TrayIconEvent| {
        if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = e { launch_ui(); }
    }));
    MenuEvent::set_event_handler(Some(move |e: MenuEvent| {
        if e.id == open_id { launch_ui(); }
        else if e.id == auto_id { autostart::set(!autostart::is_enabled()); }
        else if e.id == quit_id { QUIT.store(true, Ordering::SeqCst); unsafe { PostQuitMessage(0) }; }
    }));

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    hooks::shutdown(); // le worker flush puis s'arrête
    std::thread::sleep(std::time::Duration::from_millis(600));
}
