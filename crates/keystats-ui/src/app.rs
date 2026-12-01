use crate::data::{self, AppMeta, Bar, Globals, Msg, Req};
use crate::icons::Icon;
use crate::keyboard::{KbEnv, Keyboard};
use crate::mouse::{Mouse, MouseEnv};
use crate::settings;
use crate::theme::*;
use crate::timectl::*;
use crate::widgets::*;
use eframe::egui::{self, pos2, vec2, Align2, Color32, CursorIcon, FontId, Id, Margin, PointerButton, Rect, Sense, Ui};
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::PathBuf;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

const MIN_SPAN: i64 = 600;
const AXIS_W: f32 = 46.0;
const MAX_BARS: i64 = 250_000;

#[derive(Clone, Copy, PartialEq)]
enum Tab { Keyboard, Mouse }
#[derive(Clone, Copy, PartialEq)]
enum Zone { Body, Left, Right }
#[derive(Clone, Copy, PartialEq)]
enum AreaKind { Pan, Extend }

struct Sb { active: Option<Zone>, frozen: (i64, i64), view0: (i64, i64), press_x: f32, extra: f64 }
struct AreaDrag { kind: AreaKind, btn: PointerButton, press_x: f32, view0: (i64, i64), spp: f64 }
/// `fixed` : bord opposé conservé quand on étire une sélection existante en attrapant un de ses bords.
/// `degenerate` : le bord déposé est sur le même cran que l'autre bord (la sélection sera retirée au relâchement).
struct SelDrag { anchor: i64, fixed: Option<i64>, press_x: f32, active: bool, degenerate: bool }
struct SelInfo { a: i64, b: i64, keys: i64, clicks: i64, partial: bool }
struct HoverBar { t0: i64, t1: i64, apps: Vec<(i64, i64, i64)> }
struct Group { x0: f32, x1: f32, t0: i64, t1: i64, apps: Vec<(i64, i64, i64)> }
struct Seg { rect: Rect, app: i64 }
/// Barres regroupées (plusieurs barres dans un même pixel) : les valeurs de chaque logiciel sont additionnées.
struct AggBin { t1: i64, apps: HashMap<i64, (i64, i64)>, tot: i64 }
/// Ancien cache (autre durée de barre), gardé affiché pendant le rechargement pour éviter un flash vide.
struct Prev { step: Step, cache: BTreeMap<i64, Bar> }

pub struct App {
    tx: Sender<Req>,
    rx: Receiver<Msg>,
    latest: Arc<AtomicU64>,
    req: u64,
    cache_step: Option<Step>,
    confirmed: Option<(i64, i64)>,
    pending: Option<(i64, i64)>,
    loading: bool,
    cache: BTreeMap<i64, Bar>,
    prev: Option<Prev>,
    agg: BTreeMap<i64, AggBin>,
    agg_k: i64,
    agg_bin: i64,
    agg_max: i64,
    apps: HashMap<i64, AppMeta>,
    hidden: HashSet<i64>,
    pending_hidden: Vec<String>,
    hide_unchecked: bool,
    present: Vec<(i64, i64, i64)>,
    data_range: (i64, i64),
    view: (i64, i64),
    view_init: bool,
    selection: Option<(i64, i64)>,
    sel_drag: Option<SelDrag>,
    sel_info: Option<SelInfo>,
    sel_acc: f64,
    bar_sel: Sel,
    bar_limited: bool,
    snap_sel: Sel,
    tl_height: f32,
    tab: Tab,
    globals: Globals,
    error: Option<String>,
    sb: Sb,
    area_drag: Option<AreaDrag>,
    pan_target: f64,
    pan_applied: i64,
    hand: Option<bool>,
    hover_menu: Option<i64>,
    hover_menu_prev: Option<i64>,
    hl: Option<i64>,
    hover_bar: Option<HoverBar>,
    hover_time: Option<i64>,
    kb: Keyboard,
    mouse: Mouse,
    settings_path: PathBuf,
    last_saved: String,
    last_save: Instant,
    last_refresh: Instant,
}

fn fmt_int(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() { if i > 0 && i % 3 == 0 { out.push(' '); } out.push(c); }
    format!("{}{}", if n < 0 { "-" } else { "" }, out.chars().rev().collect::<String>())
}
fn fmt_axis(n: i64) -> String {
    if n < 1000 { n.to_string() }
    else if n < 1_000_000 { let v = n as f64 / 1000.0; if (v - v.round()).abs() < 0.05 { format!("{:.0}k", v) } else { format!("{:.1}k", v) } }
    else { format!("{:.1}M", n as f64 / 1.0e6) }
}
fn nice_ticks(max: i64) -> Vec<i64> {
    if max <= 0 { return vec![0]; }
    let raw = max as f64 / 4.0;
    let mag = 10f64.powf(raw.log10().floor());
    let n = raw / mag;
    let step = ((if n <= 1.0 { 1.0 } else if n <= 2.0 { 2.0 } else if n <= 5.0 { 5.0 } else { 10.0 }) * mag).max(1.0) as i64;
    let mut v = vec![];
    let mut t = 0;
    while t <= max { v.push(t); t += step; }
    v
}
fn fmt_dur(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 86400 { format!("{} j {:02} h", s / 86400, s % 86400 / 3600) }
    else if s >= 3600 { format!("{} h {:02} min", s / 3600, s % 3600 / 60) }
    else { format!("{} min {:02} s", s / 60, s % 60) }
}
fn fmt_span(s: i64) -> String {
    if s >= 2 * 86400 { format!("{} j", s / 86400) }
    else if s >= 3600 { format!("{} h {:02} min", s / 3600, s % 3600 / 60) }
    else { format!("{} min", s / 60) }
}
fn fmt_bytes(b: u64) -> String {
    if b >= 1 << 30 { format!("{:.2} Go", b as f64 / (1u64 << 30) as f64) }
    else if b >= 1 << 20 { format!("{:.1} Mo", b as f64 / (1u64 << 20) as f64) }
    else { format!("{} Ko", b / 1024) }
}
fn fmt_ts(t: i64) -> String { local_naive(t).format("%d/%m/%Y %H:%M").to_string() }
fn step_short(s: Step) -> String { format!("{}{}", s.val, s.unit.label()) }
fn step_label(s: Step) -> String { format!("{} {}", s.val, s.unit.label()) }

fn sel_to_str(s: Sel) -> String {
    match s {
        Sel::Auto => "auto".to_string(),
        Sel::Fixed(st) => format!("{}:{}", st.val, Unit::ALL.iter().position(|u| *u == st.unit).unwrap_or(0)),
    }
}
fn sel_from_str(s: &str) -> Option<Sel> {
    if s == "auto" { return Some(Sel::Auto); }
    let (v, u) = s.split_once(':')?;
    let v: i64 = v.parse().ok()?;
    let u: usize = u.parse().ok()?;
    Some(Sel::Fixed(Step::new(v.clamp(1, 999), *Unit::ALL.get(u)?)))
}

fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match (i as i32).rem_euclid(6) { 0 => (v, t, p), 1 => (q, v, p), 2 => (p, v, t), 3 => (p, q, v), 4 => (t, p, v), _ => (v, p, q) };
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}

/// Hachures diagonales (zones sans données : futur, ou avant le premier enregistrement).
fn hatch(p: &egui::Painter, r: Rect) {
    if r.width() < 1.0 || r.height() < 1.0 { return; }
    let p = p.with_clip_rect(r.intersect(p.clip_rect()));
    p.rect_filled(r, 0.0, Color32::from_white_alpha(5));
    let stroke = egui::Stroke::new(1.0_f32, Color32::from_white_alpha(22));
    let (gap, h) = (9.0_f32, r.height());
    let mut x = r.min.x - h;
    let mut guard = 0;
    while x < r.max.x && guard < 4000 {
        guard += 1;
        p.line_segment([pos2(x, r.max.y), pos2(x + h, r.min.y)], stroke);
        x += gap;
    }
}

/// Groupes de barres de l'ancien cache, fusionnés par colonne de pixel quand elles sont plus étroites qu'un pixel.
fn prev_groups(prev: &Prev, v0: i64, v1: i64, xof: &dyn Fn(i64) -> f32) -> Vec<Group> {
    let mut groups = vec![];
    let mut cols: BTreeMap<i32, (i64, i64, HashMap<i64, (i64, i64)>)> = BTreeMap::new();
    for (&s, b) in prev.cache.range(prev.step.floor(v0)..=v1) {
        if b.end < v0 { continue; }
        let (x0, x1) = (xof(s), xof(b.end));
        if x1 - x0 >= 1.0 { groups.push(Group { x0, x1, t0: s, t1: b.end, apps: b.apps.clone() }); }
        else {
            let e = cols.entry(x0.floor() as i32).or_insert((s, b.end, HashMap::new()));
            e.1 = e.1.max(b.end);
            for (a, k, c) in &b.apps { let x = e.2.entry(*a).or_default(); x.0 += *k; x.1 += *c; }
        }
    }
    for (key, (t0, t1, m)) in cols {
        groups.push(Group { x0: key as f32, x1: key as f32 + 1.0, t0, t1, apps: m.into_iter().map(|(a, (k, c))| (a, k, c)).collect() });
    }
    groups
}

impl App {
    pub fn new(cc: &eframe::CreationContext<'_>, path: PathBuf) -> Self {
        crate::theme::apply(&cc.egui_ctx);
        let latest = Arc::new(AtomicU64::new(0));
        let mut kb = Keyboard::new(cc.egui_ctx.clone(), path.clone());
        let mouse = Mouse::new(cc.egui_ctx.clone(), path.clone());
        let settings_path = path.with_file_name("ui-settings.ini");
        let cfg = settings::load(&settings_path);
        kb.import(&cfg);
        let (tx, rx) = data::spawn(path, cc.egui_ctx.clone(), latest.clone());
        let g = |k: &str| cfg.get(k).map(|s| s.as_str());
        let mut app = Self {
            tx, rx, latest, req: 0, cache_step: None, confirmed: None, pending: None, loading: false,
            cache: BTreeMap::new(), prev: None, agg: BTreeMap::new(), agg_k: 1, agg_bin: 1, agg_max: 1,
            apps: HashMap::new(), hidden: HashSet::new(), pending_hidden: vec![], hide_unchecked: false, present: vec![],
            data_range: (0, 0), view: (0, 0), view_init: false, selection: None, sel_drag: None, sel_info: None, sel_acc: 0.0,
            bar_sel: Sel::Auto, bar_limited: false, snap_sel: Sel::Auto,
            tl_height: 270.0, tab: Tab::Keyboard, globals: Globals::default(), error: None,
            sb: Sb { active: None, frozen: (0, 0), view0: (0, 0), press_x: 0.0, extra: 0.0 },
            area_drag: None, pan_target: 0.0, pan_applied: i64::MIN, hand: None, hover_menu: None, hover_menu_prev: None, hl: None,
            hover_bar: None, hover_time: None, kb, mouse, settings_path, last_saved: String::new(), last_save: Instant::now(), last_refresh: Instant::now(),
        };
        if let Some(s) = g("app.bar_sel").and_then(sel_from_str) { app.bar_sel = s; }
        if let Some(s) = g("app.snap_sel").and_then(sel_from_str) { app.snap_sel = s; }
        if let Some(h) = g("app.tl_height").and_then(|s| s.parse::<f32>().ok()) { app.tl_height = h.clamp(190.0, 900.0); }
        if let Some(t) = g("app.tab") { app.tab = if t == "mouse" { Tab::Mouse } else { Tab::Keyboard }; }
        if let Some(b) = g("app.hide_unchecked").and_then(|s| s.parse::<bool>().ok()) { app.hide_unchecked = b; }
        if let Some(h) = g("app.hidden") { app.pending_hidden = h.split('|').filter(|s| !s.is_empty()).map(|s| s.to_string()).collect(); }
        app
    }

    fn export(&self) -> String {
        let mut names: Vec<String> = self.hidden.iter().filter_map(|id| self.apps.get(id).map(|a| a.name.clone())).collect();
        names.sort();
        let mut lines: Vec<(String, String)> = vec![
            ("app.bar_sel".into(), sel_to_str(self.bar_sel)),
            ("app.snap_sel".into(), sel_to_str(self.snap_sel)),
            ("app.tl_height".into(), format!("{:.0}", self.tl_height)),
            ("app.tab".into(), if self.tab == Tab::Mouse { "mouse".into() } else { "keyboard".into() }),
            ("app.hide_unchecked".into(), self.hide_unchecked.to_string()),
            ("app.hidden".into(), names.join("|")),
        ];
        lines.extend(self.kb.export());
        settings::render(&lines)
    }

    fn app_color(&self, id: i64) -> Color32 {
        if let Some([r, g, b]) = self.apps.get(&id).and_then(|a| a.color) { return Color32::from_rgb(r, g, b); }
        let h = ((id as u64).wrapping_mul(2654435761) % 360) as f32 / 360.0;
        hsv(h, 0.55, 0.9)
    }
    fn app_name(&self, id: i64) -> String { self.apps.get(&id).map(|a| a.name.clone()).unwrap_or_else(|| format!("#{id}")) }

    // ---------- cache des barres + regroupement par pixel ----------
    fn reset_cache(&mut self) {
        self.cache.clear();
        self.agg.clear();
        self.agg_k = 1;
        self.agg_max = 1;
    }

    fn agg_add(&mut self, s: i64, b: &Bar, sign: i64) {
        if self.agg_k <= 1 { return; }
        let bin = self.agg_bin;
        let key = s.div_euclid(bin) * bin;
        let e = self.agg.entry(key).or_insert_with(|| AggBin { t1: key + bin, apps: HashMap::new(), tot: 0 });
        for (a, k, c) in &b.apps {
            let x = e.apps.entry(*a).or_default();
            x.0 += sign * *k;
            x.1 += sign * *c;
            e.tot += sign * *k;
        }
        if sign > 0 && e.tot > self.agg_max { self.agg_max = e.tot; }
    }

    fn rebuild_agg(&mut self, k: i64, step: Step) {
        self.agg.clear();
        self.agg_k = k;
        self.agg_bin = (k * step.secs()).max(1);
        self.agg_max = 1;
        if k > 1 {
            let cache = std::mem::take(&mut self.cache);
            for (s, b) in &cache { self.agg_add(*s, b, 1); }
            self.cache = cache;
        }
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m {
                Msg::Meta { apps, first, last } => {
                    self.apps = apps.into_iter().map(|a| (a.id, a)).collect();
                    self.data_range = (first, last);
                    if !self.view_init {
                        self.view = (last - 7 * 86400, last + 3600);
                        self.view_init = true;
                        let names = std::mem::take(&mut self.pending_hidden);
                        for (id, a) in &self.apps { if names.iter().any(|n| *n == a.name) { self.hidden.insert(*id); } }
                    }
                    self.confirmed = None;
                    self.pending = None;
                }
                Msg::Globals(g) => self.globals = g,
                Msg::Error(e) => self.error = Some(e),
                Msg::Chunk { req, step, bars, done } => {
                    if req == self.req && Some(step) == self.cache_step {
                        for (s, b) in bars {
                            self.agg_add(s, &b, 1);
                            self.cache.insert(s, b);
                        }
                        if done { self.confirmed = self.pending.take(); self.loading = false; self.prev = None; }
                    }
                }
            }
        }
    }

    fn snap_step(&self, width: i64) -> Step { match self.snap_sel { Sel::Fixed(s) => s, Sel::Auto => auto_snap(width) } }
    fn snap(&self, t: i64, width: i64) -> i64 { self.snap_step(width).round(t) }

    fn effective_step(&mut self, px: f32) -> Step {
        let span = (self.view.1 - self.view.0).max(1);
        self.bar_limited = false;
        match self.bar_sel {
            // Auto : barres deux fois plus larges qu'avant (on calcule comme s'il y avait deux fois moins de pixels)
            Sel::Auto => auto_bar(span, px * 0.5),
            Sel::Fixed(s) => {
                if span / s.secs() > MAX_BARS {
                    let need = ((span as f64 / MAX_BARS as f64) / s.unit_secs() as f64).ceil() as i64;
                    self.bar_limited = true;
                    Step::new(need.max(s.val), s.unit)
                } else { s }
            }
        }
    }

    fn ensure_loaded(&mut self, step: Step) {
        let (v0, v1) = self.view;
        let w = v1 - v0;
        let target = ((v0 - w).max(self.data_range.0), (v1 + w).min(self.data_range.1 + 60));
        if target.0 >= target.1 { return; }
        if self.cache_step != Some(step) {
            // on garde l'ancien affichage jusqu'à l'arrivée des nouvelles barres (pas de flash noir)
            if let Some(old_step) = self.cache_step {
                if self.prev.is_none() && !self.cache.is_empty() {
                    self.prev = Some(Prev { step: old_step, cache: std::mem::take(&mut self.cache) });
                }
            }
            self.reset_cache();
            self.cache_step = Some(step);
            self.confirmed = None;
            self.pending = None;
        }
        let cov = |r: Option<(i64, i64)>| r.map_or(false, |(a, b)| a <= target.0 && b >= target.1);
        if cov(self.pending) || (self.pending.is_none() && cov(self.confirmed)) { return; }
        let (ranges, hull) = match self.confirmed {
            Some((a, b)) if target.0 <= b && target.1 >= a => {
                let hull = (a.min(target.0), b.max(target.1));
                let mut r = vec![];
                if hull.0 < a { r.push((hull.0, a)); }
                if hull.1 > b { r.push((b, hull.1)); }
                (r, hull)
            }
            _ => { self.reset_cache(); (vec![target], target) }
        };
        if ranges.is_empty() { return; }
        self.req += 1;
        self.latest.store(self.req, Ordering::Relaxed);
        let _ = self.tx.send(Req::Load { req: self.req, step, ranges });
        self.pending = Some(hull);
        self.loading = true;
    }

    fn zoom_at(&mut self, frac: f64, factor: f64) {
        let (s, e) = self.view;
        let w = (e - s) as f64;
        let nw = (w * factor).clamp(MIN_SPAN as f64, 3.0e9);
        let anchor = s as f64 + frac * w;
        let ns = (anchor - frac * nw).round() as i64;
        self.view = (ns, ns + nw.round() as i64);
    }

    pub fn update_inner(&mut self, ctx: &egui::Context) {
        self.poll();
        if self.last_refresh.elapsed() > Duration::from_secs(60) {
            let _ = self.tx.send(Req::Refresh);
            self.last_refresh = Instant::now();
        }
        ctx.request_repaint_after(Duration::from_secs(5));
        self.hover_menu_prev = self.hover_menu;
        self.hover_menu = None;
        self.hand = None;
        if self.hidden.is_empty() { self.hide_unchecked = false; }

        if self.view_init && self.last_save.elapsed() > Duration::from_millis(500) {
            self.last_save = Instant::now();
            let text = self.export();
            if text != self.last_saved { settings::save(&self.settings_path, &text); self.last_saved = text; }
        }

        egui::TopBottomPanel::bottom("footer").exact_height(30.0)
            .frame(egui::Frame::none().fill(BG1).inner_margin(Margin::symmetric(12.0, 6.0)))
            .show(ctx, |ui| {
                let r = ui.max_rect();
                ui.painter().line_segment([r.left_top() + vec2(-12.0, -6.0), r.right_top() + vec2(12.0, -6.0)], st(BG3));
                self.footer(ui);
            });

        egui::CentralPanel::default().frame(egui::Frame::none().fill(BG1).inner_margin(Margin::same(10.0))).show(ctx, |ui| {
            if let Some(e) = &self.error {
                ui.colored_label(Color32::LIGHT_RED, format!("Base inaccessible : {e}"));
                return;
            }
            let full = ui.available_rect_before_wrap();
            let (gap, right_w) = (12.0, 250.0);
            let tl_h = self.tl_height.clamp(190.0, (full.height() - 300.0).max(190.0));
            let tl = Rect::from_min_size(full.min, vec2(full.width() - right_w - gap, tl_h));
            let cfg = Rect::from_min_size(pos2(tl.max.x + gap, full.min.y), vec2(right_w, tl_h));
            let tabs = Rect::from_min_size(pos2(full.min.x, tl.max.y + gap), vec2(full.width(), 32.0));
            let main = Rect::from_min_max(pos2(full.min.x, tabs.max.y + 8.0), full.max);

            let step = self.effective_step(tl.width() - AXIS_W);
            self.ensure_loaded(step);
            self.timeline(ui, tl, step);
            self.config_zone(ui, cfg);
            self.tab_bar(ui, tabs);

            // poignée de redimensionnement vertical (ligne sous la barre d'onglets) : bleue progressivement avec la proximité
            let hy = tabs.max.y;
            let rs = ui.interact(Rect::from_min_max(pos2(full.min.x, hy - 6.0), pos2(full.max.x, hy + 6.0)), Id::new("tl_resize"), Sense::drag());
            if rs.hovered() || rs.dragged() { ui.ctx().set_cursor_icon(CursorIcon::ResizeVertical); }
            if rs.dragged() { self.tl_height += rs.drag_delta().y; }
            let dist = ui.ctx().input(|i| i.pointer.hover_pos()).map_or(1.0e9_f32, |pp| {
                if pp.x >= full.min.x && pp.x <= full.max.x { (pp.y - hy).abs() } else { 1.0e9 }
            });
            let target = if rs.dragged() { 1.0_f32 } else { (1.0 - (dist - 3.0) / 70.0).clamp(0.0, 1.0) };
            let glow = ui.ctx().animate_value_with_time(Id::new("tl_resize_glow"), target, 0.12);
            ui.painter().line_segment([pos2(full.min.x, hy), pos2(full.max.x, hy)], egui::Stroke::new(1.0_f32 + glow, mix(BG3, ACCENT, glow)));

            self.main_zone(ui, main);
        });

        if let Some(closed) = self.hand {
            if let Some(pp) = ctx.input(|i| i.pointer.hover_pos()) {
                ctx.set_cursor_icon(CursorIcon::None);
                egui::Area::new(Id::new("hand_cursor")).order(egui::Order::Tooltip).interactable(false)
                    .pivot(Align2::CENTER_CENTER).fixed_pos(pp).show(ctx, |ui| {
                        let (rect, _) = ui.allocate_exact_size(vec2(24.0, 24.0), Sense::hover());
                        crate::icons::paint(ui, rect, if closed { Icon::Grabbing } else { Icon::Grab }, Color32::WHITE);
                    });
            }
        }
        if self.hover_menu != self.hover_menu_prev { ctx.request_repaint(); }
    }

    // ================= frise =================
    fn timeline(&mut self, ui: &mut Ui, r: Rect, step: Step) {
        let ctx = ui.ctx().clone();
        let (legend_h, axis_h, track_h) = (24.0, 18.0, 24.0);
        let plot_w = r.width() - AXIS_W;
        let legend_r = Rect::from_min_size(r.min, vec2(plot_w, legend_h));
        let track = Rect::from_min_max(pos2(r.min.x, r.max.y - track_h), pos2(r.min.x + plot_w, r.max.y));
        let axis = Rect::from_min_max(pos2(r.min.x, track.min.y - 2.0 - axis_h), pos2(r.min.x + plot_w, track.min.y - 2.0));
        let area = Rect::from_min_max(pos2(r.min.x, legend_r.max.y + 4.0), pos2(r.min.x + plot_w, axis.min.y - 2.0));
        let p = ui.painter_at(r);

        let hovered = ui.rect_contains_pointer(area);
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let (v0, v1) = self.view;
        let width = v1 - v0;
        let spp = (width.max(1)) as f64 / area.width() as f64;

        if hovered {
            let (raw, m, zd) = ctx.input(|i| (i.raw_scroll_delta, i.modifiers, i.zoom_delta()));
            let frac = ptr.map(|pp| ((pp.x - area.min.x) / area.width()).clamp(0.0, 1.0) as f64).unwrap_or(0.5);
            if (zd - 1.0).abs() > 1e-4 {
                self.zoom_at(frac, 1.0 / zd as f64);
            } else if raw.x != 0.0 || (raw.y != 0.0 && (m.shift || m.alt)) {
                // défilement horizontal : vitesse = 10 % de la largeur visible par cran de molette (donc selon le zoom),
                // position finale aimantée ; la cible est cumulée en flottant pour ne jamais « caler » sur un petit cran
                let amount = if raw.x != 0.0 { raw.x } else { raw.y };
                if self.view.0 != self.pan_applied { self.pan_target = self.view.0 as f64; }
                self.pan_target -= amount as f64 / 50.0 * 0.1 * width as f64;
                let t = self.pan_target.round() as i64;
                let start = if m.alt { t } else { self.snap(t, width) };
                self.view = (start, start + width);
                self.pan_applied = start;
            } else if raw.y != 0.0 {
                self.zoom_at(frac, (-(raw.y as f64) * 0.0025).exp());
            }
        }

        let (sec_p, mid_p, prim_p, space, alt, shift, dt_frame) = ctx.input(|i| (
            i.pointer.button_pressed(PointerButton::Secondary), i.pointer.button_pressed(PointerButton::Middle),
            i.pointer.primary_pressed(), i.key_down(egui::Key::Space), i.modifiers.alt, i.modifiers.shift, i.stable_dt.min(0.05) as f64));

        let sel_now = self.selection;
        let edge_hit = |x: f32| -> Option<i64> {
            let (s0, s1) = sel_now?;
            let ex = |t: i64| area.min.x + ((t - v0) as f64 / spp) as f32;
            if s0 >= v0 && s0 <= v1 && (x - ex(s0)).abs() <= 5.0 { return Some(s1); }
            if s1 >= v0 && s1 <= v1 && (x - ex(s1)).abs() <= 5.0 { return Some(s0); }
            None
        };

        if self.area_drag.is_none() && self.sel_drag.is_none() && hovered {
            if let Some(pp) = ptr {
                let t_at = v0 + ((pp.x - area.min.x) as f64 * spp) as i64;
                if mid_p { self.area_drag = Some(AreaDrag { kind: AreaKind::Pan, btn: PointerButton::Middle, press_x: pp.x, view0: self.view, spp }); }
                else if space && prim_p { self.area_drag = Some(AreaDrag { kind: AreaKind::Pan, btn: PointerButton::Primary, press_x: pp.x, view0: self.view, spp }); }
                else if sec_p { self.area_drag = Some(AreaDrag { kind: AreaKind::Extend, btn: PointerButton::Secondary, press_x: pp.x, view0: self.view, spp }); }
                else if prim_p {
                    if let Some(fx) = edge_hit(pp.x) { self.sel_drag = Some(SelDrag { anchor: fx, fixed: Some(fx), press_x: pp.x, active: true, degenerate: false }); }
                    else { self.sel_drag = Some(SelDrag { anchor: t_at, fixed: None, press_x: pp.x, active: false, degenerate: false }); }
                }
            }
        }
        if hovered && !space && self.area_drag.is_none() && self.sel_drag.is_none() {
            if let Some(pp) = ptr { if edge_hit(pp.x).is_some() { ctx.set_cursor_icon(CursorIcon::ResizeHorizontal); } }
        }
        if matches!(self.sel_drag.as_ref().map(|s| s.fixed.is_some()), Some(true)) { ctx.set_cursor_icon(CursorIcon::ResizeHorizontal); }

        if let Some(d) = &self.area_drag {
            let (kind, btn, press_x, view0, dspp) = (d.kind, d.btn, d.press_x, d.view0, d.spp);
            let down = ctx.input(|i| i.pointer.button_down(btn));
            if !down { self.area_drag = None; }
            else if let Some(pp) = ptr {
                ctx.request_repaint();
                let cum = (pp.x - press_x) as f64;
                let w0 = view0.1 - view0.0;
                match kind {
                    AreaKind::Pan => {
                        let dt = (-cum * dspp).round() as i64;
                        let mut s = view0.0 + dt;
                        if !alt { s = self.snap(s, w0); }
                        self.view = (s, s + w0);
                    }
                    AreaKind::Extend => {
                        ctx.set_cursor_icon(CursorIcon::ResizeHorizontal);
                        let dt = (cum * dspp).round() as i64;
                        let (mut s, mut e) = view0;
                        if shift {
                            // Maj + clic droit : rétrécit (le bord se déplace vers l'intérieur)
                            if cum > 0.0 { s += dt; if !alt { s = self.snap(s, w0); } }
                            else { e += dt; if !alt { e = self.snap(e, w0); } }
                        } else if cum > 0.0 { e += dt; if !alt { e = self.snap(e, w0); } }
                        else { s += dt; if !alt { s = self.snap(s, w0); } }
                        if e - s >= MIN_SPAN { self.view = (s, e); }
                    }
                }
            }
        }
        if matches!(self.area_drag.as_ref().map(|d| d.kind), Some(AreaKind::Pan)) { self.hand = Some(true); }
        else if space && hovered { self.hand = Some(false); }

        if let Some(sd) = &self.sel_drag {
            if sd.active {
                if let Some(pp) = ptr {
                    let ov = if pp.x > area.max.x { pp.x - area.max.x } else if pp.x < area.min.x { pp.x - area.min.x } else { 0.0 };
                    if ov != 0.0 {
                        self.sel_acc += ov as f64 * 8.0 * dt_frame * spp;
                        let whole = self.sel_acc.trunc();
                        self.sel_acc -= whole;
                        let d = whole as i64;
                        self.view = (self.view.0 + d, self.view.1 + d);
                        ctx.request_repaint();
                    }
                }
            }
        }

        let (v0, v1) = self.view;
        let spp = (v1 - v0).max(1) as f64 / area.width() as f64;
        let xof = |t: i64| area.min.x + ((t - v0) as f64 / spp) as f32;

        if let Some((anchor, fixed, press_x, active, degenerate)) = self.sel_drag.as_ref().map(|s| (s.anchor, s.fixed, s.press_x, s.active, s.degenerate)) {
            let down = ctx.input(|i| i.pointer.primary_down());
            if !down {
                // simple clic : retire la sélection ; bord déposé sur le même cran que l'autre : retire aussi
                if !active || (fixed.is_some() && degenerate) { self.selection = None; }
                self.sel_drag = None;
                self.sel_acc = 0.0;
            } else if let Some(pp) = ptr {
                ctx.request_repaint();
                if active || (pp.x - press_x).abs() > 3.0 {
                    let px = pp.x.clamp(area.min.x, area.max.x);
                    let t = v0 + ((px - area.min.x) as f64 * spp) as i64;
                    let mut degen = false;
                    let sel = if let Some(fx) = fixed {
                        let tt = if alt { t } else { step.round(t) };
                        degen = tt == fx;
                        let (a, b) = if tt < fx { (tt, fx) } else { (fx, tt) };
                        if b > a { (a, b) } else { (a, a + 1) }
                    } else {
                        let (lo, hi) = if t < anchor { (t, anchor) } else { (anchor, t) };
                        if alt { (lo, hi.max(lo + 1)) } else { (step.floor(lo), step.next(step.floor(hi))) }
                    };
                    self.selection = Some(sel);
                    if let Some(sd) = &mut self.sel_drag { sd.active = true; sd.degenerate = degen; }
                }
            }
        }

        let want_k = {
            let ratio = spp / step.secs() as f64;
            if ratio <= 1.0 { 1 } else { (ratio.ceil() as u64).next_power_of_two() as i64 }
        };
        if self.prev.is_none() && want_k != self.agg_k { self.rebuild_agg(want_k, step); }

        let mut groups: Vec<Group> = Vec::new();
        let mut present: HashMap<i64, (i64, i64)> = HashMap::new();
        if let Some(prev) = &self.prev {
            groups = prev_groups(prev, v0, v1, &xof);
            for g in &groups { for (a, k, c) in &g.apps { let e = present.entry(*a).or_default(); e.0 += *k; e.1 += *c; } }
        } else if self.agg_k <= 1 {
            for (&s, b) in self.cache.range(step.floor(v0)..=v1) {
                if b.end < v0 { continue; }
                for (a, k, c) in &b.apps { let e = present.entry(*a).or_default(); e.0 += *k; e.1 += *c; }
                groups.push(Group { x0: xof(s), x1: xof(b.end), t0: s, t1: b.end, apps: b.apps.clone() });
            }
        } else {
            let lo = v0 - self.agg_bin;
            for (&key, bin) in self.agg.range(lo..=v1) {
                if bin.t1 < v0 { continue; }
                let apps: Vec<(i64, i64, i64)> = bin.apps.iter().filter(|(_, (k, _))| *k > 0).map(|(a, (k, c))| (*a, *k, *c)).collect();
                for (a, k, c) in &apps { let e = present.entry(*a).or_default(); e.0 += *k; e.1 += *c; }
                groups.push(Group { x0: xof(key), x1: xof(bin.t1), t0: key, t1: bin.t1, apps });
            }
        }
        let mut pv: Vec<(i64, i64, i64)> = present.into_iter().map(|(a, (k, c))| (a, k, c)).collect();
        pv.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        // rang d'utilisation (0 = le plus de touches) : sert à empiler les logiciels, les plus utilisés en bas
        let rank: HashMap<i64, usize> = pv.iter().enumerate().map(|(i, a)| (a.0, i)).collect();
        self.present = pv;

        self.sel_info = None;
        if let Some((s0, s1)) = self.selection {
            let (a, b) = (s0.max(v0), s1.min(v1));
            if b > a {
                let (mut k, mut c) = (0, 0);
                for (_, bar) in self.cache.range(step.floor(a)..b) { for (_, kk, cc) in &bar.apps { k += *kk; c += *cc; } }
                self.sel_info = Some(SelInfo { a, b, keys: k, clicks: c, partial: s0 < v0 || s1 > v1 });
            }
        }

        let (hu, hid) = (self.hide_unchecked, &self.hidden);
        let vmax = groups.iter()
            .map(|g| g.apps.iter().filter(|a| !(hu && hid.contains(&a.0))).map(|a| a.1).sum::<i64>())
            .max().unwrap_or(1).max(1);
        let scale = vmax as f32;
        let plot_h = area.height() - 2.0;
        let mut segs: Vec<Seg> = Vec::new();
        for g in groups.iter() {
            let wpx = (g.x1 - g.x0 - if g.x1 - g.x0 >= 4.0 { 1.0 } else { 0.0 }).max(1.0);
            let mut apps = g.apps.clone();
            // sélectionnés d'abord (en bas), puis décochés ; dans chaque groupe, du plus utilisé (bas) au moins utilisé (haut)
            apps.sort_by_key(|a| (self.hidden.contains(&a.0), rank.get(&a.0).copied().unwrap_or(usize::MAX), a.0));
            let mut y = area.max.y;
            for (a, k, _) in apps {
                let h = (k as f32 / scale * plot_h).min(plot_h);
                segs.push(Seg { rect: Rect::from_min_max(pos2(g.x0, y - h), pos2(g.x0 + wpx, y)), app: a });
                y -= h;
            }
        }

        let mut bar_hover: Option<usize> = None;
        let mut hover_time = None;
        if hovered {
            if let Some(pp) = ptr {
                let raw_t = v0 + ((pp.x - area.min.x) as f64 * spp) as i64;
                hover_time = Some(step.floor(raw_t));
                bar_hover = groups.iter().position(|g| pp.x >= g.x0 && pp.x <= g.x1.max(g.x0 + 1.0));
            }
        }
        self.hover_time = hover_time;
        self.hover_bar = bar_hover.map(|gi| HoverBar { t0: groups[gi].t0, t1: groups[gi].t1, apps: groups[gi].apps.clone() });

        let mut tip_app: Option<i64> = None;
        if let (Some(gi), Some(pp)) = (bar_hover, ptr) {
            let g0 = groups[gi].x0;
            for s in &segs {
                if (s.rect.min.x - g0).abs() < 0.01 && s.rect.height() > 0.0 && pp.y >= s.rect.min.y && pp.y <= s.rect.max.y
                    && !(self.hide_unchecked && self.hidden.contains(&s.app)) { tip_app = Some(s.app); }
            }
        }

        let (snap_w, bar_w) = (104.0, 104.0);
        let fbtn = Rect::from_min_size(pos2(legend_r.max.x - H, legend_r.min.y + 1.0), vec2(H, H));
        let bar_r = Rect::from_min_size(pos2(fbtn.min.x - 8.0 - bar_w, legend_r.min.y + 1.0), vec2(bar_w, H));
        let snap_r = Rect::from_min_size(pos2(bar_r.min.x - 8.0 - snap_w, legend_r.min.y + 1.0), vec2(snap_w, H));
        let limit = snap_r.min.x - 150.0;
        let mut x = legend_r.min.x;
        let mut items: Vec<(i64, Rect, String)> = Vec::new();
        for (id, _, _) in &self.present {
            let name = self.app_name(*id);
            let tw = ui.fonts(|f| f.layout_no_wrap(name.clone(), FontId::proportional(12.0), TEXT).size().x);
            if x + tw + 26.0 > limit { break; }
            items.push((*id, Rect::from_min_size(pos2(x, legend_r.min.y + 2.0), vec2(tw + 24.0, 20.0)), name));
            x += tw + 30.0;
        }
        let mut leg_hover = None;
        for (id, rr, _) in &items {
            if ui.interact(*rr, Id::new(("leg", *id)), Sense::hover()).hovered() { leg_hover = Some(*id); }
        }
        let hl = leg_hover.or(self.hover_menu_prev);
        self.hl = hl;

        let ap = ui.painter_at(r);
        ap.rect_filled(area, 0.0, BG0);
        for t in nice_ticks(vmax) {
            let y = area.max.y - t as f32 / scale * plot_h;
            if y < area.min.y { continue; }
            if t > 0 { ap.line_segment([pos2(area.min.x, y), pos2(area.max.x, y)], st(Color32::from_rgb(40, 42, 46))); }
            ap.line_segment([pos2(area.max.x, y), pos2(area.max.x + 4.0, y)], st(BG3));
            ap.text(pos2(area.max.x + 8.0, y), Align2::LEFT_CENTER, fmt_axis(t), FontId::proportional(10.0), TEXT_DIM);
        }
        let clip = ui.painter_at(area);

        // hachures : futur (après maintenant) et passé sans données (avant le premier enregistrement)
        if self.view_init {
            let now = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0);
            if now < v1 {
                let x0 = xof(now).clamp(area.min.x, area.max.x);
                hatch(&clip, Rect::from_min_max(pos2(x0, area.min.y), pos2(area.max.x, area.max.y)));
            }
            let first = self.data_range.0;
            if first > 0 && first > v0 {
                let x1 = xof(first).clamp(area.min.x, area.max.x);
                hatch(&clip, Rect::from_min_max(pos2(area.min.x, area.min.y), pos2(x1, area.max.y)));
            }
        }

        let acands = [(1, Unit::Min), (5, Unit::Min), (15, Unit::Min), (30, Unit::Min), (1, Unit::Hour), (3, Unit::Hour), (6, Unit::Hour),
            (12, Unit::Hour), (1, Unit::Day), (2, Unit::Day), (1, Unit::Week), (1, Unit::Month), (3, Unit::Month), (1, Unit::Year)];
        let atick = acands.iter().map(|c| Step::new(c.0, c.1)).find(|s| s.secs() as f64 / spp >= 78.0).unwrap_or(Step::new(1, Unit::Year));
        let glevels = [Step::new(1, Unit::Min), Step::new(5, Unit::Min), Step::new(15, Unit::Min), Step::new(1, Unit::Hour), Step::new(3, Unit::Hour),
            Step::new(6, Unit::Hour), Step::new(1, Unit::Day), Step::new(1, Unit::Week), Step::new(1, Unit::Month), Step::new(1, Unit::Year)];
        let atick_px = atick.secs() as f64 / spp;
        let mut ticks: Vec<i64> = vec![];
        {
            let mut t = atick.floor(v0);
            let mut guard = 0;
            while t <= v1 && guard < 600 {
                guard += 1;
                if t >= v0 { ticks.push(t); }
                t = atick.next(t);
            }
        }
        for &t in &ticks {
            let mut px = atick_px;
            for gs in glevels.iter().rev() { if gs.floor(t) == t { px = px.max(gs.secs() as f64 / spp); break; } }
            let k = ((px / 78.0).ln() / (2000.0_f64 / 78.0).ln()).clamp(0.0, 1.0) as f32;
            let col = Color32::from_white_alpha((2.5 + 26.0 * k * k) as u8);
            let gx = xof(t);
            clip.line_segment([pos2(gx, area.min.y), pos2(gx, area.max.y)], st(col));
        }

        for s in &segs {
            let hid = self.hidden.contains(&s.app);
            if hid && self.hide_unchecked { continue; }
            let base = self.app_color(s.app);
            let mut c = if hid { shade(base, 0.28) } else { base };
            if let Some(h) = hl {
                if s.app == h { if hid { c = shade(base, 0.6); } } else { c = shade(c, 0.45); }
            }
            clip.rect_filled(s.rect, 0.0, c);
            if hl == Some(s.app) && s.rect.width() >= 4.0 && s.rect.height() >= 2.0 {
                clip.rect_stroke(s.rect, 0.0, st(Color32::from_white_alpha(120)));
            }
        }

        if let Some((s0, s1)) = self.selection {
            let (a, b) = (s0.max(v0), s1.min(v1));
            if b > a {
                let (xa, xb) = (xof(a).clamp(area.min.x, area.max.x), xof(b).clamp(area.min.x, area.max.x));
                clip.rect_filled(Rect::from_min_max(pos2(xa, area.min.y), pos2(xb.max(xa + 1.0), area.max.y)), 0.0, Color32::from_rgba_unmultiplied(0x00, 0xcc, 0xff, 40));
                let edge_col = Color32::from_rgba_unmultiplied(0x66, 0xe0, 0xff, 210);
                let near = ptr.and_then(|pp| if hovered { edge_hit(pp.x) } else { None }).is_some() || self.sel_drag.as_ref().map_or(false, |s| s.fixed.is_some());
                let wl = if near { 2.0_f32 } else { 1.0_f32 };
                if s0 >= v0 { clip.line_segment([pos2(xa, area.min.y), pos2(xa, area.max.y)], egui::Stroke::new(wl, edge_col)); }
                if s1 <= v1 { clip.line_segment([pos2(xb, area.min.y), pos2(xb, area.max.y)], egui::Stroke::new(wl, edge_col)); }
            }
        }
        if let Some(gi) = bar_hover {
            let g = &groups[gi];
            let col = Rect::from_min_max(pos2(g.x0, area.min.y), pos2(g.x0 + (g.x1 - g.x0).max(1.0), area.max.y));
            clip.rect_filled(col, 0.0, Color32::from_white_alpha(26));
            if col.width() >= 3.0 { clip.rect_stroke(col, 0.0, st(Color32::from_white_alpha(90))); }
        }
        if let Some(t) = hover_time {
            let lx = xof(t).clamp(area.min.x, area.max.x);
            clip.line_segment([pos2(lx, area.min.y), pos2(lx, area.max.y)], st(Color32::from_white_alpha(70)));
        }

        let axp = ui.painter_at(axis.expand2(vec2(0.0, 1.0)));
        for &t in &ticks {
            let x = xof(t);
            axp.line_segment([pos2(x, axis.min.y), pos2(x, axis.min.y + 5.0)], st(EDGE));
            let n = local_naive(t);
            let lab = match atick.unit {
                Unit::Min | Unit::Hour => if n.format("%H%M").to_string() == "0000" { n.format("%d/%m").to_string() } else { n.format("%H:%M").to_string() },
                Unit::Day | Unit::Week => n.format("%d/%m").to_string(),
                Unit::Month => n.format("%m/%Y").to_string(),
                Unit::Year => n.format("%Y").to_string(),
            };
            axp.text(pos2(x + 3.0, axis.center().y + 1.0), Align2::LEFT_CENTER, lab, FontId::proportional(10.0), TEXT_DIM);
        }
        if let Some(t) = hover_time {
            let x = xof(t);
            if x >= area.min.x && x <= area.max.x {
                let txt = fmt_ts(t);
                let gw = ui.fonts(|f| f.layout_no_wrap(txt.clone(), FontId::proportional(11.0), ACCENT).size().x) + 10.0;
                let lx = (x - gw / 2.0).clamp(axis.min.x, (axis.max.x - gw).max(axis.min.x));
                let lr = Rect::from_min_size(pos2(lx, axis.min.y + 1.0), vec2(gw, axis.height() - 2.0));
                axp.rect_filled(lr, 0.0, BG2);
                axp.rect_stroke(lr, 0.0, st(ACCENT));
                axp.text(lr.center(), Align2::CENTER_CENTER, txt, FontId::proportional(11.0), ACCENT);
            }
        }

        for (id, rr, name) in &items {
            let hot = hl == Some(*id);
            if hot { p.rect_filled(*rr, 0.0, BG3); }
            p.rect_filled(Rect::from_min_size(pos2(rr.min.x + 5.0, rr.center().y - 5.0), vec2(10.0, 10.0)), 0.0, self.app_color(*id));
            let col = if hot { Color32::WHITE } else if self.hidden.contains(id) { TEXT_DIM } else { TEXT };
            p.text(pos2(rr.min.x + 20.0, rr.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.0), col);
        }
        if items.len() < self.present.len() {
            p.text(pos2(x, legend_r.center().y), Align2::LEFT_CENTER, format!("+{}", self.present.len() - items.len()), FontId::proportional(12.0), TEXT_DIM);
        }
        if self.loading || self.bar_limited {
            let txt = if self.bar_limited { format!("durée effective : {}", step_label(step)) } else { "chargement…".to_string() };
            p.text(pos2(snap_r.min.x - 8.0, legend_r.center().y), Align2::RIGHT_CENTER, txt, FontId::proportional(11.0), TEXT_DIM);
        }

        let snap_hint = if self.snap_sel == Sel::Auto { Some(step_short(self.snap_step(width))) } else { None };
        let bar_hint = if self.bar_sel == Sel::Auto { Some(step_short(step)) } else { None };
        let mut ss = self.snap_sel;
        sel_field(ui, Id::new("snap_sel"), snap_r, Icon::Magnet, &mut ss, "Aimantation (snap)", snap_hint.as_deref());
        self.snap_sel = ss;
        let mut bs = self.bar_sel;
        sel_field(ui, Id::new("bar_sel"), bar_r, Icon::BarWidth, &mut bs, "Durée d'une barre", bar_hint.as_deref());
        self.bar_sel = bs;
        self.filters(ui, fbtn);

        self.scrollbar(ui, track);

        if let (Some(app), Some(pp)) = (tip_app, ptr) {
            if self.sel_drag.is_none() && self.area_drag.is_none() && self.hand.is_none() {
                let (name, col) = (self.app_name(app), self.app_color(app));
                egui::Area::new(Id::new("seg_tip")).order(egui::Order::Tooltip).interactable(false)
                    .fixed_pos(pp + vec2(14.0, 16.0)).show(&ctx, |ui| {
                        egui::Frame::none()
                            .fill(Color32::from_rgba_unmultiplied(24, 26, 30, 195))
                            .stroke(egui::Stroke::new(1.0_f32, Color32::from_rgba_unmultiplied(90, 95, 105, 140)))
                            .inner_margin(Margin::symmetric(6.0, 3.0))
                            .show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    let (sw, _) = ui.allocate_exact_size(vec2(9.0, 9.0), Sense::hover());
                                    ui.painter().rect_filled(sw, 0.0, col);
                                    ui.label(egui::RichText::new(name).size(12.0).color(Color32::from_rgba_unmultiplied(232, 235, 238, 235)));
                                });
                            });
                    });
            }
        }
    }

    // ================= filtre de logiciels =================
    fn filters(&mut self, ui: &mut Ui, btn: Rect) {
        let ctx = ui.ctx().clone();
        let fid = Id::new("filters");
        let mut open = ctx.data(|d| d.get_temp::<bool>(fid)).unwrap_or(false);
        if icon_toggle(ui, fid.with("btn"), btn, Icon::Filter, "Filtrer par logiciel", open) { open = !open; }
        if open {
            let rows: Vec<(i64, String, Color32, i64, bool)> = self.present.iter()
                .map(|(a, k, _)| (*a, self.app_name(*a), self.app_color(*a), *k, !self.hidden.contains(a))).collect();
            let max_h = (ctx.screen_rect().height() - btn.max.y - 130.0).clamp(260.0, 760.0);
            let any_hidden = !self.hidden.is_empty();
            let mut hide = self.hide_unchecked;
            let mut hover = None;
            let mut toggles: Vec<i64> = vec![];
            let mut all: Option<bool> = None;
            let (_, prect) = popup(&ctx, fid.with("pop"), Align2::LEFT_TOP, pos2(btn.min.x, btn.max.y + 2.0), |ui| {
                ui.set_width(300.0);
                ui.horizontal(|ui| {
                    if flat_button(ui, fid.with("all_on"), "Tout cocher") { all = Some(true); }
                    if flat_button(ui, fid.with("all_off"), "Tout décocher") { all = Some(false); }
                    if any_hidden {
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let (rect, _) = ui.allocate_exact_size(vec2(H, H), Sense::hover());
                            let (icon, tip) = if hide { (Icon::EyeOff, "Logiciels décochés masqués dans la frise (cliquer pour les réafficher)") }
                                else { (Icon::Eye, "Masquer les logiciels décochés dans la frise") };
                            if icon_toggle(ui, fid.with("hide_btn"), rect, icon, tip, hide) { hide = !hide; }
                        });
                    }
                });
                ui.add_space(2.0);
                let h = (rows.len() as f32 * H).clamp(H, max_h);
                egui::ScrollArea::vertical().max_height(h).min_scrolled_height(h).auto_shrink([false, false]).show(ui, |ui| {
                    for (a, name, color, k, on) in &rows {
                        let (rr, resp) = ui.allocate_exact_size(vec2(ui.available_width(), H), Sense::click());
                        if resp.hovered() { ui.painter().rect_filled(rr, 0.0, BG3); hover = Some(*a); }
                        let cb = Rect::from_min_size(pos2(rr.min.x + 4.0, rr.center().y - 6.0), vec2(12.0, 12.0));
                        ui.painter().rect_stroke(cb, 0.0, st(if resp.hovered() { ACCENT_HI } else { EDGE }));
                        if *on { ui.painter().rect_filled(cb.shrink(3.0), 0.0, ACCENT); }
                        ui.painter().rect_filled(Rect::from_min_size(pos2(rr.min.x + 24.0, rr.center().y - 5.0), vec2(10.0, 10.0)), 0.0, *color);
                        ui.painter().text(pos2(rr.min.x + 40.0, rr.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.0), if *on { TEXT } else { TEXT_DIM });
                        ui.painter().text(pos2(rr.max.x - 6.0, rr.center().y), Align2::RIGHT_CENTER, fmt_int(*k), FontId::proportional(11.0), TEXT_DIM);
                        if resp.clicked() { toggles.push(*a); }
                    }
                });
            });
            self.hide_unchecked = hide;
            self.hover_menu = hover;
            match all {
                Some(true) => self.hidden.clear(),
                Some(false) => { for (a, _, _, _, _) in &rows { self.hidden.insert(*a); } }
                None => {}
            }
            for a in toggles { if !self.hidden.remove(&a) { self.hidden.insert(a); } }
            if clicked_outside(&ctx, &[prect, btn]) { open = false; }
        }
        ctx.data_mut(|d| d.insert_temp(fid, open));
    }

    // ================= barre de défilement =================
    fn track_range(&self) -> (i64, i64) {
        if self.sb.active.is_some() { return self.sb.frozen; }
        let (d0, d1) = self.data_range;
        let span = (d1 - d0).max(3600);
        let pad = span / 10 + 3600;
        let w = self.view.1 - self.view.0;
        let (mut a, mut b) = ((d0 - pad).min(self.view.0 - w / 10), (d1 + pad).max(self.view.1 + w / 10));
        if let Some((s0, s1)) = self.selection { a = a.min(s0); b = b.max(s1); }
        (a, b)
    }

    fn scrollbar(&mut self, ui: &mut Ui, track: Rect) {
        let ctx = ui.ctx().clone();
        let p = ui.painter_at(track.expand(1.0));
        let (t0, t1) = self.track_range();
        let tw = (t1 - t0).max(1) as f64;
        let w_px = track.width() as f64;
        let spp = tw / w_px;
        let sx = |t: i64| -> f32 { track.min.x + ((t - t0) as f64 / tw * w_px) as f32 };

        p.rect_filled(track, 0.0, BG0);
        let cands = [Step::new(1, Unit::Hour), Step::new(6, Unit::Hour), Step::new(1, Unit::Day), Step::new(1, Unit::Week), Step::new(1, Unit::Month)];
        let tick = cands.into_iter().find(|u| u.secs() as f64 / spp >= 60.0).unwrap_or(Step::new(1, Unit::Year));
        let mut s = tick.floor(t0);
        let mut guard = 0;
        while s < t1 && guard < 600 {
            guard += 1;
            let x = sx(s);
            if x >= track.min.x {
                p.line_segment([pos2(x, track.max.y - 6.0), pos2(x, track.max.y)], st(BG3));
                let n = local_naive(s);
                let lab = match tick.unit {
                    Unit::Hour | Unit::Min => n.format("%d/%m %Hh"),
                    Unit::Day | Unit::Week => n.format("%d/%m"),
                    Unit::Month => n.format("%m/%Y"),
                    Unit::Year => n.format("%Y"),
                }.to_string();
                p.text(pos2(x + 3.0, track.max.y - 11.0), Align2::LEFT_CENTER, lab, FontId::proportional(10.0), TEXT_DIM);
            }
            s = tick.next(s);
        }

        let (mut hx0, mut hx1) = (sx(self.view.0), sx(self.view.1));
        let mut hw = hx1 - hx0;
        if hw < 14.0 { let c = (hx0 + hx1) / 2.0; hx0 = c - 7.0; hx1 = c + 7.0; hw = 14.0; }
        let hrect = Rect::from_min_max(pos2(hx0.max(track.min.x), track.min.y + 1.0), pos2(hx1.min(track.max.x).max(hx0.max(track.min.x) + 2.0), track.max.y - 1.0));
        let edge_w = (hw * 0.28).clamp(3.0, 7.0);
        let zone_at = |x: f32| -> Option<Zone> {
            let c = (hx0 + hx1) / 2.0;
            if x >= hx0 - 3.0 && x <= hx0 + edge_w && x <= c { Some(Zone::Left) }
            else if x >= hx1 - edge_w && x <= hx1 + 3.0 && x >= c { Some(Zone::Right) }
            else if x >= hx0 && x <= hx1 { Some(Zone::Body) }
            else { None }
        };

        let (ptr, pressed, down, m, dt) = ctx.input(|i| (i.pointer.hover_pos(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers, i.stable_dt.min(0.05)));
        let hov = ui.rect_contains_pointer(track);

        if self.sb.active.is_none() && pressed && hov {
            if let Some(pp) = ptr {
                let w = self.view.1 - self.view.0;
                let zone = match zone_at(pp.x) {
                    Some(z) => z,
                    None => {
                        let c = t0 + ((pp.x - track.min.x) as f64 * spp) as i64;
                        let s0 = if m.alt { c - w / 2 } else { self.snap(c - w / 2, w) };
                        self.view = (s0, s0 + w);
                        Zone::Body
                    }
                };
                self.sb = Sb { active: Some(zone), frozen: (t0, t1), view0: self.view, press_x: pp.x, extra: 0.0 };
            }
        }

        if let Some(z) = self.sb.active {
            if !down { self.sb.active = None; }
            else if let Some(pp) = ptr {
                ctx.request_repaint();
                let (ft0, ft1) = self.sb.frozen;
                let inside = pp.x >= track.min.x && pp.x <= track.max.x;
                if inside { self.sb.extra = 0.0; }
                else {
                    let ov = if pp.x > track.max.x { pp.x - track.max.x } else { pp.x - track.min.x };
                    self.sb.extra += ov as f64 * 8.0 * dt as f64 * spp;
                }
                let px = pp.x.clamp(track.min.x, track.max.x);
                let cum = (px - self.sb.press_x) as f64 * spp + self.sb.extra;
                let d = cum.round() as i64;
                let (a, b) = self.sb.view0;
                let wid = b - a;
                let sym = m.ctrl || m.alt;
                let free = self.sb.extra != 0.0 || m.alt;
                let (mut ns, mut ne) = match z {
                    Zone::Body => (a + d, b + d),
                    Zone::Left => (a + d, if sym { b - d } else { b }),
                    Zone::Right => (if sym { a - d } else { a }, b + d),
                };
                if !free {
                    match z {
                        Zone::Body => { ns = self.snap(ns, wid); ne = ns + wid; }
                        Zone::Left => { ns = self.snap(ns, wid); if sym { ne = self.snap(ne, wid); } }
                        Zone::Right => { ne = self.snap(ne, wid); if sym { ns = self.snap(ns, wid); } }
                    }
                }
                if self.sb.extra == 0.0 {
                    match z {
                        Zone::Body => { if ft1 - wid >= ft0 { ns = ns.clamp(ft0, ft1 - wid); ne = ns + wid; } }
                        Zone::Left => { ns = ns.clamp(ft0, ne - MIN_SPAN); if sym { ne = ne.min(ft1); } }
                        Zone::Right => { ne = ne.clamp(ns + MIN_SPAN, ft1); if sym { ns = ns.max(ft0); } }
                    }
                }
                if ne - ns >= MIN_SPAN { self.view = (ns, ne); }
            }
        }

        let zone_hover = if hov { ptr.and_then(|pp| zone_at(pp.x)) } else { None };
        match self.sb.active.or(zone_hover) {
            Some(Zone::Left) | Some(Zone::Right) => ctx.set_cursor_icon(CursorIcon::ResizeHorizontal),
            Some(Zone::Body) => { self.hand = Some(self.sb.active.is_some()); }
            None => {}
        }
        let act = self.sb.active.is_some() || zone_hover.is_some();
        p.rect_filled(hrect, 0.0, Color32::from_rgba_unmultiplied(0, 204, 255, if act { 56 } else { 36 }));
        p.rect_stroke(hrect, 0.0, st(Color32::from_rgba_unmultiplied(0x66, 0xe0, 0xff, if act { 210 } else { 120 })));

        if let Some((s0, s1)) = self.selection {
            let (y0, y1) = (track.min.y + 2.0, track.min.y + 7.0);
            let seg = |a: f32, b: f32| -> Option<Rect> {
                let (a, b) = (a.clamp(track.min.x, track.max.x), b.clamp(track.min.x, track.max.x));
                if b - a < 0.5 && !(a > track.min.x && b < track.max.x) { return None; }
                Some(Rect::from_min_max(pos2(a, y0), pos2(b.max(a + 2.0), y1)))
            };
            let gray = Color32::from_rgb(112, 118, 128);
            let blue = Color32::from_rgb(0x00, 0xcc, 0xff);
            let (xa, xb) = (sx(s0), sx(s1));
            if let Some(r) = seg(xa, xb) { p.rect_filled(r, 0.0, gray); }
            let (va, vb) = (self.view.0.max(s0), self.view.1.min(s1));
            if vb > va { if let Some(r) = seg(sx(va), sx(vb)) { p.rect_filled(r, 0.0, blue); } }
            for x in [xa, xb] {
                if x >= track.min.x && x <= track.max.x {
                    p.line_segment([pos2(x, y0 - 1.0), pos2(x, y1 + 1.0)], st(if x >= sx(self.view.0) && x <= sx(self.view.1) { blue } else { gray }));
                }
            }
        }

        if let Some(t) = self.hover_time {
            let x = sx(t);
            if x >= track.min.x && x <= track.max.x {
                p.line_segment([pos2(x, track.min.y), pos2(x, track.max.y)], st(Color32::from_rgba_unmultiplied(0x66, 0xe0, 0xff, 170)));
            }
        }
    }

    // ================= zone de droite : dates + infos =================
    fn config_zone(&mut self, ui: &mut Ui, r: Rect) {
        let ctx = ui.ctx().clone();
        let mut v = self.view;
        let mut changed = false;
        for (k, id) in [Id::new("dt_start"), Id::new("dt_end")].into_iter().enumerate() {
            let y = r.min.y + k as f32 * (H + 6.0);
            let t = if k == 0 { &mut v.0 } else { &mut v.1 };
            changed |= datetime_field(ui, id, pos2(r.min.x, y), t);
            let cal_r = Rect::from_min_size(pos2(r.min.x + DT_W + 6.0, y), vec2(H, H));
            let oid = id.with("cal_open");
            let mut open = ctx.data(|d| d.get_temp::<bool>(oid)).unwrap_or(false);
            if icon_button(ui, id.with("calbtn"), cal_r, Icon::Calendar, "Calendrier") { open = !open; }
            if open && calendar_popup(&ctx, id.with("cal"), cal_r, &mut open, t) { changed = true; }
            ctx.data_mut(|d| d.insert_temp(oid, open));
        }
        if changed {
            if v.1 - v.0 < MIN_SPAN { if v.0 != self.view.0 { v.1 = v.0 + MIN_SPAN } else { v.0 = v.1 - MIN_SPAN } }
            self.view = v;
        }

        let info = Rect::from_min_max(pos2(r.min.x, r.min.y + 2.0 * (H + 6.0) + 6.0), r.max);
        let p = ui.painter_at(info);
        let lh = 16.0;
        let mut y = info.min.y;
        let dim = FontId::proportional(12.0);
        let max_rows = (((info.height() - 3.0 * lh) / lh).max(0.0)) as usize;
        if let Some(hb) = &self.hover_bar {
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, fmt_range(hb.t0, hb.t1), dim.clone(), TEXT_DIM);
            y += lh;
            let tot: i64 = hb.apps.iter().map(|a| a.1).sum();
            let clk: i64 = hb.apps.iter().map(|a| a.2).sum();
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, format!("{} touches · {} clics", fmt_int(tot), fmt_int(clk)), FontId::proportional(13.0), TEXT);
            y += lh + 4.0;
            let mut a = hb.apps.clone();
            a.sort_by(|x, z| z.1.cmp(&x.1).then(x.0.cmp(&z.0)));
            for (id, k, c) in a.iter().take(max_rows) {
                let hot = self.hl == Some(*id);
                let row = Rect::from_min_size(pos2(info.min.x, y), vec2(info.width(), lh));
                if hot { p.rect_filled(row, 0.0, BG3); }
                p.rect_filled(Rect::from_min_size(pos2(info.min.x + 2.0, y + 3.0), vec2(9.0, 9.0)), 0.0, self.app_color(*id));
                p.text(pos2(info.min.x + 16.0, y), Align2::LEFT_TOP, self.app_name(*id), dim.clone(), if hot { Color32::WHITE } else { TEXT });
                p.text(pos2(info.max.x - 2.0, y), Align2::RIGHT_TOP, format!("{} · {}", fmt_int(*k), fmt_int(*c)), dim.clone(), if hot { Color32::WHITE } else { TEXT_DIM });
                y += lh;
            }
        } else if let Some(id) = self.hl {
            let (k, c) = self.present.iter().find(|a| a.0 == id).map(|a| (a.1, a.2)).unwrap_or((0, 0));
            let total: i64 = self.present.iter().map(|a| a.1).sum::<i64>().max(1);
            p.rect_filled(Rect::from_min_size(pos2(info.min.x, y + 2.0), vec2(10.0, 10.0)), 0.0, self.app_color(id));
            p.text(pos2(info.min.x + 16.0, y), Align2::LEFT_TOP, self.app_name(id), FontId::proportional(13.0), TEXT);
            y += lh + 4.0;
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, format!("{} touches · {} clics", fmt_int(k), fmt_int(c)), dim.clone(), TEXT);
            y += lh;
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, format!("{:.1} % des touches affichées", k as f64 * 100.0 / total as f64), dim.clone(), TEXT_DIM);
        } else if let Some(si) = &self.sel_info {
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, "Sélection", FontId::proportional(11.0), ACCENT);
            y += lh;
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, fmt_range(si.a, si.b), dim.clone(), TEXT_DIM);
            y += lh;
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, format!("{} touches · {} clics", fmt_int(si.keys), fmt_int(si.clicks)), dim.clone(), TEXT);
            if si.partial {
                y += lh;
                p.text(pos2(info.min.x, y), Align2::LEFT_TOP, "(se prolonge hors de la frise visible)", FontId::proportional(10.5), TEXT_DIM);
            }
        } else if self.selection.is_some() {
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, "Sélection", FontId::proportional(11.0), ACCENT);
            y += lh;
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, "hors de la frise visible", dim.clone(), TEXT_DIM);
        } else {
            let tot: i64 = self.present.iter().map(|a| a.1).sum();
            let clk: i64 = self.present.iter().map(|a| a.2).sum();
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, format!("Plage : {}", fmt_span(self.view.1 - self.view.0)), dim.clone(), TEXT_DIM);
            y += lh;
            p.text(pos2(info.min.x, y), Align2::LEFT_TOP, format!("{} touches · {} clics", fmt_int(tot), fmt_int(clk)), dim.clone(), TEXT_DIM);
        }
    }

    // ================= onglets =================
    fn tab_bar(&mut self, ui: &mut Ui, r: Rect) {
        let mut x = r.min.x;
        for (tab, label) in [(Tab::Keyboard, "Clavier"), (Tab::Mouse, "Souris")] {
            let rect = Rect::from_min_size(pos2(x, r.min.y), vec2(96.0, r.height()));
            let resp = ui.interact(rect, Id::new(label), Sense::click());
            let sel = self.tab == tab;
            if resp.hovered() && !sel { ui.painter().rect_filled(rect, 0.0, BG2); }
            ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(13.0), if sel { TEXT } else { TEXT_DIM });
            if sel { ui.painter().rect_filled(Rect::from_min_max(pos2(rect.min.x, rect.max.y - 2.0), rect.max), 0.0, ACCENT); }
            if resp.clicked() { self.tab = tab; }
            x += 100.0;
        }
    }

    fn main_zone(&mut self, ui: &mut Ui, r: Rect) {
        let (v0, v1) = self.view;
        let (period, empty) = match self.selection {
            Some((s0, s1)) => { let (a, b) = (s0.max(v0), s1.min(v1)); if b > a { ((a, b), false) } else { ((0, 1), true) } }
            None => ((v0, v1), false),
        };
        let colors: HashMap<i64, Color32> = self.apps.keys().map(|k| (*k, self.app_color(*k))).collect();
        match self.tab {
            Tab::Keyboard => {
                let env = KbEnv { period, empty, data_range: self.data_range, hidden: &self.hidden, apps: &self.apps, colors: &colors };
                self.kb.ui(ui, r, &env);
            }
            Tab::Mouse => {
                let env = MouseEnv { period, empty, data_range: self.data_range, hidden: &self.hidden, apps: &self.apps, colors: &colors };
                self.mouse.ui(ui, r, &env);
            }
        }
    }

    fn footer(&mut self, ui: &mut Ui) {
        let g = self.globals.clone();
        ui.horizontal(|ui| {
            let dim = |s: &str| egui::RichText::new(s.to_owned()).color(TEXT_DIM);
            ui.label(dim("Touches")); ui.label(fmt_int(g.keys));
            ui.add_space(14.0);
            ui.label(dim("Clics")); ui.label(fmt_int(g.clicks));
            ui.add_space(14.0);
            ui.label(dim("Temps d'appui"));
            ui.label(format!("{}{}", fmt_dur(g.press_ms), if g.press_estimated { " (estimé)" } else { "" }));
            ui.add_space(14.0);
            ui.label(dim("Enregistrement")); ui.label(format!("{} j", g.days));
            ui.add_space(14.0);
            ui.label(dim("Base"));
            let r = ui.add(egui::Label::new(fmt_bytes(g.db_bytes)).sense(Sense::click()));
            r.on_hover_text("Gestion des données (bientôt)").on_hover_cursor(CursorIcon::PointingHand);
        });
    }
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) { self.update_inner(ctx); }
}
