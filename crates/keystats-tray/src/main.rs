//! KeyStats : icône de la barre des tâches. Lance et surveille l'enregistreur, ouvre le panneau,
//! active / désactive le démarrage avec Windows. Résident, sans fenêtre.
//! L'icône a un identifiant fixe : si une ancienne version est encore en mémoire, elle est remplacée
//! (pas de doublon) ; à la sortie, l'icône est retirée.
//! `keystats-tray.exe --stop` arrête proprement l'enregistreur puis quitte (utilisé par l'installateur).
#![windows_subsystem = "windows"]
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc;
use std::time::Duration;
use tray_icon::menu::{CheckMenuItem, Menu, MenuEvent, MenuItem, PredefinedMenuItem};
use tray_icon::{Icon, MouseButton, MouseButtonState, TrayIconBuilder, TrayIconEvent};
use windows::core::HSTRING;
use windows::Win32::Foundation::{CloseHandle, GetLastError, ERROR_ALREADY_EXISTS};
use windows::Win32::System::Threading::{CreateEventW, CreateMutexW, SetEvent};
use windows::Win32::UI::WindowsAndMessaging::{DispatchMessageW, PeekMessageW, TranslateMessage, MSG, PM_REMOVE};

const NO_WINDOW: u32 = 0x0800_0000;
const DETACHED: u32 = 0x0000_0008;
/// Noms possibles de l'exécutable de l'enregistreur (à côté de ce programme) : adapter si besoin.
const COLLECTOR_NAMES: [&str; 3] = ["keystats-core.exe", "keystats-collector.exe", "keystats.exe"];
const UI_NAME: &str = "keystats-ui.exe";
const RUN_KEY: &str = r"Software\Microsoft\Windows\CurrentVersion\Run";
const RUN_NAME: &str = "KeyStats";
/// Identifiant fixe de l'icône : remplace une ancienne instance au lieu d'en créer une deuxième.
const TRAY_ID: &str = "keystats-tray";

fn single_instance() -> bool {
    unsafe {
        let h = CreateMutexW(None, true, &HSTRING::from("Local\\KeyStatsTray"));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        std::mem::forget(h);
        !already
    }
}

fn exe_dir() -> PathBuf {
    std::env::current_exe().ok().and_then(|p| p.parent().map(|d| d.to_path_buf())).unwrap_or_default()
}

fn find_collector(dir: &Path) -> Option<String> {
    COLLECTOR_NAMES.iter().find(|n| dir.join(n).exists()).map(|n| n.to_string())
}

fn is_running(exe: &str) -> bool {
    Command::new("tasklist").args(["/FI", &format!("IMAGENAME eq {exe}"), "/FO", "CSV", "/NH"])
        .creation_flags(NO_WINDOW).output()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_lowercase().contains(&exe.to_lowercase()))
        .unwrap_or(false)
}

fn start_collector(dir: &Path, name: &str) {
    let _ = Command::new(dir.join(name)).current_dir(dir).creation_flags(DETACHED).spawn();
}

/// Demande à l'enregistreur de s'arrêter proprement (il écrit ses dernières données avant de quitter).
fn signal_core_stop() {
    unsafe {
        if let Ok(h) = CreateEventW(None, false, false, &HSTRING::from("Local\\KeyStatsCoreStop")) {
            let _ = SetEvent(h);
            let _ = CloseHandle(h); // sinon le signal resterait actif et arrêterait le prochain démarrage
        }
    }
}

/// Arrêt en douceur, puis forcé au bout de 3 s si l'enregistreur ne répond pas
/// (l'enregistreur écrit toutes les 60 s : un arrêt forcé peut perdre au plus la dernière minute).
fn stop_collector(name: &str) {
    signal_core_stop();
    for _ in 0..10 {
        std::thread::sleep(Duration::from_millis(300));
        if !is_running(name) { return; }
    }
    let _ = Command::new("taskkill").args(["/IM", name, "/F"]).creation_flags(NO_WINDOW).output();
}

fn open_ui(dir: &Path) {
    let _ = Command::new(dir.join(UI_NAME)).current_dir(dir).spawn();
}

fn autostart_enabled() -> bool {
    winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER)
        .open_subkey(RUN_KEY).and_then(|k| k.get_value::<String, _>(RUN_NAME)).is_ok()
}

fn set_autostart(on: bool) {
    let hkcu = winreg::RegKey::predef(winreg::enums::HKEY_CURRENT_USER);
    if let Ok((key, _)) = hkcu.create_subkey(RUN_KEY) {
        if on {
            if let Ok(exe) = std::env::current_exe() { let _ = key.set_value(RUN_NAME, &format!("\"{}\"", exe.display())); }
        } else { let _ = key.delete_value(RUN_NAME); }
    }
}

fn main() {
    // Mode « arrêt » : pas d'icône, on arrête l'enregistreur proprement puis on quitte.
    if std::env::args().any(|a| a == "--stop") {
        if let Some(name) = find_collector(&exe_dir()) { stop_collector(&name); }
        return;
    }
    if !single_instance() { return; }
    let dir = exe_dir();
    let collector = find_collector(&dir);
    if let Some(name) = &collector { if !is_running(name) { start_collector(&dir, name); } }

    let (tx, rx) = mpsc::channel::<bool>();
    if let Some(name) = collector.clone() {
        std::thread::spawn(move || loop {
            if tx.send(is_running(&name)).is_err() { return; }
            std::thread::sleep(Duration::from_secs(5));
        });
    }

    let open = MenuItem::new("Ouvrir KeyStats", true, None);
    let status = MenuItem::new("Enregistrement : …", false, None);
    let toggle = MenuItem::new("Arrêter l'enregistrement", collector.is_some(), None);
    let auto = CheckMenuItem::new("Lancer avec Windows", true, autostart_enabled(), None);
    let quit = MenuItem::new("Quitter (l'enregistrement continue)", true, None);
    let quit_all = MenuItem::new("Quitter et arrêter l'enregistrement", true, None);
    let menu = Menu::new();
    let _ = menu.append_items(&[&open, &PredefinedMenuItem::separator(), &status, &toggle, &auto, &PredefinedMenuItem::separator(), &quit, &quit_all]);

    let rgba = include_bytes!("../assets/icon-32.rgba").to_vec();
    let icon = Icon::from_rgba(rgba, 32, 32).expect("icône invalide");
    let tray = TrayIconBuilder::new()
        .with_id(TRAY_ID)
        .with_menu(Box::new(menu))
        .with_menu_on_left_click(false)
        .with_tooltip("KeyStats")
        .with_icon(icon)
        .build()
        .expect("icône de la barre des tâches");

    let mut running = false;
    loop {
        unsafe {
            let mut msg = MSG::default();
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        }
        while let Ok(r) = rx.try_recv() {
            running = r;
            status.set_text(if running { "Enregistrement : actif" } else { "Enregistrement : arrêté" });
            toggle.set_text(if running { "Arrêter l'enregistrement" } else { "Démarrer l'enregistrement" });
        }
        while let Ok(ev) = TrayIconEvent::receiver().try_recv() {
            if let TrayIconEvent::Click { button: MouseButton::Left, button_state: MouseButtonState::Up, .. } = ev { open_ui(&dir); }
        }
        while let Ok(ev) = MenuEvent::receiver().try_recv() {
            if ev.id == *open.id() { open_ui(&dir); }
            else if ev.id == *toggle.id() {
                if let Some(name) = collector.clone() {
                    if running { let n = name.clone(); std::thread::spawn(move || stop_collector(&n)); }
                    else { start_collector(&dir, &name); }
                }
            }
            else if ev.id == *auto.id() { set_autostart(auto.is_checked()); }
            else if ev.id == *quit.id() || ev.id == *quit_all.id() {
                let _ = tray.set_visible(false);
                if ev.id == *quit_all.id() { if let Some(name) = &collector { stop_collector(name); } }
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(40));
    }
}
