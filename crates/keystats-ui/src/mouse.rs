//! Onglet Souris : heatmap des clics (grille 128x72, anciennes données incluses) + statistiques.
//! Filtre de bouton, échelle (linéaire / racine), sélection de cases au drag (Ctrl = multi-sélection).
use crate::data::AppMeta;
use crate::theme::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Id, Rect, Sense, Ui};
use std::collections::{HashMap, HashSet};

const PALETTE: [Color32; 5] = [
    Color32::from_rgb(0, 170, 205),
    Color32::from_rgb(245, 90, 60),
    Color32::from_rgb(250, 205, 70),
    Color32::from_rgb(140, 120, 230),
    Color32::from_rgb(90, 200, 130),
];

pub struct MouseEnv<'a> {
    pub period: (i64, i64),
    pub empty: bool,
    pub data_range: (i64, i64),
    pub hidden: &'a std::collections::HashSet<i64>,
    pub apps: &'a HashMap<i64, AppMeta>,
    pub colors: &'a HashMap<i64, Color32>,
}

pub struct Mouse {
    tx: std::sync::mpsc::Sender<(u64, crate::keydata::MReq)>,
    rx: std::sync::mpsc::Receiver<crate::keydata::MMsg>,
    latest: std::sync::Arc<std::sync::atomic::AtomicU64>,
    req: u64,
    result: Option<crate::keydata::MouseResult>,
    last_q: Option<((i64, i64), Vec<i64>, u8, Vec<i64>)>,
    last_send: std::time::Instant,
    btn: u8,
    sqrt: bool,
    sel: HashSet<i64>,
    drag: Option<(usize, usize)>, // case d'ancrage du drag (col, row)
}

impl Mouse {
    pub fn new(ctx: egui::Context, path: std::path::PathBuf) -> Self {
        let latest = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let (tx, rx) = crate::keydata::spawn_mouse(path, ctx, latest.clone());
        Self {
            tx, rx, latest, req: 0, result: None, last_q: None,
            last_send: std::time::Instant::now() - std::time::Duration::from_secs(10),
            btn: 0, sqrt: true, sel: HashSet::new(), drag: None,
        }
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
        ui.painter().rect_filled(r, 0.0, BG0);

        let side_w = 270.0;
        let side = Rect::from_min_max(pos2(r.max.x - side_w, r.min.y), r.max);
        let main = Rect::from_min_max(r.min, pos2(side.min.x - 12.0, r.max.y));

        // barre d'outils : filtre de bouton + échelle (menu déroulant, comme l'onglet clavier)
        let (mut x, y) = (main.min.x, main.min.y);
        for (label, b) in [("Tous", 0u8), ("Gauche", 1), ("Droit", 2), ("Milieu", 3)] {
            if pill(ui, &mut x, y, label, self.btn == b, label) { self.btn = b; }
        }
        x += 12.0;
        egui::ComboBox::from_id_salt("mouse_scale")
            .selected_text(if self.sqrt { "Racine" } else { "Linéaire" })
            .width(110.0)
            .show_ui(ui, |ui| {
                ui.selectable_value(&mut self.sqrt, false, "Linéaire");
                ui.selectable_value(&mut self.sqrt, true, "Racine");
            });

        // requête (période, logiciels masqués, bouton, cases sélectionnées)
        let (from, to) = if env.empty { (0, 1) } else {
            let f = env.period.0.max(env.data_range.0);
            let mut t = env.period.1.min(env.data_range.1 + 60);
            if t <= f { t = f + 60; }
            (f, t)
        };
        let mut hid: Vec<i64> = env.hidden.iter().copied().collect();
        hid.sort();
        let mut sel: Vec<i64> = self.sel.iter().copied().collect();
        sel.sort();
        let q = ((from, to), hid.clone(), self.btn, sel.clone());
        let changed = self.last_q.as_ref() != Some(&q);
        let ready = self.last_send.elapsed() >= std::time::Duration::from_millis(120);
        if changed && ready {
            self.send(crate::keydata::MReq::Cells { from, to, hidden: hid, btn: self.btn, cells: sel });
            self.last_q = Some(q);
            self.last_send = std::time::Instant::now();
        } else if changed { ctx.request_repaint_after(std::time::Duration::from_millis(130)); }

        let Some(res) = &self.result else {
            ui.painter().text(r.center(), Align2::CENTER_CENTER, "chargement…", FontId::proportional(14.0), TEXT_DIM);
            return;
        };

        // heatmap
        let (cols, rows) = (res.grid.0.max(1) as usize, res.grid.1.max(1) as usize);
        let (vw, vh) = res.screen.unwrap_or((1920, 1080));
        let aspect = vw as f32 / vh.max(1) as f32;
        let map_r = Rect::from_min_max(pos2(main.min.x, y + 32.0), pos2(main.max.x, main.max.y - 8.0));
        let avail = map_r.shrink(2.0);
        let (w, h) = if avail.width() / avail.height().max(1.0) > aspect {
            (avail.height() * aspect, avail.height())
        } else {
            (avail.width(), avail.width() / aspect)
        };
        let area = Rect::from_center_size(map_r.center(), vec2(w.max(1.0), h.max(1.0)));
        let (cw, ch) = (area.width() / cols as f32, area.height() / rows as f32);

        let mut dense = vec![0i64; cols * rows];
        for c in &res.cells { if c.cell >= 0 && (c.cell as usize) < dense.len() { dense[c.cell as usize] = c.n; } }
        let located: i64 = dense.iter().sum();
        let max = dense.iter().copied().max().unwrap_or(1).max(1) as f32;
        let scale = |n: i64| -> f32 {
            let t = (n as f32 / max).clamp(0.0, 1.0);
            if self.sqrt { t.sqrt() } else { t }
        };

        let p = ui.painter_at(area);
        p.rect_filled(area, 0.0, BG1);
        for (i, &n) in dense.iter().enumerate() {
            if n == 0 { continue; }
            let (col, row) = (i % cols, i / cols);
            let rc = Rect::from_min_size(area.min + vec2(col as f32 * cw, row as f32 * ch), vec2(cw, ch));
            p.rect_filled(rc, 0.0, heat(scale(n)));
        }
        p.rect_stroke(area, 0.0, st(BG3));

        // interaction : survol, drag de sélection, Ctrl+clic multi-sélection
        let resp = ui.interact(area, Id::new("mouse_map"), Sense::click_and_drag());
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let cell_at = |pp: egui::Pos2| -> Option<(usize, usize)> {
            if !area.contains(pp) { return None; }
            let col = (((pp.x - area.min.x) / cw) as usize).min(cols - 1);
            let row = (((pp.y - area.min.y) / ch) as usize).min(rows - 1);
            Some((col, row))
        };
        let ctrl = ctx.input(|i| i.modifiers.ctrl);
        if resp.dragged() {
            if let (Some(a), Some(cur)) = (self.drag, ptr.and_then(cell_at)) {
                self.sel = rect_cells(a, cur, cols, rows);
            }
            ctx.request_repaint();
        } else if resp.drag_stopped() {
            self.drag = None;
        } else if resp.clicked() {
            if let Some(c) = ptr.and_then(cell_at) {
                let cell = (c.1 * cols + c.0) as i64;
                if ctrl { if self.sel.contains(&cell) { self.sel.remove(&cell); } else { self.sel.insert(cell); } }
                else { self.sel.clear(); self.sel.insert(cell); }
                self.drag = Some(c);
            }
        } else if resp.drag_started() {
            if let Some(c) = ptr.and_then(cell_at) {
                let cell = (c.1 * cols + c.0) as i64;
                if ctrl {
                    if self.sel.contains(&cell) { self.sel.remove(&cell); } else { self.sel.insert(cell); }
                } else { self.sel.clear(); self.sel.insert(cell); }
                self.drag = Some(c);
            }
        }
        if self.drag.is_some() { ctx.set_cursor_icon(CursorIcon::Crosshair); }

        // carré de survol
        if let Some(pp) = ptr.filter(|pp| area.contains(*pp)) {
            if let Some((col, row)) = cell_at(pp) {
                let rc = Rect::from_min_size(area.min + vec2(col as f32 * cw, row as f32 * ch), vec2(cw, ch));
                p.rect_stroke(rc.expand(1.0), 0.0, st(Color32::WHITE));
            }
        }
        // contour de la sélection
        if !self.sel.is_empty() {
            for &cell in &self.sel {
                let (col, row) = ((cell as usize) % cols, (cell as usize) / cols);
                let rc = Rect::from_min_size(area.min + vec2(col as f32 * cw, row as f32 * ch), vec2(cw, ch));
                p.rect_stroke(rc, 0.0, st(ACCENT));
            }
        }
        if located == 0 {
            ui.painter().text(area.center(), Align2::CENTER_CENTER, "Aucun clic", FontId::proportional(14.0), TEXT_DIM);
        }

        // légende : dégradé de 0 à max
        let ly = main.max.y - 12.0;
        let lw = 120.0_f32.min(main.width() * 0.3);
        for i in 0..40 {
            let a = main.min.x + 16.0 + lw * i as f32 / 40.0;
            ui.painter().rect_filled(Rect::from_min_size(pos2(a, ly - 4.0), vec2(lw / 40.0 + 0.5, 8.0)), 0.0, heat(i as f32 / 39.0));
        }
        ui.painter().text(pos2(main.min.x + 16.0 + lw + 8.0, ly), Align2::LEFT_CENTER, format!("{}", fmt_int(max as i64)), FontId::proportional(11.0), TEXT_DIM);

        side_panel(ui.painter(), side, res, env, located, &self.sel);
    }
}

fn rect_cells(a: (usize, usize), b: (usize, usize), cols: usize, rows: usize) -> HashSet<i64> {
    let (c0, c1) = (a.0.min(b.0), a.0.max(b.0));
    let (r0, r1) = (a.1.min(b.1), a.1.max(b.1));
    let mut out = HashSet::new();
    for r in r0..=r1.min(rows - 1) {
        for c in c0..=c1.min(cols - 1) { out.insert((r * cols + c) as i64); }
    }
    out
}

fn side_panel(p: &egui::Painter, side: Rect, res: &crate::keydata::MouseResult, env: &MouseEnv, _located: i64, sel: &HashSet<i64>) {
    p.rect_filled(side, 0.0, BG1);
    p.rect_stroke(side, 0.0, st(BG3));
    let (x0, x1) = (side.min.x + 14.0, side.max.x - 14.0);
    let bottom = side.max.y - 10.0;
    let mut y = side.min.y + 12.0;

    p.text(pos2(x0, y), Align2::LEFT_TOP, "CLICS", FontId::proportional(11.0), TEXT_DIM);
    y += 16.0;
    p.text(pos2(x0, y), Align2::LEFT_TOP, fmt_int(res.total), FontId::proportional(30.0), TEXT);
    y += 38.0;
    let per_day = if res.span >= 86400 { format!(" · {} / j", fmt_int(res.total * 86400 / res.span.max(1))) } else { String::new() };
    p.text(pos2(x0, y), Align2::LEFT_TOP, format!("{}{}", fmt_span(res.span), per_day), FontId::proportional(12.0), TEXT_DIM);
    y += 18.0;
    if let Some(avg) = res.avg_press_ms {
        p.text(pos2(x0, y), Align2::LEFT_TOP, format!("durée moy. {:.0} ms", avg), FontId::proportional(12.0), TEXT_DIM);
        y += 18.0;
    }
    if !sel.is_empty() {
        p.text(pos2(x0, y), Align2::LEFT_TOP, format!("{} case(s)", sel.len()), FontId::proportional(12.0), ACCENT);
        y += 18.0;
    }
    y += 10.0;

    let get = |k: &str| res.buttons.iter().find(|(b, _)| b == k).map(|(_, n)| *n).unwrap_or(0);
    let clicks: Vec<(&str, i64)> = [("Gauche", "L"), ("Droit", "R"), ("Molette", "M"), ("Préc.", "X1"), ("Suiv.", "X2")]
        .iter().map(|(l, k)| (*l, get(k))).filter(|(_, n)| *n > 0).collect();
    let wheel: Vec<(&str, i64)> = [("Haut", "WU"), ("Bas", "WD"), ("Gauche", "WL"), ("Droite", "WR")]
        .iter().map(|(l, k)| (*l, get(k))).filter(|(_, n)| *n > 0).collect();

    for (title, rows, base) in [("BOUTONS", &clicks, res.total), ("MOLETTE", &wheel, wheel.iter().map(|(_, n)| *n).sum::<i64>())] {
        if rows.is_empty() || y > bottom - 40.0 { continue; }
        p.text(pos2(x0, y), Align2::LEFT_TOP, title, FontId::proportional(11.0), TEXT_DIM);
        y += 18.0;
        let max = rows.iter().map(|(_, n)| *n).max().unwrap_or(1).max(1);
        for (i, (label, n)) in rows.iter().enumerate() {
            if y > bottom - 30.0 { break; }
            bar_row(p, x0, x1, y, label, *n, max, base, PALETTE[i % PALETTE.len()]);
            y += 30.0;
        }
        y += 10.0;
    }

    if !res.apps.is_empty() && y < bottom - 40.0 {
        p.text(pos2(x0, y), Align2::LEFT_TOP, "LOGICIELS", FontId::proportional(11.0), TEXT_DIM);
        y += 18.0;
        let max = res.apps.iter().map(|(_, n)| *n).max().unwrap_or(1).max(1);
        for (id, n) in &res.apps {
            if y > bottom - 30.0 { break; }
            let name = env.apps.get(id).map(|a| a.name.clone()).unwrap_or_else(|| format!("#{id}"));
            let color = env.colors.get(id).copied().unwrap_or(ACCENT);
            bar_row(p, x0, x1, y, &name, *n, max, res.total, color);
            y += 30.0;
        }
    }
}

fn bar_row(p: &egui::Painter, x0: f32, x1: f32, y: f32, label: &str, n: i64, max: i64, base: i64, color: Color32) {
    let share = if base > 0 { n as f64 * 100.0 / base as f64 } else { 0.0 };
    p.text(pos2(x0, y), Align2::LEFT_TOP, label, FontId::proportional(12.0), TEXT);
    p.text(pos2(x1, y), Align2::RIGHT_TOP, format!("{} · {:.0} %", fmt_int(n), share), FontId::proportional(12.0), TEXT_DIM);
    let track = Rect::from_min_size(pos2(x0, y + 18.0), vec2(x1 - x0, 5.0));
    p.rect_filled(track, 2.0, BG2);
    let w = (track.width() * n as f32 / max.max(1) as f32).max(2.0);
    p.rect_filled(Rect::from_min_size(track.min, vec2(w, 5.0)), 2.0, color);
}

fn pill(ui: &mut Ui, x: &mut f32, y: f32, label: &str, active: bool, id: &str) -> bool {
    let w = ui.fonts(|f| f.layout_no_wrap(label.to_string(), FontId::proportional(12.0), TEXT).size().x) + 18.0;
    let rc = Rect::from_min_size(pos2(*x, y), vec2(w, 24.0));
    let resp = ui.interact(rc, Id::new(("mouse_pill", id)), Sense::click());
    let fill = if active { mix(BG2, ACCENT, 0.35) } else if resp.hovered() { BG3 } else { BG2 };
    ui.painter().rect_filled(rc, 4.0, fill);
    ui.painter().rect_stroke(rc, 4.0, st(if active { ACCENT } else { BG3 }));
    ui.painter().text(rc.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), if active { TEXT } else { TEXT_DIM });
    if resp.hovered() { ui.ctx().set_cursor_icon(CursorIcon::PointingHand); }
    *x += w + 6.0;
    resp.clicked()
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

fn fmt_int(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() { if i > 0 && i % 3 == 0 { out.push(' '); } out.push(c); }
    format!("{}{}", if n < 0 { "-" } else { "" }, out.chars().rev().collect::<String>())
}

fn fmt_span(s: i64) -> String {
    if s >= 2 * 86400 { format!("{} j", s / 86400) }
    else if s >= 3600 { format!("{} h {:02} min", s / 3600, s % 3600 / 60) }
    else { format!("{} min", (s / 60).max(1)) }
}
