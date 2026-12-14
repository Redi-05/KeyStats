//! Hooks bas niveau. Le callback ne fait QUE pousser un message dans un canal (jamais de I/O).
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::OnceLock;
use windows::Win32::Foundation::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::GetKeyboardLayout;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Debug, Clone)]
pub enum Raw {
    Key { down: bool, vk: u32, scan: u32, ext: bool, hkl: isize, ts_ms: i64, hwnd: isize },
    Mouse { kind: MouseKind, x: i32, y: i32, ts_ms: i64, hwnd: isize },
    Stop,
}
#[derive(Debug, Clone, Copy)]
pub enum MouseKind { Down(&'static str), Up(&'static str), Wheel(&'static str, i32) }

static TX: OnceLock<Sender<Raw>> = OnceLock::new();
static HOOKS: OnceLock<(isize, isize)> = OnceLock::new();

fn now_ms() -> i64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(0)
}

/// Récupère la disposition clavier active (HKL) du thread qui reçoit réellement la frappe
/// (gère aussi les fenêtres UWP / WinUI via `GetGUIThreadInfo`).
unsafe fn foreground_hkl(fg: HWND) -> isize {
    let mut gti = GUITHREADINFO { cbSize: std::mem::size_of::<GUITHREADINFO>() as u32, ..Default::default() };
    if GetGUIThreadInfo(0, &mut gti).is_ok() {
        for h in [gti.hwndFocus, gti.hwndActive] {
            if !h.0.is_null() {
                let tid = GetWindowThreadProcessId(h, None);
                if tid != 0 {
                    let hkl = GetKeyboardLayout(tid);
                    if !hkl.0.is_null() {
                        return hkl.0 as isize;
                    }
                }
            }
        }
    }
    if !fg.0.is_null() {
        let tid = GetWindowThreadProcessId(fg, None);
        if tid != 0 {
            let hkl = GetKeyboardLayout(tid);
            if !hkl.0.is_null() {
                return hkl.0 as isize;
            }
        }
    }
    GetKeyboardLayout(0).0 as isize
}

unsafe extern "system" fn kb_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let k = &*(lp.0 as *const KBDLLHOOKSTRUCT);
        let injected = k.flags.0 & 0x10 != 0;
        if !injected {
            let down = matches!(wp.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
            if let Some(tx) = TX.get() {
                let fg = GetForegroundWindow();
                let hkl = foreground_hkl(fg);
                let _ = tx.send(Raw::Key {
                    down,
                    vk: k.vkCode,
                    scan: k.scanCode,
                    ext: k.flags.0 & 1 != 0,
                    hkl,
                    ts_ms: now_ms(),
                    hwnd: fg.0 as isize,
                });
            }
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

unsafe extern "system" fn ms_proc(code: i32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let m = &*(lp.0 as *const MSLLHOOKSTRUCT);
        let hi = ((m.mouseData >> 16) & 0xffff) as u16;
        let kind = match wp.0 as u32 {
            WM_LBUTTONDOWN => Some(MouseKind::Down("L")), WM_LBUTTONUP => Some(MouseKind::Up("L")),
            WM_RBUTTONDOWN => Some(MouseKind::Down("R")), WM_RBUTTONUP => Some(MouseKind::Up("R")),
            WM_MBUTTONDOWN => Some(MouseKind::Down("M")), WM_MBUTTONUP => Some(MouseKind::Up("M")),
            WM_XBUTTONDOWN => Some(MouseKind::Down(if hi == 1 { "X1" } else { "X2" })),
            WM_XBUTTONUP => Some(MouseKind::Up(if hi == 1 { "X1" } else { "X2" })),
            WM_MOUSEWHEEL => Some(MouseKind::Wheel("V", (hi as i16) as i32)),
            WM_MOUSEHWHEEL => Some(MouseKind::Wheel("H", (hi as i16) as i32)),
            _ => None, // les déplacements ne sont jamais enregistrés
        };
        if let (Some(kind), true, Some(tx)) = (kind, m.flags & 1 == 0, TX.get()) {
            let _ = tx.send(Raw::Mouse { kind, x: m.pt.x, y: m.pt.y, ts_ms: now_ms(), hwnd: GetForegroundWindow().0 as isize });
        }
    }
    CallNextHookEx(None, code, wp, lp)
}

pub fn install() -> Result<Receiver<Raw>, String> {
    let (tx, rx) = channel();
    TX.set(tx).map_err(|_| "déjà installé")?;
    unsafe {
        let hm: HINSTANCE = GetModuleHandleW(None).map_err(|e| e.to_string())?.into();
        let k = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_proc), hm, 0).map_err(|e| e.to_string())?;
        let m = SetWindowsHookExW(WH_MOUSE_LL, Some(ms_proc), hm, 0).map_err(|e| e.to_string())?;
        let _ = HOOKS.set((k.0 as isize, m.0 as isize));
    }
    Ok(rx)
}

pub fn shutdown() {
    unsafe {
        if let Some((k, m)) = HOOKS.get() {
            let _ = UnhookWindowsHookEx(HHOOK(*k as *mut _));
            let _ = UnhookWindowsHookEx(HHOOK(*m as *mut _));
        }
    }
    if let Some(tx) = TX.get() { let _ = tx.send(Raw::Stop); }
}
