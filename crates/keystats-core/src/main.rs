#![windows_subsystem = "windows"]
//! Enregistreur KeyStats : hooks clavier/souris + écriture par lots. Aucune interface :
//! l'icône et le menu de la barre des tâches sont gérés par `keystats-tray`.
//! Arrêt en douceur : `keystats-tray` signale l'évènement nommé `STOP_EVENT` ; le worker écrit alors
//! les dernières données avant de s'arrêter (aucune perte).

mod hooks;
mod worker;
mod winapp;

use windows::core::HSTRING;
use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::System::Threading::{CreateEventW, GetCurrentThreadId, WaitForSingleObject, INFINITE};
use windows::Win32::UI::WindowsAndMessaging::*;

const STOP_EVENT: &str = "Local\\KeyStatsCoreStop";

fn log(msg: &str) {
    use std::io::Write;
    let p = keystats_db::default_path().with_file_name("error.log");
    if let Ok(mut f) = std::fs::OpenOptions::new().create(true).append(true).open(p) {
        let _ = writeln!(f, "[{}] {msg}", keystats_db::now_secs());
    }
}

fn main() {
    std::panic::set_hook(Box::new(|i| log(&format!("PANIC: {i}"))));
    log("démarrage");
    if !winapp::single_instance("Local\\KeyStatsCore") { return; }

    // Ouverture de la base v6 (ou création si neuve). Si une ancienne base v4/v5 est présente,
    // on n'écrit rien dessus : on ouvre l'interface pour laisser l'utilisateur choisir son layout.
    let path = keystats_db::default_path();
    let conn = match keystats_db::open_or_create(&path) {
        Ok((c, rep)) => {
            if rep.fresh { log(&format!("nouvelle base créée (v{})", rep.to)); }
            c
        }
        Err(keystats_db::Error::MigrationRequired(v)) => {
            log(&format!("base en v{v} : migration vers v{} requise, ouverture de keystats-ui", keystats_db::CURRENT));
            winapp::launch_ui();
            return;
        }
        Err(e) => {
            log(&format!("base : {e}"));
            return;
        }
    };

    let rx = match hooks::install() {
        Ok(rx) => { log("hooks installés"); rx }
        Err(e) => { log(&format!("hooks: {e}")); return; }
    };
    std::thread::Builder::new().name("writer".into()).spawn(move || worker::run(conn, rx)).unwrap();

    // Les hooks bas niveau exigent une boucle de messages sur ce thread. On crée d'abord sa file de messages,
    // puis un thread attend le signal d'arrêt et envoie WM_QUIT à ce thread.
    let main_thread = unsafe { GetCurrentThreadId() };
    unsafe {
        let mut msg = MSG::default();
        let _ = PeekMessageW(&mut msg, None, WM_USER, WM_USER, PM_NOREMOVE);
    }
    std::thread::spawn(move || unsafe {
        let Ok(h) = CreateEventW(None, false, false, &HSTRING::from(STOP_EVENT)) else { return };
        WaitForSingleObject(h, INFINITE);
        let _ = PostThreadMessageW(main_thread, WM_QUIT, WPARAM(0), LPARAM(0));
    });

    unsafe {
        let mut msg = MSG::default();
        while GetMessageW(&mut msg, None, 0, 0).as_bool() {
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
    log("arrêt demandé");
    hooks::shutdown(); // le worker flush puis s'arrête
    std::thread::sleep(std::time::Duration::from_millis(600));
}
