//! Thread d'agrégation : résout le logiciel et la touche selon le layout actif,
//! calcule durées/intervalles, écrit toutes les 60 s.
use crate::hooks::{MouseKind, Raw};
use crate::winapp;
use keystats_db::keys::{char_key_id, char_label, fixed_name, is_fixed_key, physical_key_id};
use keystats_db::write::{self, Batch, KeyAgg};
use keystats_db::{BUCKET_SECS, GRID_H, GRID_W};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const FLUSH_EVERY: Duration = Duration::from_secs(60);
const MAX_PRESS_MS: i64 = 30_000;   // au-delà : touche bloquée / hook raté, on ignore la durée
const MAX_GAP_MS: i64 = 300_000;    // intervalle entre 2 pressions de la même touche : plafonné à 5 min

/// Résout l'identifiant v6 et le nom propre d'une touche :
/// - Touches fixes : identifiant physique/VK habituel.
/// - Touches du bloc principal : caractère de base sous le layout actif (`CHAR_KEY_BASE + char`).
fn resolve_key(vk: u32, scan: u32, ext: bool, hkl: isize) -> (i64, Option<String>) {
    let phys = physical_key_id(vk, scan, ext);
    if is_fixed_key(vk, scan, ext) {
        return (phys, fixed_name(phys).map(String::from));
    }
    if let Some(c) = winapp::resolve_char(vk, scan, hkl) {
        return (char_key_id(c), Some(char_label(c)));
    }
    (phys, fixed_name(phys).map(String::from))
}

fn modifier_label(id: i64) -> Option<&'static str> {
    match id {
        0x1D | 0x11D => Some("Ctrl"),
        0x38 => Some("Alt"),
        0x138 => Some("AltGr"),
        0x15B | 0x15C => Some("Win"),
        0x2A | 0x36 => Some("Maj"),
        _ => None,
    }
}

struct AppCache { map: HashMap<isize, (String, Instant)>, ids: HashMap<String, i64> }
impl AppCache {
    fn id(&mut self, c: &Connection, hwnd: isize) -> i64 {
        let fresh = self.map.get(&hwnd).map(|(_, t)| t.elapsed() < Duration::from_secs(2)).unwrap_or(false);
        if !fresh { self.map.insert(hwnd, (winapp::app_name(hwnd), Instant::now())); }
        let name = self.map[&hwnd].0.clone();
        if let Some(i) = self.ids.get(&name) { return *i; }
        let i = write::app_id(c, &name).unwrap_or(0);
        self.ids.insert(name, i);
        i
    }
}

pub fn run(mut conn: Connection, rx: Receiver<Raw>) {
    let mut batch = Batch::default();
    let mut apps = AppCache { map: HashMap::new(), ids: HashMap::new() };
    let mut known_keys: HashSet<i64> = HashSet::new();
    let mut key_names: HashMap<i64, String> = HashMap::new();
    // Suivi par touche physique `phys` -> (id résolu, ts_ms, bucket t, app) :
    // reste cohérent même si l'utilisateur change de layout pendant qu'une touche est maintenue.
    let mut down: HashMap<i64, (i64, i64, i64, i64)> = HashMap::new();
    let mut last_press: HashMap<i64, i64> = HashMap::new();
    let mut mdown: HashMap<&'static str, (i64, i64, i64)> = HashMap::new(); // btn -> (ts_ms, t, app)
    let mut mods: HashSet<i64> = HashSet::new();
    let mut wheel_acc: HashMap<&'static str, i32> = HashMap::new();
    let mut last_flush = Instant::now();

    loop {
        let wait = FLUSH_EVERY.saturating_sub(last_flush.elapsed());
        match rx.recv_timeout(wait) {
            Ok(Raw::Stop) | Err(RecvTimeoutError::Disconnected) => {
                let _ = write::flush(&mut conn, &mut batch);
                let _ = conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
                return;
            }
            Err(RecvTimeoutError::Timeout) => {}
            Ok(Raw::Key { down: is_down, vk, scan, ext, hkl, ts_ms, hwnd }) => {
                if scan == 0x21D { continue; } // « Ctrl fantôme » d'AltGr
                let phys = physical_key_id(vk, scan, ext);
                let t = ts_ms / 1000 / BUCKET_SECS;
                if is_down {
                    if down.contains_key(&phys) { continue; } // répétition automatique
                    let (id, resolved_name) = resolve_key(vk, scan, ext, hkl);
                    let app = apps.id(&conn, hwnd);
                    if known_keys.insert(id) {
                        let name = resolved_name
                            .or_else(|| winapp::key_name(scan, ext))
                            .unwrap_or_else(|| format!("Touche inconnue (vk 0x{vk:02X}, sc 0x{scan:02X})"));
                        let _ = write::register_key(&conn, id, &name, vk as i64, scan as i64, ext as i64);
                        let stored = conn
                            .query_row("SELECT name FROM keys WHERE id=?", [id], |r| r.get::<_, String>(0))
                            .unwrap_or(name);
                        key_names.insert(id, stored);
                    }
                    let a: &mut KeyAgg = batch.keys.entry((t, app, id)).or_default();
                    a.n += 1;
                    if let Some(prev) = last_press.insert(id, ts_ms) {
                        let g = ts_ms - prev;
                        if (0..=MAX_GAP_MS).contains(&g) {
                            a.g_n += 1; a.g_sum += g;
                            a.g_min = Some(a.g_min.map_or(g, |m| m.min(g)));
                        }
                    }
                    if let Some(_label) = modifier_label(id) {
                        mods.insert(id);
                    } else if !mods.iter().all(|m| matches!(modifier_label(*m), Some("Maj"))) {
                        let name = key_names.get(&id).cloned().unwrap_or_else(|| {
                            conn.query_row("SELECT name FROM keys WHERE id=?", [id], |r| r.get::<_, String>(0))
                                .unwrap_or_default()
                        });
                        let mut parts: Vec<&str> = Vec::new();
                        for l in ["Ctrl", "Alt", "AltGr", "Win", "Maj"] {
                            if mods.iter().any(|m| modifier_label(*m) == Some(l)) { parts.push(l); }
                        }
                        let combo = format!("{}+{}", parts.join("+"), name);
                        *batch.combos.entry((t, app, combo)).or_default() += 1;
                    }
                    down.insert(phys, (id, ts_ms, t, app));
                } else {
                    mods.remove(&phys);
                    if let Some((id, t0, tb, app)) = down.remove(&phys) {
                        let d = ts_ms - t0;
                        if (0..=MAX_PRESS_MS).contains(&d) {
                            let a = batch.keys.entry((tb, app, id)).or_default(); // n reste inchangé
                            a.p_n += 1; a.p_sum += d;
                            a.p_min = Some(a.p_min.map_or(d, |m| m.min(d)));
                            a.p_max = Some(a.p_max.map_or(d, |m| m.max(d)));
                        }
                    }
                }
            }
            Ok(Raw::Mouse { kind, x, y, ts_ms, hwnd }) => {
                let t = ts_ms / 1000 / BUCKET_SECS;
                match kind {
                    MouseKind::Down(b) => {
                        let app = apps.id(&conn, hwnd);
                        batch.mouse.entry((t, app, b)).or_default().0 += 1;
                        if matches!(b, "L" | "R" | "M") {
                            let (vx, vy, vw, vh) = winapp::virtual_screen();
                            let cx = (((x - vx) as i64 * GRID_W) / vw as i64).clamp(0, GRID_W - 1);
                            let cy = (((y - vy) as i64 * GRID_H) / vh as i64).clamp(0, GRID_H - 1);
                            *batch.clicks.entry((t, app, b, cy * GRID_W + cx)).or_default() += 1;
                        }
                        mdown.insert(b, (ts_ms, t, app));
                    }
                    MouseKind::Up(b) => {
                        if let Some((t0, tb, app)) = mdown.remove(b) {
                            let d = ts_ms - t0;
                            if (0..=MAX_PRESS_MS).contains(&d) {
                                let e = batch.mouse.entry((tb, app, b)).or_default();
                                e.1 += 1; e.2 += d;
                            }
                        }
                    }
                    MouseKind::Wheel(axis, delta) => {
                        let acc = wheel_acc.entry(axis).or_insert(0);
                        *acc += delta;
                        while acc.abs() >= 120 {
                            let code = match (axis, *acc > 0) { ("V", true) => "WU", ("V", false) => "WD", (_, true) => "WR", _ => "WL" };
                            *acc -= 120 * acc.signum();
                            let app = apps.id(&conn, hwnd);
                            batch.mouse.entry((t, app, code)).or_default().0 += 1;
                        }
                    }
                }
            }
        }
        if last_flush.elapsed() >= FLUSH_EVERY {
            let n = batch.keys.len();
            match write::flush(&mut conn, &mut batch) {
                Ok(()) => crate::log(&format!("flush ok ({n} lignes touches)")),
                Err(e) => crate::log(&format!("flush: {e}")),
            }
            let _ = conn.execute_batch("PRAGMA wal_checkpoint(PASSIVE);");
            last_flush = Instant::now();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::mpsc::channel;
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetKeyboardLayoutList, MapVirtualKeyExW, HKL, MAPVK_VSC_TO_VK_EX};

    fn find_hkl(scan10_vk: u32) -> Option<isize> {
        unsafe {
            let n = GetKeyboardLayoutList(None);
            let mut list = vec![HKL::default(); n.max(0) as usize];
            if list.is_empty() { return None; }
            let got = GetKeyboardLayoutList(Some(&mut list));
            list.truncate(got.max(0) as usize);
            list.into_iter()
                .find(|&h| !h.0.is_null() && MapVirtualKeyExW(0x10, MAPVK_VSC_TO_VK_EX, h) == scan10_vk)
                .map(|h| h.0 as isize)
        }
    }

    #[test]
    fn resolves_keys_by_active_layout_and_tracks_hold_across_switch() {
        let Some(hkl_us) = find_hkl(0x51) else { return }; // 0x10 -> Q
        let Some(hkl_fr) = find_hkl(0x41) else { return }; // 0x10 -> A

        // A en QWERTY (scan 0x1E) == A en AZERTY (scan 0x10)
        let (a_us, a_us_name) = resolve_key(0x41, 0x1E, false, hkl_us);
        let (a_fr, a_fr_name) = resolve_key(0x41, 0x10, false, hkl_fr);
        assert_eq!(a_us, char_key_id('a'));
        assert_eq!(a_fr, char_key_id('a'));
        assert_eq!(a_us_name.as_deref(), Some("A"));
        assert_eq!(a_fr_name.as_deref(), Some("A"));

        // Q en AZERTY (scan 0x1E) != A en QWERTY (scan 0x1E)
        let (q_fr, _) = resolve_key(0x51, 0x1E, false, hkl_fr);
        assert_eq!(q_fr, char_key_id('q'));
        assert_ne!(q_fr, a_us);

        // Rangée supérieure : 0x03 donne '2' en QWERTY et 'é' en AZERTY
        assert_eq!(resolve_key(0x32, 0x03, false, hkl_us).0, char_key_id('2'));
        assert_eq!(resolve_key(0x32, 0x03, false, hkl_fr).0, char_key_id('é'));

        // Touche morte '^' en AZERTY (scan 0x1A) ne perturbe pas 'e'
        assert_eq!(resolve_key(0xDD, 0x1A, false, hkl_fr).0, char_key_id('^'));
        assert_eq!(resolve_key(0x45, 0x12, false, hkl_fr).0, char_key_id('e'));

        // Touches fixes (Espace, Pavé numérique 1, Flèche haut) restent sur leurs IDs fixes
        assert_eq!(resolve_key(0x20, 0x39, false, hkl_fr).0, 0x039);
        assert_eq!(resolve_key(0x61, 0x4F, false, hkl_fr).0, 0x04F);
        assert_eq!(resolve_key(0x26, 0x48, true, hkl_fr).0, 0x148);

        // Test complet du worker : 1 appui A en QWERTY + 1 appui A en AZERTY (avec changement de layout en cours d'appui)
        let dir = std::env::temp_dir().join(format!("keystats-core-test-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let db = dir.join("stats.db");
        let (conn, _) = keystats_db::open_or_create(&db).unwrap();
        let (tx, rx) = channel();
        let handle = std::thread::spawn(move || run(conn, rx));

        // Appui A en QWERTY (100 ms)
        tx.send(Raw::Key { down: true, vk: 0x41, scan: 0x1E, ext: false, hkl: hkl_us, ts_ms: 1_000_000, hwnd: 0 }).unwrap();
        tx.send(Raw::Key { down: false, vk: 0x41, scan: 0x1E, ext: false, hkl: hkl_us, ts_ms: 1_000_100, hwnd: 0 }).unwrap();
        // Appui A en AZERTY (150 ms) avec relâchement alors que le layout a déjà basculé en US (vk devient Q)
        tx.send(Raw::Key { down: true, vk: 0x41, scan: 0x10, ext: false, hkl: hkl_fr, ts_ms: 1_000_500, hwnd: 0 }).unwrap();
        tx.send(Raw::Key { down: false, vk: 0x51, scan: 0x10, ext: false, hkl: hkl_us, ts_ms: 1_000_650, hwnd: 0 }).unwrap();
        tx.send(Raw::Stop).unwrap();
        handle.join().unwrap();

        let ro = keystats_db::open_readonly(&db).unwrap();
        let (n, p_n, p_sum): (i64, i64, i64) = ro
            .query_row("SELECT n, p_n, p_sum FROM key_b WHERE key=?", [char_key_id('a')], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))
            .unwrap();
        assert_eq!((n, p_n, p_sum), (2, 2, 250));
        let q_count: i64 = ro
            .query_row("SELECT COALESCE(SUM(n),0) FROM key_b WHERE key=?", [char_key_id('q')], |r| r.get(0))
            .unwrap();
        assert_eq!(q_count, 0);
        drop(ro);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
