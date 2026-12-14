//! Requêtes « touches » sur un thread dédié (connexion en lecture seule, requêtes périmées ignorées).
use eframe::egui;
use rusqlite::types::Value;
use rusqlite::{params, params_from_iter, Connection};
use std::collections::{HashMap, HashSet};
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
            let mut names = vec![];
            if let Ok(Some(nm)) = c.query_row("SELECT name FROM keys WHERE id=?1", params![k], |r| r.get::<_, Option<String>>(0)) {
                if !nm.is_empty() { names.push(nm); }
            }
            let fallback = keystats_db::keys::char_from_key_id(*k)
                .map(keystats_db::keys::char_label)
                .or_else(|| keystats_db::keys::fixed_name(*k).map(String::from));
            if let Some(fb) = fallback {
                if !names.iter().any(|n| n.eq_ignore_ascii_case(&fb)) { names.push(fb); }
            }
            for name in names {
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

/// Types de clic pris en compte (masque de bits) : 1 = gauche, 2 = droit, 4 = milieu. 7 = tous.
pub type MouseBtn = u8;

pub enum MReq {
    Heat { from: i64, to: i64, hidden: Vec<i64>, btn: MouseBtn },
    /// `cells` : cases de la grille actuelle dont on veut les stats (vide = tout).
    Stats { from: i64, to: i64, hidden: Vec<i64>, btn: MouseBtn, cells: Vec<i64> },
}

pub enum MMsg {
    Heat(HeatResult),
    Stats(StatsResult),
}

pub struct CellCount {
    pub cell: i64,
    pub n: i64,
}

pub struct HeatResult {
    pub cells: Vec<CellCount>,
    pub grid: (i64, i64),           // (colonnes, lignes) de meta.grid
    pub screen: Option<(i64, i64)>, // (vw, vh) de meta.screen
}

pub struct StatsResult {
    pub total: i64,
    pub buttons: Vec<(String, i64)>, // L, R, M, X1, X2, A + molette (WU, WD, WL, WR)
    pub apps: Vec<(i64, i64)>,       // top logiciels (id, clics)
    pub span: i64,                   // durée de la période, en secondes
    pub press: Option<(f64, f64, bool)>, // (moyenne ms, total ms, estimé) ; None pour une sélection de cases
}

/// Liste SQL des boutons retenus ; `extra` (anciens clics, boutons latéraux) n'est ajouté que si les trois types sont actifs.
fn btn_list(mask: MouseBtn, extra: &str) -> String {
    let mut v: Vec<&str> = vec![];
    if mask & 1 != 0 { v.push("'L'"); }
    if mask & 2 != 0 { v.push("'R'"); }
    if mask & 4 != 0 { v.push("'M'"); }
    if mask & 7 == 7 && !extra.is_empty() { v.push(extra); }
    if v.is_empty() { "'-'".to_string() } else { v.join(",") }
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

/// Répartit `n` clics d'une ancienne case (grille 64x36) sur les cases de la grille actuelle qu'elle recouvre.
fn spread(gw: i64, gh: i64, cell: i64, n: i64, mut add: impl FnMut(usize, i64)) {
    if cell < 0 { return; }
    let (sx, sy) = ((gw / 64).max(1), (gh / 36).max(1));
    let parts = sx * sy;
    let (ocol, orow) = (cell % 64, cell / 64);
    for k in 0..parts {
        let (dx, dy) = (k % sx, k / sx);
        let (nc, nr) = (ocol * sx + dx, orow * sy + dy);
        if nc < gw && nr < gh { add((nr * gw + nc) as usize, n / parts + if k < n % parts { 1 } else { 0 }); }
    }
}

fn heat_query(c: &Connection, grid: (i64, i64), t0: i64, t1: i64, hidden: &[i64], btn: MouseBtn) -> Vec<CellCount> {
    let (gw, gh) = (grid.0.max(1), grid.1.max(1));
    let len = (gw * gh) as usize;
    let (codes, f) = (btn_list(btn, "'A'"), flt(hidden));
    let mut acc = vec![0i64; len];
    for res in [1, 0] {
        let sql = format!("SELECT cell, SUM(n) FROM click_b WHERE t>=?1 AND t<?2 AND res={res} AND btn IN ({codes}){f} GROUP BY cell");
        if let Ok(mut st) = c.prepare(&sql) {
            if let Ok(rows) = st.query_map(params![t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0)))) {
                for (cell, n) in rows.flatten() {
                    if res == 1 {
                        if cell >= 0 && (cell as usize) < len { acc[cell as usize] += n; }
                    } else {
                        spread(gw, gh, cell, n, |i, v| acc[i] += v);
                    }
                }
            }
        }
    }
    acc.into_iter().enumerate().filter(|(_, n)| *n > 0).map(|(i, n)| CellCount { cell: i as i64, n }).collect()
}

fn stats_query(c: &Connection, grid: (i64, i64), t0: i64, t1: i64, hidden: &[i64], btn: MouseBtn, cells: &[i64], span: i64) -> StatsResult {
    let f = flt(hidden);
    let (gw, gh) = (grid.0.max(1), grid.1.max(1));
    if cells.is_empty() {
        // global : table mouse_b (molette et durées d'appui comprises)
        let mut buttons = pairs(c, &format!("SELECT btn, SUM(n) FROM mouse_b WHERE t>=?1 AND t<?2{f} GROUP BY btn"), t0, t1);
        if btn & 7 != 7 {
            buttons.retain(|(b, _)| (btn & 1 != 0 && b == "L") || (btn & 2 != 0 && b == "R") || (btn & 4 != 0 && b == "M"));
        }
        let total: i64 = buttons.iter().filter(|(b, _)| matches!(b.as_str(), "L" | "R" | "M" | "X1" | "X2" | "A")).map(|(_, n)| *n).sum();
        let mut apps: Vec<(i64, i64)> = vec![];
        let sql = format!("SELECT app, SUM(n) FROM mouse_b WHERE t>=?1 AND t<?2 AND btn IN ({}){f} GROUP BY app ORDER BY 2 DESC LIMIT 10", btn_list(btn, "'X1','X2','A'"));
        if let Ok(mut st) = c.prepare(&sql) {
            if let Ok(rows) = st.query_map(params![t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Option<i64>>(1)?.unwrap_or(0)))) {
                for row in rows.flatten() { apps.push(row); }
            }
        }
        let psql = format!("SELECT COALESCE(SUM(p_sum),0), COALESCE(SUM(p_n),0), COALESCE(SUM(CASE WHEN p_n=0 THEN n ELSE 0 END),0) FROM mouse_b WHERE t>=?1 AND t<?2 AND btn IN ({}){f}", btn_list(btn, "'X1','X2'"));
        let press = c.query_row(&psql, params![t0, t1], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?)))
            .ok()
            .and_then(|(s, n, legacy)| if n > 0 {
                let avg = s as f64 / n as f64;
                Some((avg, s as f64 + legacy as f64 * avg, legacy > 0))
            } else { None });
        StatsResult { total, buttons, apps, span, press }
    } else {
        // sélection de cases : table click_b (position des clics) ; pas de durée par case dans la base
        let set: HashSet<i64> = cells.iter().copied().collect();
        let sql = format!("SELECT btn, app, cell, res, SUM(n) FROM click_b WHERE t>=?1 AND t<?2 AND btn IN ({}){f} GROUP BY btn, app, cell, res", btn_list(btn, "'A'"));
        let mut by_btn: HashMap<String, i64> = HashMap::new();
        let mut by_app: HashMap<i64, i64> = HashMap::new();
        if let Ok(mut st) = c.prepare(&sql) {
            if let Ok(rows) = st.query_map(params![t0, t1], |r| Ok((
                r.get::<_, String>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, i64>(3)?, r.get::<_, Option<i64>>(4)?.unwrap_or(0),
            ))) {
                for (b, app, cell, res, n) in rows.flatten() {
                    let mut got = 0i64;
                    if res == 1 {
                        if set.contains(&cell) { got = n; }
                    } else {
                        spread(gw, gh, cell, n, |i, v| if set.contains(&(i as i64)) { got += v; });
                    }
                    if got > 0 {
                        *by_btn.entry(b).or_default() += got;
                        *by_app.entry(app).or_default() += got;
                    }
                }
            }
        }
        let buttons: Vec<(String, i64)> = by_btn.into_iter().collect();
        let total: i64 = buttons.iter().map(|(_, n)| *n).sum();
        let mut apps: Vec<(i64, i64)> = by_app.into_iter().collect();
        apps.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        apps.truncate(10);
        StatsResult { total, buttons, apps, span, press: None }
    }
}

pub fn spawn_mouse(path: PathBuf, ctx: egui::Context) -> (Sender<MReq>, Receiver<MMsg>) {
    let (req_tx, req_rx) = channel::<MReq>();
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
        while let Ok(r) = req_rx.recv() {
            let (mut h, mut s) = (None, None);
            let mut put = |r: MReq| match r { MReq::Heat { .. } => h = Some(r), MReq::Stats { .. } => s = Some(r) };
            put(r);
            while let Ok(r) = req_rx.try_recv() { put(r); }
            if let Some(MReq::Heat { from, to, hidden, btn }) = h {
                let cells = heat_query(&conn, grid, from.div_euclid(10), to.div_euclid(10) + 1, &hidden, btn);
                let _ = mtx.send(MMsg::Heat(HeatResult { cells, grid, screen }));
            }
            if let Some(MReq::Stats { from, to, hidden, btn, cells }) = s {
                let res = stats_query(&conn, grid, from.div_euclid(10), to.div_euclid(10) + 1, &hidden, btn, &cells, to - from);
                let _ = mtx.send(MMsg::Stats(res));
            }
            ctx.request_repaint();
        }
    }).expect("thread");
    (req_tx, mrx)
}
