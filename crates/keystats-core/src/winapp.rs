//! Petits utilitaires Win32 : instance unique, process du premier plan, résolution de touches selon le layout.
use std::os::windows::process::CommandExt;
use std::process::Command;
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyNameTextW, GetKeyboardLayout, MapVirtualKeyExW, ToUnicodeEx, HKL, MAPVK_VK_TO_CHAR,
    MAPVK_VSC_TO_VK_EX,
};
use windows::Win32::UI::WindowsAndMessaging::*;

const DETACHED: u32 = 0x0000_0008;

pub fn single_instance(name: &str) -> bool {
    unsafe {
        let h = CreateMutexW(None, true, &HSTRING::from(name));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        std::mem::forget(h);
        !already
    }
}

/// Ouvre `keystats-ui.exe` placé à côté de l'enregistreur (utilisé quand une migration requiert l'utilisateur).
pub fn launch_ui() {
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            let ui = dir.join("keystats-ui.exe");
            if ui.exists() {
                let _ = Command::new(ui).current_dir(dir).creation_flags(DETACHED).spawn();
            }
        }
    }
}

/// Nom du programme (minuscules) ou étiquette spéciale, comme dans l'ancien format.
pub fn app_name(hwnd: isize) -> String {
    unsafe {
        if hwnd == 0 { return "(aucune fenêtre active)".into(); }
        let hwnd = HWND(hwnd as *mut _);
        let mut pid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut pid));
        if let Ok(h) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) {
            let mut buf = [0u16; 520];
            let mut len = buf.len() as u32;
            let ok = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, PWSTR(buf.as_mut_ptr()), &mut len).is_ok();
            let _ = CloseHandle(h);
            if ok {
                let full = String::from_utf16_lossy(&buf[..len as usize]);
                let name = full.rsplit('\\').next().unwrap_or(&full).to_lowercase();
                return name;
            }
        }
        let mut cls = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut cls);
        if n > 0 { format!("(inconnu : {})", String::from_utf16_lossy(&cls[..n as usize])) } else { "(inconnu)".into() }
    }
}

/// Résout le caractère de base (sans Maj/Ctrl/Alt/Verr Maj) d'une touche dans la disposition `hkl_raw`.
/// Utilise `MapVirtualKeyExW(MAPVK_VK_TO_CHAR)` en priorité (lecture de table purement statique,
/// n'altère et ne dépend jamais de l'état des touches mortes), puis `ToUnicodeEx(..., 0x4, hkl)` en repli.
pub fn resolve_char(vk: u32, scan: u32, hkl_raw: isize) -> Option<char> {
    unsafe {
        let hkl = if hkl_raw != 0 { HKL(hkl_raw as *mut _) } else { GetKeyboardLayout(0) };
        let lookup = |v: u32| -> Option<char> {
            if v == 0 { return None; }
            let mapped = MapVirtualKeyExW(v, MAPVK_VK_TO_CHAR, hkl) & 0xFFFF;
            if mapped != 0 {
                if let Some(c) = char::from_u32(mapped) {
                    if !c.is_control() && c != ' ' { return Some(c); }
                }
            }
            let ks = [0u8; 256];
            let mut buf = [0u16; 8];
            let rc = ToUnicodeEx(v, scan, &ks, &mut buf, 0x4, hkl);
            if rc != 0 {
                let n = if rc < 0 { 1 } else { (rc as usize).min(buf.len()) };
                if let Some(Ok(c)) = char::decode_utf16(buf[..n].iter().copied()).next() {
                    if !c.is_control() && c != ' ' { return Some(c); }
                }
            }
            None
        };
        if let Some(c) = lookup(vk) { return Some(c); }
        let vk2 = MapVirtualKeyExW(scan, MAPVK_VSC_TO_VK_EX, hkl);
        if vk2 != 0 && vk2 != vk {
            return lookup(vk2);
        }
        None
    }
}

pub fn key_name(scan: u32, ext: bool) -> Option<String> {
    unsafe {
        let lparam = ((scan << 16) | if ext { 1 << 24 } else { 0 }) as i32;
        let mut buf = [0u16; 64];
        let n = GetKeyNameTextW(lparam, &mut buf);
        if n > 0 { Some(String::from_utf16_lossy(&buf[..n as usize])) } else { None }
    }
}

pub fn virtual_screen() -> (i32, i32, i32, i32) {
    unsafe {
        (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN),
         GetSystemMetrics(SM_CXVIRTUALSCREEN).max(1), GetSystemMetrics(SM_CYVIRTUALSCREEN).max(1))
    }
}
