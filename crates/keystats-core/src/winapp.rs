//! Petits utilitaires Win32 : instance unique, process du premier plan, noms de touches.
use windows::core::{HSTRING, PWSTR};
use windows::Win32::Foundation::*;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyNameTextW;

pub fn single_instance(name: &str) -> bool {
    unsafe {
        let h = CreateMutexW(None, true, &HSTRING::from(name));
        let already = GetLastError() == ERROR_ALREADY_EXISTS;
        std::mem::forget(h);
        !already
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
                // TODO(v0.2) : applicationframehost.exe -> programme UWP réel (EnumChildWindows).
                return name;
            }
        }
        let mut cls = [0u16; 128];
        let n = GetClassNameW(hwnd, &mut cls);
        if n > 0 { format!("(inconnu : {})", String::from_utf16_lossy(&cls[..n as usize])) } else { "(inconnu)".into() }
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
