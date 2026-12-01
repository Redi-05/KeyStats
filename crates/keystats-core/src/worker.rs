//! Thread d'agrégation : résout le logiciel, calcule durées/intervalles, écrit toutes les 60 s.
use crate::hooks::{MouseKind, Raw};
use crate::winapp;
use keystats_db::write::{self, Batch, KeyAgg};
use keystats_db::{BUCKET_SECS, GRID_H, GRID_W};
use rusqlite::Connection;
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, RecvTimeoutError};
use std::time::{Duration, Instant};

const FLUSH_EVERY: Duration = Duration::from_secs(60);
const MAX_PRESS_MS: i64 = 30_000;   // au-delà : touche bloquée / hook raté, on ignore la durée
const MAX_GAP_MS: i64 = 300_000;    // intervalle entre 2 pressions de la même touche : plafonné à 5 min

fn key_id(vk: u32, scan: u32, ext: bool) -> i64 {
    // Touches sans scancode fiable (multimédia, navigateur, F13-F24, Pause, Impr écran…)
    if scan == 0 || matches!(vk, 0x03 | 0x13 | 0x2C | 0x5F | 0x7C..=0x87 | 0xA6..=0xB7 | 0xFA | 0xFB) {
        0x200 + vk as i64
    } else {
        (scan as i64 & 0xFF) | if ext { 0x100 } else { 0 }
    }
}

fn modifier_label(id: i64) -> Option<&'static str> {
    match id { 0x1D | 0x11D => Some("Ctrl"), 0x38 => Some("Alt"), 0x138 => Some("AltGr"),
               0x15B | 0x15C => Some("Win"), 0x2A | 0x36 => Some("Maj"), _ => None }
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
    let mut down: HashMap<i64, (i64, i64, i64)> = HashMap::new();       // key -> (ts_ms, t, app)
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
            Ok(Raw::Key { down: is_down, vk, scan, ext, ts_ms, hwnd }) => {
                if scan == 0x21D { continue; } // « Ctrl fantôme » d'AltGr
                let id = key_id(vk, scan, ext);
                let t = ts_ms / 1000 / BUCKET_SECS;
                if is_down {
                    if down.contains_key(&id) { continue; } // répétition automatique
                    let app = apps.id(&conn, hwnd);
                    if known_keys.insert(id) {
                        let name = winapp::key_name(scan, ext)
                            .unwrap_or_else(|| format!("Touche inconnue (vk 0x{vk:02X}, sc 0x{scan:02X})"));
                        let _ = write::register_key(&conn, id, &name, vk as i64, scan as i64, ext as i64);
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
                    if let Some(label) = modifier_label(id) { let _ = label; mods.insert(id); }
                    else if !mods.iter().all(|m| matches!(modifier_label(*m), Some("Maj"))) {
                        let name = conn.query_row("SELECT name FROM keys WHERE id=?", [id], |r| r.get::<_, String>(0)).unwrap_or_default();
                        let mut parts: Vec<&str> = Vec::new();
                        for l in ["Ctrl", "Alt", "AltGr", "Win", "Maj"] {
                            if mods.iter().any(|m| modifier_label(*m) == Some(l)) { parts.push(l); }
                        }
                        let combo = format!("{}+{}", parts.join("+"), name);
                        *batch.combos.entry((t, app, combo)).or_default() += 1;
                    }
                    down.insert(id, (ts_ms, t, app));
                } else {
                    mods.remove(&id);
                    if let Some((t0, tb, app)) = down.remove(&id) {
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
