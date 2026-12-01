//! Requêtes « touches » sur un thread dédié (connexion en lecture seule, requêtes périmées ignorées).
use eframe::egui;
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{channel, Receiver, Sender};
use std::sync::Arc;
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct KeyTotals {
    pub n: i64,
    pub p_n: i64, pub p_sum: i64, pub p_min: Option<i64>, pub p_max: Option<i64>,
    pub g_n: i64, pub g_sum: i64, pub g_min: Option<i64>,
    pub legacy_n: i64,
}

pub struct KeysResult {
    pub by_key: HashMap<i64, KeyTotals>,
    pub names: HashMap<i64, String>,
    pub avg_press_ms: f64,
}

/// Sélection de touches : un ensemble de touches (comptées comme une seule), ou « toutes sauf » (stats globales).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct DetailSel { pub keys: Vec<i64>, pub global: bool, pub excl: Vec<i64> }

pub struct KeyDetail {
    pub sel: DetailSel,
    pub from: i64,
    pub bin_secs: i64,
    pub bins: Vec<Vec<(i64, i64)>>, // par intervalle : (logiciel, pressions)
    pub apps: Vec<(i64, i64)>,
    pub peak10: i64,
    pub active_minutes: i64,
    pub first: Option<i64>,
    pub last: Option<i64>,
    pub combos: Vec<(String, i64)>,
}

pub enum KMsg { Keys(KeysResult), Detail(KeyDetail) }
pub enum KReq {
    Keys { from: i64, to: i64, hidden: Vec<i64> },
    Detail { sel: DetailSel, from: i64, to: i64, hidden: Vec<i64> },
}

fn list(h: &[i64]) -> String { h.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",") }
fn flt(h: &[i64]) -> String { if h.is_empty() { String::new() } else { format!(" AND app NOT IN ({})", list(h)) } }
fn kcond(s: &DetailSel) -> String {
    if s.global { if s.excl.is_empty() { String::new() } else { format!(" AND key NOT IN ({})", list(&s.excl)) } }
    else if s.keys.is_empty() { " AND 0".to_string() }
    else { format!(" AND key IN ({})", list(&s.keys)) }
}

pub fn spawn(path: PathBuf, ctx: egui::Context, latest: Arc<AtomicU64>) -> (Sender<(u64, KReq)>, Receiver<KMsg>) {
    let (rtx, rrx) = channel::<(u64, KReq)>();
    let (mtx, mrx) = channel::<KMsg>();
    std::thread::Builder::new().name("db-keys".into()).spawn(move || {
        let conn = match keystats_db::open_readonly(&path) { Ok(c) => c, Err(_) => return };
        let mut avg: (Option<Instant>, f64) = (None, 0.0);
        while let Ok((id, r)) = rrx.recv() {
            let (mut k, mut d) = (None, None);
            let mut put = |id: u64, r: KReq| match r { KReq::Keys { .. } => k = Some((id, r)), KReq::Detail { .. } => d = Some((id, r)) };
            put(id, r);
            while let Ok((id, r)) = rrx.try_recv() { put(id, r); }
            if let Some((id, KReq::Keys { from, to, hidden })) = k {
                if latest.load(Ordering::Relaxed) >= id {
                    if let Ok(res) = keys(&conn, &mut avg, from, to, &hidden) { let _ = mtx.send(KMsg::Keys(res)); }
                }
            }
            if let Some((_, KReq::Detail { sel, from, to, hidden })) = d {
                if let Ok(res) = detail(&conn, sel, from, to, &hidden) { let _ = mtx.send(KMsg::Detail(res)); }
            }
            ctx.request_repaint();
        }
    }).expect("thread");
    (rtx, mrx)
}

fn keys(c: &Connection, avg: &mut (Option<Instant>, f64), from: i64, to: i64, hidden: &[i64]) -> rusqlite::Result<KeysResult> {
    let sql = format!(
        "SELECT key, SUM(n), SUM(p_n), SUM(p_sum), MIN(p_min), MAX(p_max), SUM(g_n), SUM(g_sum), MIN(g_min), \
         SUM(CASE WHEN p_n=0 THEN n ELSE 0 END) FROM key_b WHERE t>=?1 AND t<?2{} GROUP BY key", flt(hidden));
    let mut by_key = HashMap::new();
    {
        let mut st = c.prepare_cached(&sql)?;
        let rows = st.query_map(params![from.div_euclid(10), to.div_euclid(10) + 1], |r| {
            let g = |i: usize| -> rusqlite::Result<i64> { Ok(r.get::<_, Option<i64>>(i)?.unwrap_or(0)) };
            Ok((r.get::<_, i64>(0)?, KeyTotals {
                n: g(1)?, p_n: g(2)?, p_sum: g(3)?, p_min: r.get(4)?, p_max: r.get(5)?,
                g_n: g(6)?, g_sum: g(7)?, g_min: r.get(8)?, legacy_n: g(9)?,
            }))
        })?;
        for row in rows.flatten() { by_key.insert(row.0, row.1); }
    }
    let mut names = HashMap::new();
    {
        let mut st = c.prepare_cached("SELECT id, name FROM keys")?;
        let rows = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<String>>(1)?.unwrap_or_default())))?;
        for row in rows.flatten() { names.insert(row.0, row.1); }
    }
    if avg.0.map_or(true, |t| t.elapsed().as_secs() > 30) {
        let (s, n): (i64, i64) = c.query_row("SELECT COALESCE(SUM(p_sum),0), COALESCE(SUM(p_n),0) FROM key_b", [], |r| Ok((r.get(0)?, r.get(1)?)))?;
        avg.1 = if n > 0 { s as f64 / n as f64 } else { 0.0 };
        avg.0 = Some(Instant::now());
    }
    Ok(KeysResult { by_key, names, avg_press_ms: avg.1 })
}

fn detail(c: &Connection, sel: DetailSel, from: i64, to: i64, hidden: &[i64]) -> rusqlite::Result<KeyDetail> {
    let f = format!("{}{}", flt(hidden), kcond(&sel));
    let (t0, t1) = (from.div_euclid(10), to.div_euclid(10) + 1);
    let span = ((to - from).max(60) as f64 / 60.0).ceil() as i64;
    let bin_secs = (((span + 9) / 10) * 10).max(10);
    let nb = (((to - from).max(1) / bin_secs + 1) as usize).min(400);
    let mut bins: Vec<Vec<(i64, i64)>> = vec![vec![]; nb];
    {
        let sql = format!("SELECT ((t*10 - ?1)/?2) AS b, app, SUM(n) FROM key_b WHERE t>=?3 AND t<?4{f} GROUP BY b, app");
        let mut st = c.prepare(&sql)?;
        let rows = st.query_map(params![from, bin_secs, t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))?;
        for (b, a, n) in rows.flatten() { if b >= 0 && (b as usize) < bins.len() { bins[b as usize].push((a, n)); } }
    }
    let mut apps = vec![];
    {
        let sql = format!("SELECT app, SUM(n) FROM key_b WHERE t>=?1 AND t<?2{f} GROUP BY app ORDER BY 2 DESC LIMIT 12");
        let mut st = c.prepare(&sql)?;
        let rows = st.query_map(params![t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?)))?;
        for row in rows.flatten() { apps.push(row); }
    }
    let (peak, minutes, first, last): (Option<i64>, Option<i64>, Option<i64>, Option<i64>) = {
        let sql = format!("SELECT MAX(s), COUNT(DISTINCT m), MIN(t), MAX(t) FROM \
            (SELECT t, t/6 AS m, SUM(n) AS s FROM key_b WHERE t>=?1 AND t<?2{f} GROUP BY t)");
        c.query_row(&sql, params![t0, t1], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
    };

    // raccourcis : globaux, ou ceux qui se terminent par l'une des touches choisies
    let mut combos = vec![];
    let app_f = flt(hidden);
    let mut vals: Vec<Value> = vec![Value::Integer(t0), Value::Integer(t1)];
    let mut cond = String::new();
    if !sel.global {
        let mut pats = vec![];
        for k in sel.keys.iter().take(8) {
            if let Ok(Some(name)) = c.query_row("SELECT name FROM keys WHERE id=?1", params![k], |r| r.get::<_, Option<String>>(0)) {
                let esc = name.replace('\\', "\\\\").replace('%', "\\%").replace('_', "\\_");
                vals.push(Value::Text(format!("%+{esc}")));
                pats.push(format!("combo LIKE ?{} ESCAPE '\\'", vals.len()));
            }
        }
        if pats.is_empty() { cond = " AND 0".to_string(); } else { cond = format!(" AND ({})", pats.join(" OR ")); }
    }
    let sql = format!("SELECT combo, SUM(n) FROM combo_b WHERE t>=?1 AND t<?2{app_f}{cond} GROUP BY combo ORDER BY 2 DESC LIMIT 8");
    if let Ok(mut st) = c.prepare(&sql) {
        if let Ok(rows) = st.query_map(params_from_iter(vals.iter()), |r| Ok((r.get::<_, String>(0)?, r.get::<_, i64>(1)?))) {
            for row in rows.flatten() { combos.push(row); }
        }
    }
    Ok(KeyDetail {
        sel, from, bin_secs, bins, apps, peak10: peak.unwrap_or(0), active_minutes: minutes.unwrap_or(0),
        first: first.map(|x| x * 10), last: last.map(|x| x * 10), combos,
    })
}


// ---------- Souris : heatmap + statistiques ----------

/// Filtre de bouton : 0 = tous les clics, 1 = gauche, 2 = droit, 3 = milieu.
pub type MouseBtn = u8;

pub enum MReq {
    /// `cells` : cases de la grille actuelle sélectionnées (vide = toute la grille).
    Cells { from: i64, to: i64, hidden: Vec<i64>, btn: MouseBtn, cells: Vec<i64> },
}

pub enum MMsg {
    Cells(MouseResult),
}

pub struct MouseResult {
    pub cells: Vec<CellCount>,
    pub grid: (i64, i64),           // (colonnes, lignes) de meta.grid
    pub screen: Option<(i64, i64)>, // (vw, vh) de meta.screen
    pub total: i64,                 // clics (L, R, M, X1, X2) sur la période / la sélection
    pub buttons: Vec<(String, i64)>, // boutons + molette
    pub apps: Vec<(i64, i64)>,      // top logiciels (id, clics)
    pub span: i64,                  // durée de la période, en secondes
    pub avg_press_ms: Option<f64>,  // durée moyenne d'appui (None si sélection de cases)
}

pub struct CellCount {
    pub cell: i64,
    pub n: i64,
}

fn pairs(c: &Connection, sql: &str, t0: i64, t1: i64) -> Vec<(String, i64)> {
    let mut out = vec![];
    if let Ok(mut st) = c.prepare(sql) {
        if let Ok(rows) = st.query_map(params![t0, t1], |r| Ok((r.get::<_, String>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0)))) {
            for row in rows.flatten() { out.push(row); }
        }
    }
    out
}

/// Cases de la grille actuelle : les clics de l'ancienne grille 64x36 (res=0, données d'avant la migration)
/// sont répartis équitablement sur les cases de la grille actuelle qu'ils recouvrent.
/// Si `sel` n'est pas vide, seules ces cases (et les anciennes cases qui les recouvrent) sont comptées.
fn mouse_cells(c: &Connection, grid: (i64, i64), t0: i64, t1: i64, hidden: &[i64], btn: MouseBtn, sel: &[i64]) -> Vec<CellCount> {
    let (gw, gh) = (grid.0.max(1), grid.1.max(1));
    let btn_in = match btn { 1 => "'L'", 2 => "'R'", 3 => "'M'", _ => "'L','R','M','A'" };
    let f = flt(hidden);
    let mut acc = vec![0i64; (gw * gh) as usize];
    let cell_f = if sel.is_empty() { String::new() } else { format!(" AND cell IN ({})", list(sel)) };
    let sql = format!("SELECT cell, SUM(n) FROM click_b WHERE t>=?1 AND t<?2 AND res=1 AND btn IN ({btn_in}){f}{cell_f} GROUP BY cell");
    if let Ok(mut st) = c.prepare(&sql) {
        if let Ok(rows) = st.query_map(params![t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0)))) {
            for (cell, n) in rows.flatten() { if cell >= 0 && (cell as usize) < acc.len() { acc[cell as usize] += n; } }
        }
    }
    // anciennes cases (res=0) qui recouvrent la sélection
    let old: Vec<i64> = if sel.is_empty() { vec![] } else {
        let (sx, sy) = ((gw / 64).max(1), (gh / 36).max(1));
        let mut set = std::collections::BTreeSet::new();
        for &cell in sel {
            let (col, row) = (cell % gw, cell / gw);
            set.insert((row / sy) * 64 + col / sx);
        }
        set.into_iter().collect()
    };
    let old_f = if old.is_empty() { String::new() } else { format!(" AND cell IN ({})", list(&old)) };
    let (sx, sy) = ((gw / 64).max(1), (gh / 36).max(1));
    let parts = sx * sy;
    let sql0 = format!("SELECT cell, SUM(n) FROM click_b WHERE t>=?1 AND t<?2 AND res=0 AND btn IN ({btn_in}){f}{old_f} GROUP BY cell");
    if let Ok(mut st) = c.prepare(&sql0) {
        if let Ok(rows) = st.query_map(params![t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0)))) {
            for (cell, n) in rows.flatten() {
                if cell < 0 { continue; }
                let (ocol, orow) = (cell % 64, cell / 64);
                for k in 0..parts {
                    let (dx, dy) = (k % sx, k / sx);
                    let (nc, nr) = (ocol * sx + dx, orow * sy + dy);
                    if nc < gw && nr < gh {
                        acc[(nr * gw + nc) as usize] += n / parts + if k < n % parts { 1 } else { 0 };
                    }
                }
            }
        }
    }
    acc.into_iter().enumerate().filter(|(_, n)| *n > 0).map(|(i, n)| CellCount { cell: i as i64, n }).collect()
}

pub fn spawn_mouse(
    path: std::path::PathBuf,
    ctx: eframe::egui::Context,
    latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
) -> (std::sync::mpsc::Sender<(u64, MReq)>, std::sync::mpsc::Receiver<MMsg>) {
    let (req_tx, req_rx) = channel::<(u64, MReq)>();
    let (mtx, mrx) = channel::<MMsg>();
    std::thread::Builder::new().name("db-mouse".into()).spawn(move || {
        let conn = match keystats_db::open_readonly(&path) { Ok(c) => c, Err(_) => return };
        let mut grid = (keystats_db::GRID_W, keystats_db::GRID_H);
        let mut screen: Option<(i64, i64)> = None;
        if let Ok((g, s)) = conn.query_row(
            "SELECT (SELECT v FROM meta WHERE k='grid'), (SELECT v FROM meta WHERE k='screen')",
            [], |r| Ok((r.get::<_, Option<String>>(0)?, r.get::<_, Option<String>>(1)?)),
        ) {
            if let Some(g) = g {
                let p: Vec<i64> = g.split('x').filter_map(|x| x.trim().parse().ok()).collect();
                if p.len() == 2 { grid = (p[0], p[1]); }
            }
            if let Some(s) = s {
                // format "vx,vy,vw,vh" : on garde vw, vh
                let p: Vec<i64> = s.split(',').filter_map(|x| x.trim().parse().ok()).collect();
                if p.len() == 4 { screen = Some((p[2], p[3])); }
            }
        }
        while let Ok((mut id, mut r)) = req_rx.recv() {
            while let Ok((i2, r2)) = req_rx.try_recv() { id = i2; r = r2; }
            if latest.load(Ordering::Relaxed) > id { continue; }
            let MReq::Cells { from, to, hidden, btn, cells } = r;
            let (t0, t1) = (from.div_euclid(10), to.div_euclid(10) + 1);
            let cells = mouse_cells(&conn, grid, t0, t1, &hidden, btn, &cells);
            let f = flt(&hidden);
            let (buttons, avg) = if cells.is_empty() {
                // pas de sélection : stats globales (molette incluse), durée moyenne disponible
                let buttons = pairs(&conn, &format!("SELECT btn, SUM(n) FROM mouse_b WHERE t>=?1 AND t<?2{f} GROUP BY btn"), t0, t1);
                let avg = conn.query_row(
                    &format!("SELECT COALESCE(SUM(p_sum),0), COALESCE(SUM(p_n),0) FROM mouse_b WHERE t>=?1 AND t<?2{f}"),
                    params![t0, t1],
                    |r| { let (s, n): (i64, i64) = (r.get(0)?, r.get(1)?); Ok(if n > 0 { Some(s as f64 / n as f64) } else { None }) },
                ).ok().flatten();
                (buttons, avg)
            } else {
                // sélection : stats limitées aux cases choisies (pas de durée par case dans la base)
                let cell_list = list(&cells.iter().map(|c| c.cell).collect::<Vec<_>>());
                let cond = format!(" AND ((res=1 AND cell IN ({cell_list})) OR (res=0 AND cell IN ({})))", {
                    let (sx, sy) = ((grid.0 / 64).max(1), (grid.1 / 36).max(1));
                    let mut set = std::collections::BTreeSet::new();
                    for &cell in &cells.iter().map(|c| c.cell).collect::<Vec<_>>() {
                        let (col, row) = (cell % grid.0, cell / grid.0);
                        set.insert((row / sy) * 64 + col / sx);
                    }
                    list(&set.into_iter().collect::<Vec<_>>())
                });
                let buttons = pairs(&conn, &format!("SELECT btn, SUM(n) FROM click_b WHERE t>=?1 AND t<?2 AND btn IN ('L','R','M','A'){f}{cond} GROUP BY btn"), t0, t1);
                (buttons, None)
            };
            let total: i64 = buttons.iter().filter(|(b, _)| matches!(b.as_str(), "L" | "R" | "M" | "X1" | "X2")).map(|(_, n)| *n).sum();
            let mut apps: Vec<(i64, i64)> = vec![];
            let sql = if cells.is_empty() {
                format!("SELECT app, SUM(n) FROM mouse_b WHERE t>=?1 AND t<?2 AND btn IN ('L','R','M','X1','X2'){f} GROUP BY app ORDER BY 2 DESC LIMIT 10")
            } else {
                let cell_list = list(&cells.iter().map(|c| c.cell).collect::<Vec<_>>());
                format!("SELECT app, SUM(n) FROM click_b WHERE t>=?1 AND t<?2 AND btn IN ('L','R','M','A'){f} AND cell IN ({cell_list}) GROUP BY app ORDER BY 2 DESC LIMIT 10")
            };
            if let Ok(mut st) = conn.prepare(&sql) {
                if let Ok(rows) = st.query_map(params![t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0)))) {
                    for row in rows.flatten() { apps.push(row); }
                }
            }
            let _ = mtx.send(MMsg::Cells(MouseResult { cells, grid, screen, total, buttons, apps, span: to - from, avg_press_ms: avg }));
            ctx.request_repaint();
        }
    }).expect("thread");
    (req_tx, mrx)
}
