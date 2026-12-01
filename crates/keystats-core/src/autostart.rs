//! Démarrage avec Windows : clé HKCU\...\Run (aucun droit administrateur).
use std::os::windows::process::CommandExt;
use std::process::Command;

const RUN_KEY: &str = r"HKCU\Software\Microsoft\Windows\CurrentVersion\Run";
const NO_WINDOW: u32 = 0x0800_0000;

pub fn is_enabled() -> bool {
    Command::new("reg").args(["query", RUN_KEY, "/v", "KeyStats"]).creation_flags(NO_WINDOW)
        .output().map(|o| o.status.success()).unwrap_or(false)
}

pub fn set(enabled: bool) {
    let mut c = Command::new("reg");
    if enabled {
        let Ok(exe) = std::env::current_exe() else { return };
        c.args(["add", RUN_KEY, "/v", "KeyStats", "/t", "REG_SZ", "/d"]).arg(format!("\"{}\"", exe.display())).arg("/f");
    } else {
        c.args(["delete", RUN_KEY, "/v", "KeyStats", "/f"]);
    }
    let _ = c.creation_flags(NO_WINDOW).output();
}
