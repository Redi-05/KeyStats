//! Thread de lecture : ne bloque jamais l'interface, envoie la frise par tranches.
use crate::timectl::Step;
use eframe::egui;
use rusqlite::Connection;
use std::collections::{BTreeMap, HashMap};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;

#[derive(Clone, Debug)]
pub struct AppMeta { pub id: i64, pub name: String, pub color: Option<[u8; 3]> }

#[derive(Clone, Debug)]
pub struct Bar { pub end: i64, pub apps: Vec<(i64, i64, i64)> } // (app, touches, clics)

#[derive(Clone, Debug, Default)]
pub struct Globals {
    pub keys: i64, pub clicks: i64, pub press_ms: i64, pub press_estimated: bool,
    pub db_bytes: u64, pub days: i64,
}

pub enum Msg {
    Meta { apps: Vec<AppMeta>, first: i64, last: i64 },
    Globals(Globals),
    Chunk { req: u64, step: Step, bars: Vec<(i64, Bar)>, done: bool },
    Error(String),
}
pub enum Req { Load { req: u64, step: Step, ranges: Vec<(i64, i64)> }, Refresh }

const BUCKETS_PER_CHUNK: usize = 400;

pub fn spawn(path: PathBuf, ctx: egui::Context, latest: Arc<AtomicU64>) -> (Sender<Req>, Receiver<Msg>) {
    let (rtx, rrx) = channel::<Req>();
    let (mtx, mrx) = channel::<Msg>();
    std::thread::Builder::new().name("db-reader".into()).spawn(move || {
        let conn = match keystats_db::open_readonly(&path) {
            Ok(c) => c,
            Err(e) => { let _ = mtx.send(Msg::Error(format!("{e}"))); ctx.request_repaint(); return; }
        };
        send_meta(&conn, &mtx, &ctx);
        while let Ok(r) = rrx.recv() {
            match r {
                Req::Refresh => send_meta(&conn, &mtx, &ctx),
                Req::Load { req, step, ranges } => {
                    if latest.load(Ordering::Relaxed) == req { load(&conn, &mtx, &ctx, &latest, req, step, ranges); }
                }
            }
        }
    }).expect("thread");
    (rtx, mrx)
}

fn send_meta(c: &Connection, tx: &Sender<Msg>, ctx: &egui::Context) {
    match meta(c) {
        Ok((apps, first, last)) => { let _ = tx.send(Msg::Meta { apps, first, last }); }
        Err(e) => { let _ = tx.send(Msg::Error(format!("meta: {e}"))); }
    }
    match globals(c) {
        Ok(g) => { let _ = tx.send(Msg::Globals(g)); }
        Err(e) => { let _ = tx.send(Msg::Error(format!("stats: {e}"))); }
    }
    ctx.request_repaint();
}

fn parse_color(s: Option<String>) -> Option<[u8; 3]> {
    let s = s?; let s = s.trim_start_matches('#');
    if s.len() != 6 { return None; }
    Some([u8::from_str_radix(&s[0..2], 16).ok()?, u8::from_str_radix(&s[2..4], 16).ok()?, u8::from_str_radix(&s[4..6], 16).ok()?])
}

fn meta(c: &Connection) -> rusqlite::Result<(Vec<AppMeta>, i64, i64)> {
    let mut st = c.prepare("SELECT a.id, a.name, i.color FROM apps a LEFT JOIN app_info i ON i.name = a.name")?;
    let apps = st.query_map([], |r| Ok(AppMeta { id: r.get(0)?, name: r.get(1)?, color: parse_color(r.get(2)?) }))?
        .collect::<rusqlite::Result<Vec<_>>>()?;
    let (a, b): (Option<i64>, Option<i64>) = c.query_row("SELECT MIN(t), MAX(t) FROM tl_min", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let now = keystats_db::now_secs();
    Ok((apps, a.map(|x| x * 60).unwrap_or(now), b.map(|x| x * 60 + 59).unwrap_or(now)))
}

fn globals(c: &Connection) -> rusqlite::Result<Globals> {
    let (keys, clicks): (i64, i64) = c.query_row("SELECT COALESCE(SUM(keys),0), COALESCE(SUM(clicks),0) FROM tl_hour", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let (psum, pn, legacy): (i64, i64, i64) = c.query_row(
        "SELECT COALESCE(SUM(p_sum),0), COALESCE(SUM(p_n),0), COALESCE(SUM(CASE WHEN p_n=0 THEN n ELSE 0 END),0) FROM key_b",
        [], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
    let avg = if pn > 0 { psum as f64 / pn as f64 } else { 0.0 };
    let est = (legacy as f64 * avg) as i64;
    let pc: i64 = c.query_row("PRAGMA page_count", [], |r| r.get(0))?;
    let ps: i64 = c.query_row("PRAGMA page_size", [], |r| r.get(0))?;
    let (a, b): (Option<i64>, Option<i64>) = c.query_row("SELECT MIN(t), MAX(t) FROM tl_min", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
    let days = match (a, b) { (Some(a), Some(b)) => (b - a) / 1440 + 1, _ => 0 };
    Ok(Globals { keys, clicks, press_ms: psum + est, press_estimated: legacy > 0 && pn > 0, db_bytes: (pc * ps) as u64, days })
}

#[allow(clippy::too_many_arguments)]
fn load(c: &Connection, tx: &Sender<Msg>, ctx: &egui::Context, latest: &AtomicU64, req: u64, step: Step, ranges: Vec<(i64, i64)>) {
    let (table, src) = if step.secs() % 3600 == 0 { ("tl_hour", 3600i64) } else { ("tl_min", 60i64) };
    let sql = format!("SELECT t, app, keys, clicks FROM {table} WHERE t >= ?1 AND t < ?2");
    let n = ranges.len();
    for (ri, (from, to)) in ranges.into_iter().enumerate() {
        let mut s = step.floor(from);
        loop {
            if latest.load(Ordering::Relaxed) != req { return; }
            let mut e = s;
            let mut k = 0;
            while k < BUCKETS_PER_CHUNK && e <= to { e = step.next(e); k += 1; }
            // une ligne appartient à la tranche si son début est dans [s, e) : partition exacte
            let lo = (s + src - 1).div_euclid(src);
            let hi = (e + src - 1).div_euclid(src);
            let mut m: BTreeMap<i64, HashMap<i64, (i64, i64)>> = BTreeMap::new();
            if let Ok(mut st) = c.prepare_cached(&sql) {
                if let Ok(rows) = st.query_map([lo, hi], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?))) {
                    for (t, app, keys, clicks) in rows.flatten() {
                        let b = step.floor(t * src);
                        let en = m.entry(b).or_default().entry(app).or_default();
                        en.0 += keys; en.1 += clicks;
                    }
                }
            }
            let bars: Vec<(i64, Bar)> = m.into_iter().map(|(b, a)| (b, Bar {
                end: step.next(b),
                apps: a.into_iter().map(|(ap, (k, cl))| (ap, k, cl)).collect(),
            })).collect();
            let range_done = e > to;
            let _ = tx.send(Msg::Chunk { req, step, bars, done: range_done && ri + 1 == n });
            ctx.request_repaint();
            if range_done { break; }
            s = e;
        }
    }
}
