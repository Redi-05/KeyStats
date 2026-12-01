//! Écriture par lots (upsert additif, jamais d'écrasement).
use crate::Result;
use rusqlite::{params, Connection};
use std::collections::HashMap;

#[derive(Default, Clone, Debug)]
pub struct KeyAgg {
    pub n: i64,
    pub p_n: i64, pub p_sum: i64, pub p_min: Option<i64>, pub p_max: Option<i64>,
    pub g_n: i64, pub g_sum: i64, pub g_min: Option<i64>,
}

#[derive(Default)]
pub struct Batch {
    pub keys: HashMap<(i64, i64, i64), KeyAgg>,          // (t, app, key)
    pub combos: HashMap<(i64, i64, String), i64>,
    pub mouse: HashMap<(i64, i64, &'static str), (i64, i64, i64)>, // n, p_n, p_sum
    pub clicks: HashMap<(i64, i64, &'static str, i64), i64>,       // (t, app, btn, cell) en grille 128x72
}

impl Batch {
    pub fn is_empty(&self) -> bool {
        self.keys.is_empty() && self.combos.is_empty() && self.mouse.is_empty() && self.clicks.is_empty()
    }
}

pub fn flush(c: &mut Connection, b: &mut Batch) -> Result<()> {
    if b.is_empty() { return Ok(()); }
    let tx = c.transaction()?;
    {
        let mut k = tx.prepare_cached(include_str!("upsert_key.sql"))?;
        let mut cb = tx.prepare_cached("INSERT INTO combo_b VALUES(?,?,?,?) ON CONFLICT(t,app,combo) DO UPDATE SET n=n+excluded.n")?;
        let mut m = tx.prepare_cached("INSERT INTO mouse_b(t,app,btn,n,p_n,p_sum) VALUES(?,?,?,?,?,?) ON CONFLICT(t,app,btn) DO UPDATE SET n=n+excluded.n,p_n=p_n+excluded.p_n,p_sum=p_sum+excluded.p_sum")?;
        let mut cl = tx.prepare_cached("INSERT INTO click_b VALUES(?,?,?,1,?,?) ON CONFLICT(t,app,btn,res,cell) DO UPDATE SET n=n+excluded.n")?;
        let mut tm = tx.prepare_cached("INSERT INTO tl_min(t,app,keys,clicks) VALUES(?,?,?,?) ON CONFLICT(t,app) DO UPDATE SET keys=keys+excluded.keys,clicks=clicks+excluded.clicks")?;
        let mut th = tx.prepare_cached("INSERT INTO tl_hour(t,app,keys,clicks) VALUES(?,?,?,?) ON CONFLICT(t,app) DO UPDATE SET keys=keys+excluded.keys,clicks=clicks+excluded.clicks")?;

        let mut tl: HashMap<(i64, i64), (i64, i64)> = HashMap::new(); // (minute, app) -> (touches, clics)
        for ((t, app, key), a) in b.keys.drain() {
            k.execute(params![t, app, key, a.n, a.p_n, a.p_sum, a.p_min, a.p_max, a.g_n, a.g_sum, a.g_min])?;
            tl.entry((t / 6, app)).or_default().0 += a.n;
        }
        for ((t, app, combo), n) in b.combos.drain() { cb.execute(params![t, app, combo, n])?; }
        for ((t, app, btn), (n, pn, ps)) in b.mouse.drain() {
            m.execute(params![t, app, btn, n, pn, ps])?;
            if matches!(btn, "L" | "R" | "M" | "X1" | "X2") { tl.entry((t / 6, app)).or_default().1 += n; }
        }
        for ((t, app, btn, cell), n) in b.clicks.drain() { cl.execute(params![t, app, btn, cell, n])?; }
        let mut hours: HashMap<(i64, i64), (i64, i64)> = HashMap::new();
        for ((min, app), (ke, cl_)) in tl {
            tm.execute(params![min, app, ke, cl_])?;
            let h = hours.entry((min / 60, app)).or_default();
            h.0 += ke; h.1 += cl_;
        }
        for ((h, app), (ke, cl_)) in hours { th.execute(params![h, app, ke, cl_])?; }
    }
    tx.commit()?;
    Ok(())
}

pub fn app_id(c: &Connection, name: &str) -> Result<i64> {
    c.execute("INSERT OR IGNORE INTO apps(name) VALUES(?)", [name])?;
    Ok(c.query_row("SELECT id FROM apps WHERE name=?", [name], |r| r.get(0))?)
}

pub fn register_key(c: &Connection, id: i64, name: &str, vk: i64, scan: i64, ext: i64) -> Result<()> {
    c.execute("INSERT OR IGNORE INTO keys(id,name,vk,scan,ext) VALUES(?,?,?,?,?)", params![id, name, vk, scan, ext])?;
    Ok(())
}
