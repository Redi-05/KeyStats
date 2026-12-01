//! Onglet Souris : heatmap des clics (grille 128x72, anciennes données incluses) + panneau de stats.
//! Interactions : survol (stats de la case), drag = sélection d'une zone, Ctrl = multi-sélection,
//! clic sur la case sélectionnée / zone vide / Échap / clic droit = désélection.
use crate::data::AppMeta;
use crate::icons::Icon;
use crate::keydata::{self, HeatResult, MMsg, MReq, StatsResult};
use crate::theme::*;
use crate::ui_extra::combo;
use crate::widgets::{icon_toggle, H};
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Id, Rect, Stroke, Ui};
use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{Receiver, Sender};
use std::time::{Duration, Instant};

const SCALES: [&str; 4] = ["Linéaire", "Logarithmique", "Racine carrée", "Par rang"];
const BTN_LABELS: [&str; 4] = ["Tous les clics", "Clic gauche", "Clic droit", "Clic milieu"];
const RH: f32 = 19.0;

pub struct MouseEnv<'a> {
    pub period: (i64, i64),
    pub empty: bool,
    pub data_range: (i64, i64),
    pub hidden: &'a HashSet<i64>,
    pub apps: &'a HashMap<i64, AppMeta>,
    pub colors: &'a HashMap<i64, Color32>,
}

struct Press { anchor: (usize, usize), base: HashSet<i64>, moved: bool, ctrl: bool }

pub struct Mouse {
    tx: Sender<MReq>,
    rx: Receiver<MMsg>,
    heat: Option<HeatResult>,
    stats: Option<StatsResult>,
    last_hq: Option<((i64, i64), Vec<i64>, u8)>,
    last_sq: Option<((i64, i64), Vec<i64>, u8, Vec<i64>)>,
    last_send: Instant,
    last_full: Instant,
    btn: u8,
    scale: usize,
    filter_mode: bool,
    sel: HashSet<i64>,
    press: Option<Press>,
}

impl Mouse {
    pub fn new(ctx: egui::Context, path: std::path::PathBuf) -> Self {
        let (tx, rx) = keydata::spawn_mouse(path, ctx);
        Self {
            tx, rx, heat: None, stats: None, last_hq: None, last_sq: None,
            last_send: Instant::now() - Duration::from_secs(10), last_full: Instant::now(),
            btn: 0, scale: 2, filter_mode: false, sel: HashSet::new(), press: None,
        }
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m { MMsg::Heat(h) => self.heat = Some(h), MMsg::Stats(s) => self.stats = Some(s) }
        }
    }

    pub fn ui(&mut self, ui: &mut Ui, r: Rect, env: &MouseEnv) {
        let ctx = ui.ctx().clone();
        self.poll();
        if self.last_full.elapsed() > Duration::from_secs(60) {
            self.last_hq = None;
            self.last_sq = None;
            self.last_full = Instant::now();
        }

        // période = sélection de la frise ∩ frise visible (comme l'onglet clavier)
        let (from, to) = if env.empty { (0, 1) } else {
            let f = env.period.0.max(env.data_range.0);
            let mut t = env.period.1.min(env.data_range.1 + 60);
            if t <= f { t = f + 60; }
            (f, t)
        };
        let mut hid: Vec<i64> = env.hidden.iter().copied().collect();
        hid.sort();
        let ready = self.last_send.elapsed() >= Duration::from_millis(120);
        let hq = ((from, to), hid.clone(), self.btn);
        let hchanged = self.last_hq.as_ref() != Some(&hq);
        if hchanged && ready {
            let _ = self.tx.send(MReq::Heat { from, to, hidden: hid.clone(), btn: self.btn });
            self.last_hq = Some(hq);
            self.last_send = Instant::now();
        } else if hchanged { ctx.request_repaint_after(Duration::from_millis(130)); }

        // géométrie (mêmes proportions que l'onglet clavier)
        let panel_w = (r.width() * 0.34).clamp(300.0, 520.0);
        let main = Rect::from_min_max(r.min, pos2(r.max.x - panel_w - 10.0, r.max.y));
        let panel = Rect::from_min_max(pos2(r.max.x - panel_w, r.min.y), r.max);
        let aside = Rect::from_min_max(pos2(main.min.x, main.min.y + 38.0), main.max);
        let fb = Rect::from_min_size(pos2(main.max.x - H - 8.0, main.min.y + 8.0), vec2(H, H));
        let sb = Rect::from_min_size(pos2(fb.min.x - 8.0 - 150.0, fb.min.y), vec2(150.0, H));
        let abtn = |i: usize| Rect::from_min_size(pos2(fb.max.x - 108.0, fb.max.y + 6.0 + i as f32 * (H + 4.0)), vec2(108.0, H));
        let mut btn_rects = vec![fb, sb];
        if self.filter_mode { for i in 0..4 { btn_rects.push(abtn(i)); } }

        ui.painter().rect_filled(main, 0.0, BG0);

        let Some((cols, rows, screen, dense, legacy)) = self.heat.as_ref().map(|h| {
            let (cols, rows) = (h.grid.0.max(1) as usize, h.grid.1.max(1) as usize);
            let mut dense = vec![0i64; cols * rows];
            let mut legacy = vec![false; cols * rows];
            for c in &h.cells {
                if c.cell >= 0 && (c.cell as usize) < dense.len() { dense[c.cell as usize] = c.n; legacy[c.cell as usize] = c.legacy; }
            }
            (cols, rows, h.screen, dense, legacy)
        }) else {
            ui.painter().text(main.center(), Align2::CENTER_CENTER, "chargement…", FontId::proportional(14.0), TEXT_DIM);
            return;
        };

        // carte : proportions de l'écran, bords alignés sur des pixels entiers (pas de coutures entre cases)
        let (vw, vh) = screen.unwrap_or((1920, 1080));
        let aspect = vw as f32 / vh.max(1) as f32;
        let avail = Rect::from_min_max(pos2(aside.min.x + 12.0, aside.min.y + 4.0), pos2(aside.max.x - 12.0, aside.max.y - 12.0));
        let (w, h) = if avail.width() / avail.height().max(1.0) > aspect {
            (avail.height() * aspect, avail.height())
        } else {
            (avail.width(), avail.width() / aspect)
        };
        let area = Rect::from_min_size(
            pos2((avail.center().x - w / 2.0).round(), (avail.center().y - h / 2.0).round()),
            vec2(w.round().max(1.0), h.round().max(1.0)),
        );
        let xs: Vec<f32> = (0..=cols).map(|c| (area.min.x + area.width() * c as f32 / cols as f32).round()).collect();
        let ys: Vec<f32> = (0..=rows).map(|c| (area.min.y + area.height() * c as f32 / rows as f32).round()).collect();
        let cell_rect = |col: usize, row: usize| Rect::from_min_max(pos2(xs[col], ys[row]), pos2(xs[col + 1], ys[row + 1]));
        let cell_at = |pp: egui::Pos2| -> (usize, usize) {
            let col = xs.partition_point(|x| *x <= pp.x).saturating_sub(1).min(cols - 1);
            let row = ys.partition_point(|y| *y <= pp.y).saturating_sub(1).min(rows - 1);
            (col, row)
        };
        let (sx, sy) = ((cols / 64).max(1), (rows / 36).max(1));

        // interactions
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let (pressed, down, ctrl, esc, sec) = ctx.input(|i| (
            i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers.ctrl || i.modifiers.command,
            i.key_pressed(egui::Key::Escape), i.pointer.button_pressed(egui::PointerButton::Secondary),
        ));
        let on_btn = ptr.map_or(false, |pp| btn_rects.iter().any(|b| b.contains(pp)));
        let over_map = ui.rect_contains_pointer(area) && !on_btn;
        let in_aside = ui.rect_contains_pointer(aside) && !on_btn;
        if esc || (sec && in_aside) { self.sel.clear(); self.press = None; }
        if pressed && over_map {
            if let Some(pp) = ptr {
                self.press = Some(Press {
                    anchor: cell_at(pp), base: if ctrl { self.sel.clone() } else { HashSet::new() }, moved: false, ctrl,
                });
            }
        } else if pressed && in_aside { self.sel.clear(); }
        if let Some(pr) = self.press.as_mut() {
            if down {
                if let Some(pp) = ptr {
                    let cur = cell_at(pp);
                    if cur != pr.anchor { pr.moved = true; }
                    if pr.moved {
                        let mut s = pr.base.clone();
                        s.extend(rect_cells(pr.anchor, cur, cols, rows, &legacy, sx, sy));
                        self.sel = s;
                    }
                }
            } else {
                if !pr.moved {
                    let blk = block_cells(pr.anchor.0, pr.anchor.1, cols, rows, &legacy, sx, sy);
                    if pr.ctrl {
                        let mut s = pr.base.clone();
                        if blk.iter().all(|c| s.contains(c)) { for c in &blk { s.remove(c); } } else { s.extend(blk); }
                        self.sel = s;
                    } else if self.sel == blk { self.sel.clear(); } else { self.sel = blk; }
                }
                self.press = None;
            }
        }
        if self.press.as_ref().map_or(false, |p| p.moved) { ctx.set_cursor_icon(CursorIcon::Crosshair); }

        let hover_blk = if over_map { ptr.map(|pp| { let (c, rw) = cell_at(pp); block_of(c, rw, cols, &legacy, sx, sy) }) } else { None };

        // cases dont on affiche les stats : sélection, sinon case survolée, sinon tout
        let mut shown: Vec<i64> = if !self.sel.is_empty() { self.sel.iter().copied().collect() }
            else if let Some((c0, r0, _, _)) = hover_blk { block_cells(c0, r0, cols, rows, &legacy, sx, sy).into_iter().collect() }
            else { vec![] };
        shown.sort();
        let sq = ((from, to), hid.clone(), self.btn, shown.clone());
        let schanged = self.last_sq.as_ref() != Some(&sq);
        let new_shown = self.last_sq.as_ref().map_or(true, |d| d.3 != shown);
        if schanged && (ready || new_shown) {
            let _ = self.tx.send(MReq::Stats { from, to, hidden: hid.clone(), btn: self.btn, cells: shown.clone() });
            self.last_sq = Some(sq);
        } else if schanged { ctx.request_repaint_after(Duration::from_millis(130)); }

        // heatmap
        let max = dense.iter().copied().max().unwrap_or(0);
        let mut sorted: Vec<i64> = dense.iter().copied().filter(|n| *n > 0).collect();
        sorted.sort();
        let p = ui.painter_at(main);
        p.rect_filled(area, 0.0, BG1);
        for (i, &n) in dense.iter().enumerate() {
            if n == 0 { continue; }
            p.rect_filled(cell_rect(i % cols, i / cols), 0.0, heat(norm(self.scale, n, max, &sorted)));
        }
        p.rect_stroke(area, 0.0, st(BG3));

        // sélection : surlignage bleu translucide + un seul contour autour de la zone (pas autour de chaque case)
        if !self.sel.is_empty() {
            let fill = Color32::from_rgba_unmultiplied(0, 204, 255, 60);
            for row in 0..rows {
                let mut c = 0;
                while c < cols {
                    if self.sel.contains(&((row * cols + c) as i64)) {
                        let start = c;
                        while c < cols && self.sel.contains(&((row * cols + c) as i64)) { c += 1; }
                        p.rect_filled(Rect::from_min_max(pos2(xs[start], ys[row]), pos2(xs[c], ys[row + 1])), 0.0, fill);
                    } else { c += 1; }
                }
            }
            let stroke = Stroke::new(2.0_f32, ACCENT_HI);
            let has = |c: i64, rw: i64| -> bool {
                c >= 0 && rw >= 0 && (c as usize) < cols && (rw as usize) < rows && self.sel.contains(&(rw * (cols as i64) + c))
            };
            for &cell in &self.sel {
                let (c, rw) = ((cell as usize % cols) as i64, (cell as usize / cols) as i64);
                let rc = cell_rect(c as usize, rw as usize);
                if !has(c, rw - 1) { p.line_segment([rc.left_top(), rc.right_top()], stroke); }
                if !has(c, rw + 1) { p.line_segment([rc.left_bottom(), rc.right_bottom()], stroke); }
                if !has(c - 1, rw) { p.line_segment([rc.left_top(), rc.left_bottom()], stroke); }
                if !has(c + 1, rw) { p.line_segment([rc.right_top(), rc.right_bottom()], stroke); }
            }
        }
        // case survolée (pour l'ancien données : le bloc 2x2 d'origine)
        if let Some((c0, r0, bw, bh)) = hover_blk {
            let a = cell_rect(c0, r0);
            let b = cell_rect((c0 + bw - 1).min(cols - 1), (r0 + bh - 1).min(rows - 1));
            p.rect_stroke(Rect::from_min_max(a.min, b.max), 0.0, Stroke::new(1.5_f32, Color32::WHITE));
        }

        // légende en haut à gauche (comme le clavier)
        let (lx, ly, lw) = (main.min.x + 8.0, main.min.y + 8.0, 180.0_f32);
        for i in 0..60 {
            let x = lx + lw * i as f32 / 60.0;
            p.rect_filled(Rect::from_min_size(pos2(x, ly), vec2(lw / 60.0 + 0.6, 10.0)), 0.0, heat(i as f32 / 59.0));
        }
        let lf = FontId::proportional(10.0);
        p.text(pos2(lx, ly + 13.0), Align2::LEFT_TOP, "0", lf.clone(), TEXT_DIM);
        p.text(pos2(lx + lw / 2.0, ly + 13.0), Align2::CENTER_TOP, fmt_compact(unnorm(self.scale, 0.5, max, &sorted)), lf.clone(), TEXT_DIM);
        p.text(pos2(lx + lw, ly + 13.0), Align2::RIGHT_TOP, fmt_compact(max), lf, TEXT_DIM);

        // échelle (menu déroulant) et filtre de bouton, en haut à droite
        combo(ui, Id::new("mouse_scale"), sb, &SCALES, &mut self.scale);
        if icon_toggle(ui, Id::new("mouse_filter"), fb, Icon::Filter, "Filtrer par bouton", self.filter_mode) {
            self.filter_mode = !self.filter_mode;
        }
        if self.filter_mode {
            for i in 0..4 {
                if flat_opt(ui, Id::new(("mouse_btn", i)), abtn(i), BTN_LABELS[i], self.btn == i as u8) { self.btn = i as u8; }
            }
        }

        // panneau de stats
        let (title, sub) = if !self.sel.is_empty() { ("Sélection".to_string(), format!("{} cases", self.sel.len())) }
            else if let Some((c0, r0, _, _)) = hover_blk { ("Case".to_string(), format!("{} · {}", c0, r0)) }
            else { ("Statistiques globales".to_string(), String::new()) };
        panel_ui(&ui.painter_at(panel), panel, &title, &sub, self.stats.as_ref(), env, shown.is_empty());
    }
}

fn flat_opt(ui: &mut Ui, id: Id, rect: Rect, label: &str, active: bool) -> bool {
    let r = ui.interact(rect, id, egui::Sense::click());
    let col = edge(ui.ctx(), id, rect, r.hovered() || active);
    ui.painter().rect_filled(rect, 0.0, if active { Color32::from_rgb(0, 62, 80) } else { BG0 });
    ui.painter().rect_stroke(rect, 0.0, st(col));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), TEXT);
    r.clicked()
}

// ---------- blocs (les anciennes données forment des blocs 2x2 : survol et sélection les prennent entiers) ----------
fn block_of(col: usize, row: usize, cols: usize, legacy: &[bool], sx: usize, sy: usize) -> (usize, usize, usize, usize) {
    if legacy[row * cols + col] { (col - col % sx, row - row % sy, sx, sy) } else { (col, row, 1, 1) }
}

fn block_cells(col: usize, row: usize, cols: usize, rows: usize, legacy: &[bool], sx: usize, sy: usize) -> HashSet<i64> {
    let (c0, r0, bw, bh) = block_of(col, row, cols, legacy, sx, sy);
    let mut s = HashSet::new();
    for r in r0..(r0 + bh).min(rows) { for c in c0..(c0 + bw).min(cols) { s.insert((r * cols + c) as i64); } }
    s
}

fn rect_cells(a: (usize, usize), b: (usize, usize), cols: usize, rows: usize, legacy: &[bool], sx: usize, sy: usize) -> HashSet<i64> {
    let (c0, c1) = (a.0.min(b.0), a.0.max(b.0));
    let (r0, r1) = (a.1.min(b.1), a.1.max(b.1));
    let mut s = HashSet::new();
    for r in r0..=r1 { for c in c0..=c1 { s.extend(block_cells(c, r, cols, rows, legacy, sx, sy)); } }
    s
}

// ---------- panneau de stats ----------
fn head(p: &egui::Painter, x0: f32, y: &mut f32, title: &str) {
    *y += 8.0;
    p.text(pos2(x0, *y), Align2::LEFT_TOP, title, FontId::proportional(11.0), TEXT_DIM);
    *y += 16.0;
}

fn bar_row(p: &egui::Painter, x0: f32, x1: f32, y: &mut f32, label: &str, value: String, frac: f32, fill: Color32) {
    let r = Rect::from_min_max(pos2(x0, *y), pos2(x1, *y + RH));
    p.rect_filled(r, 0.0, BG2);
    if frac > 0.0 { p.rect_filled(Rect::from_min_max(r.min, pos2(r.min.x + r.width() * frac.clamp(0.0, 1.0), r.max.y)), 0.0, fill); }
    p.text(pos2(x0 + 6.0, *y + RH / 2.0), Align2::LEFT_CENTER, label, FontId::proportional(12.0), TEXT);
    p.text(pos2(x1 - 6.0, *y + RH / 2.0), Align2::RIGHT_CENTER, value, FontId::proportional(12.0), TEXT);
    *y += RH + 1.0;
}

fn kv_row(p: &egui::Painter, x0: f32, x1: f32, y: &mut f32, label: &str, value: String) {
    let r = Rect::from_min_max(pos2(x0, *y), pos2(x1, *y + RH));
    p.rect_filled(r, 0.0, BG2);
    p.text(pos2(x0 + 6.0, *y + RH / 2.0), Align2::LEFT_CENTER, label, FontId::proportional(12.0), TEXT_DIM);
    p.text(pos2(x1 - 6.0, *y + RH / 2.0), Align2::RIGHT_CENTER, value, FontId::proportional(12.0), TEXT);
    *y += RH + 1.0;
}

fn panel_ui(p: &egui::Painter, rect: Rect, title: &str, sub: &str, stats: Option<&StatsResult>, env: &MouseEnv, show_press: bool) {
    let (x0, x1) = (rect.min.x + 10.0, rect.max.x - 10.0);
    let bottom = rect.max.y - 8.0;
    let mut y = rect.min.y + 10.0;
    let tr = p.text(pos2(x0, y), Align2::LEFT_TOP, title, FontId::proportional(19.0), TEXT);
    if !sub.is_empty() { p.text(pos2(tr.max.x + 8.0, y + 8.0), Align2::LEFT_TOP, sub, FontId::proportional(10.0), TEXT_DIM); }
    y += 30.0;
    let Some(s) = stats else {
        p.text(pos2(x0, y), Align2::LEFT_TOP, "chargement…", FontId::proportional(12.0), TEXT_DIM);
        return;
    };
    p.text(pos2(x0, y), Align2::LEFT_TOP, fmt_int(s.total), FontId::proportional(28.0), ACCENT);
    y += 38.0;
    let per_day = if s.span >= 86400 { format!(" · {} / j", fmt_int(s.total * 86400 / s.span.max(1))) } else { String::new() };
    p.text(pos2(x0, y), Align2::LEFT_TOP, format!("{}{}", fmt_span(s.span), per_day), FontId::proportional(11.0), TEXT_DIM);
    y += 20.0;

    let teal = mix(BG2, ACCENT, 0.4);
    if !s.apps.is_empty() && y < bottom - 40.0 {
        head(p, x0, &mut y, "Logiciels");
        let max = s.apps.iter().map(|(_, n)| *n).max().unwrap_or(1).max(1);
        for (id, n) in &s.apps {
            if y > bottom - RH { break; }
            let name = env.apps.get(id).map(|a| a.name.clone()).unwrap_or_else(|| format!("#{id}"));
            let color = env.colors.get(id).copied().unwrap_or(ACCENT);
            bar_row(p, x0, x1, &mut y, &name, fmt_int(*n), *n as f32 / max as f32, mix(BG2, color, 0.55));
        }
    }
    let get = |k: &str| s.buttons.iter().find(|(b, _)| b == k).map(|(_, n)| *n).unwrap_or(0);
    let clicks: Vec<(&str, i64)> = [("Gauche", "L"), ("Droit", "R"), ("Molette", "M"), ("Préc.", "X1"), ("Suiv.", "X2"), ("Ancien", "A")]
        .iter().map(|(l, k)| (*l, get(k))).filter(|(_, n)| *n > 0).collect();
    let wheel: Vec<(&str, i64)> = [("Haut", "WU"), ("Bas", "WD"), ("Gauche", "WL"), ("Droite", "WR")]
        .iter().map(|(l, k)| (*l, get(k))).filter(|(_, n)| *n > 0).collect();
    for (title, rows) in [("Boutons", &clicks), ("Molette", &wheel)] {
        if rows.is_empty() || y > bottom - 40.0 { continue; }
        head(p, x0, &mut y, title);
        let max = rows.iter().map(|(_, n)| *n).max().unwrap_or(1).max(1);
        for (label, n) in rows.iter() {
            if y > bottom - RH { break; }
            bar_row(p, x0, x1, &mut y, label, fmt_int(*n), *n as f32 / max as f32, teal);
        }
    }
    if show_press {
        if let Some((avg, total, est)) = s.press {
            if y < bottom - 3.0 * RH {
                head(p, x0, &mut y, "Durées d'appui");
                kv_row(p, x0, x1, &mut y, "Moyenne", fmt_ms(avg));
                kv_row(p, x0, x1, &mut y, "Total", format!("{}{}", fmt_ms(total), if est { " (estimé)" } else { "" }));
            }
        }
    }
}

// ---------- couleurs / échelles (mêmes que l'onglet clavier) ----------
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

fn norm(scale: usize, v: i64, max: i64, sorted: &[i64]) -> f32 {
    if v <= 0 || max <= 0 { return 0.0; }
    match scale {
        0 => v as f32 / max as f32,
        1 => (v as f32).ln_1p() / (max as f32).ln_1p(),
        2 => (v as f32 / max as f32).sqrt(),
        _ => { let i = sorted.partition_point(|x| *x < v); (i as f32 / (sorted.len().max(2) - 1) as f32).min(1.0) }
    }
}

fn unnorm(scale: usize, t: f32, max: i64, sorted: &[i64]) -> i64 {
    match scale {
        0 => (t * max as f32) as i64,
        1 => ((t * (max as f32).ln_1p()).exp() - 1.0) as i64,
        2 => (t * t * max as f32) as i64,
        _ => if sorted.is_empty() { 0 } else { sorted[((t * (sorted.len() - 1) as f32) as usize).min(sorted.len() - 1)] },
    }
}

fn fmt_int(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() { if i > 0 && i % 3 == 0 { out.push(' '); } out.push(c); }
    format!("{}{}", if n < 0 { "-" } else { "" }, out.chars().rev().collect::<String>())
}

fn fmt_compact(n: i64) -> String {
    if n < 1000 { n.to_string() }
    else if n < 1_000_000 { let v = n as f64 / 1000.0; if v < 10.0 { format!("{:.1}k", v) } else { format!("{:.0}k", v) } }
    else { format!("{:.1}M", n as f64 / 1.0e6) }
}

fn fmt_ms(ms: f64) -> String {
    if ms < 1000.0 { format!("{:.0} ms", ms) }
    else if ms < 60_000.0 { format!("{:.1} s", ms / 1000.0) }
    else if ms < 3_600_000.0 { format!("{} min {:02} s", (ms / 60_000.0) as i64, (ms / 1000.0) as i64 % 60) }
    else if ms < 86_400_000.0 { format!("{} h {:02} min", (ms / 3_600_000.0) as i64, (ms / 60_000.0) as i64 % 60) }
    else { format!("{} j {} h", (ms / 86_400_000.0) as i64, (ms / 3_600_000.0) as i64 % 24) }
}

fn fmt_span(s: i64) -> String {
    if s >= 2 * 86400 { format!("{} j", s / 86400) }
    else if s >= 3600 { format!("{} h {:02} min", s / 3600, s % 3600 / 60) }
    else { format!("{} min", (s / 60).max(1)) }
}
