//! Onglet Souris : heatmap des clics sur la grille de l'écran virtuel.
//! Les clics sont stockés par case dans `click_b` (grille 128x72, buckets de 10 s).
//! On additionne les compteurs par case sur la période, puis on dessine une heatmap
//! proportionnelle à l'écran (meta.screen donne le rapport largeur/hauteur).
use crate::data::AppMeta;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Rect, Ui};
use std::collections::HashMap;

pub struct MouseEnv<'a> {
    pub period: (i64, i64),
    pub empty: bool,
    pub data_range: (i64, i64),
    pub hidden: &'a std::collections::HashSet<i64>,
    #[allow(dead_code)]
    pub apps: &'a HashMap<i64, AppMeta>,
    #[allow(dead_code)]
    pub colors: &'a HashMap<i64, Color32>,
}

pub struct Mouse {
    tx: std::sync::mpsc::Sender<(u64, crate::keydata::MReq)>,
    rx: std::sync::mpsc::Receiver<crate::keydata::MMsg>,
    latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    req: u64,
    result: Option<crate::keydata::MouseResult>,
    last_q: Option<((i64, i64), Vec<i64>)>,
    last_send: std::time::Instant,
}

impl Mouse {
    pub fn new(ctx: egui::Context, path: std::path::PathBuf) -> Self {
        let latest = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (tx, rx) = crate::keydata::spawn_mouse(path, ctx, latest.clone());
        Self { tx, rx, latest, req: 0, result: None, last_q: None, last_send: std::time::Instant::now() - std::time::Duration::from_secs(10) }
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            let crate::keydata::MMsg::Cells(r) = m;
            self.result = Some(r);
        }
    }

    fn send(&mut self, r: crate::keydata::MReq) {
        self.req += 1;
        self.latest.store(self.req, std::sync::atomic::Ordering::Relaxed);
        let _ = self.tx.send((self.req, r));
    }

    pub fn ui(&mut self, ui: &mut Ui, r: Rect, env: &MouseEnv) {
        let ctx = ui.ctx().clone();
        self.poll();
        let (from, to) = if env.empty { (0, 1) } else {
            let f = env.period.0.max(env.data_range.0);
            let mut t = env.period.1.min(env.data_range.1 + 60);
            if t <= f { t = f + 60; }
            (f, t)
        };
        let period = (from, to);
        let mut hid: Vec<i64> = env.hidden.iter().copied().collect();
        hid.sort();
        let q = (period, hid.clone());
        let changed = self.last_q.as_ref() != Some(&q);
        let ready = self.last_send.elapsed() >= std::time::Duration::from_millis(120);
        if changed && ready {
            self.send(crate::keydata::MReq::Cells { from, to, hidden: hid.clone() });
            self.last_q = Some(q);
            self.last_send = std::time::Instant::now();
        } else if changed { ctx.request_repaint_after(std::time::Duration::from_millis(130)); }

        ui.painter().rect_filled(r, 0.0, BG0);
        let Some(res) = &self.result else {
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "chargement…", FontId::proportional(14.0), TEXT_DIM);
            return;
        };
        let (cols, rows) = (res.grid.0.max(1) as usize, res.grid.1.max(1) as usize);
        let (vw, vh) = res.screen.unwrap_or((1920, 1080));
        let aspect = vw as f32 / vh.max(1) as f32;
        let pad = 24.0;
        let avail = r.shrink(pad);
        let (w, h) = if avail.width() / avail.height() > aspect {
            (avail.height() * aspect, avail.height())
        } else {
            (avail.width(), avail.width() / aspect)
        };
        let area = Rect::from_center_size(r.center(), vec2(w, h));
        let cw = area.width() / cols as f32;
        let ch = area.height() / rows as f32;
        let max = res.cells.iter().map(|c| c.n).max().unwrap_or(1).max(1) as f32;
        let p = ui.painter_at(area);
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let mut hover: Option<(usize, usize)> = None;
        for row in 0..rows {
            for col in 0..cols {
                let cell = (row * cols + col) as i64;
                let n = res.cells.iter().find(|c| c.cell == cell).map(|c| c.n).unwrap_or(0);
                let rc = Rect::from_min_size(area.min + vec2(col as f32 * cw, row as f32 * ch), vec2(cw, ch));
                let t = (n as f32 / max).clamp(0.0, 1.0);
                let col_c = if n == 0 { BG1 } else { heat(t) };
                p.rect_filled(rc.shrink(0.5), 0.0, col_c);
                if n > 0 && cw >= 14.0 && ch >= 14.0 {
                    p.text(rc.center(), Align2::CENTER_CENTER, fmt_compact(n), FontId::proportional((ch * 0.3).clamp(7.0, 12.0)), if t > 0.5 { Color32::from_rgb(20, 22, 25) } else { TEXT });
                }
                if let Some(pp) = ptr {
                    if rc.contains(pp) { hover = Some((col, row)); }
                }
            }
        }
        p.rect_stroke(area, 0.0, st(BG3));
        for c in (0..cols).step_by(8) {
            let x = area.min.x + c as f32 * cw;
            p.line_segment([pos2(x, area.min.y), pos2(x, area.max.y)], st(BG2));
        }
        for rr in (0..rows).step_by(6) {
            let y = area.min.y + rr as f32 * ch;
            p.line_segment([pos2(area.min.x, y), pos2(area.max.x, y)], st(BG2));
        }
        if let Some((col, row)) = hover {
            let cell = (row * cols + col) as i64;
            let n = res.cells.iter().find(|c| c.cell == cell).map(|c| c.n).unwrap_or(0);
            let txt = format!("case {col},{row} · {} clics", n);
            let gw = ui.fonts(|f| f.layout_no_wrap(txt.clone(), FontId::proportional(11.0), TEXT).size().x) + 12.0;
            let lr = Rect::from_min_size(pos2(area.min.x, area.max.y + 4.0), vec2(gw, 18.0));
            p.rect_filled(lr, 0.0, BG2);
            p.rect_stroke(lr, 0.0, st(ACCENT));
            p.text(lr.center(), Align2::CENTER_CENTER, txt, FontId::proportional(11.0), TEXT);
        }
        let total: i64 = res.cells.iter().map(|c| c.n).sum();
        ui.painter().text(pos2(r.min.x + 8.0, r.min.y + 8.0), Align2::LEFT_TOP, format!("{} clics", fmt_int(total)), FontId::proportional(13.0), TEXT);
    }
}

fn heat(t: f32) -> Color32 {
    let stops = [(0.0_f32, [40.0_f32, 44.0, 74.0]), (0.25, [44.0, 84.0, 160.0]), (0.5, [0.0, 170.0, 205.0]), (0.75, [250.0, 205.0, 70.0]), (1.0, [245.0, 90.0, 60.0])];
    let t = t.clamp(0.0, 1.0);
    for i in 0..stops.len() - 1 {
        let (a, b) = (stops[i], stops[i + 1]);
        if t <= b.0 {
            let f = (t - a.0) / (b.0 - a.0);
            let c = |j: usize| (a.1[j] + (b.1[j] - a.1[j]) * f) as u8;
            return Color32::from_rgb(c(0), c(1), c(2));
        }
    }
    Color32::from_rgb(245, 90, 60)
}
fn fmt_compact(n: i64) -> String {
    if n < 1000 { n.to_string() }
    else if n < 1_000_000 { let v = n as f64 / 1000.0; if v < 10.0 { format!("{:.1}k", v) } else { format!("{:.0}k", v) } }
    else { format!("{:.1}M", n as f64 / 1.0e6) }
}
fn fmt_int(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() { if i > 0 && i % 3 == 0 { out.push(' '); } out.push(c); }
    format!("{}{}", if n < 0 { "-" } else { "" }, out.chars().rev().collect::<String>())
}
