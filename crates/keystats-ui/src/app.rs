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
mod filters;
mod helpers;
mod loading;
mod panels;
mod scrollbar;
mod timeline;

use helpers::{hsv, sel_from_str, sel_to_str};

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
}

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _f: &mut eframe::Frame) { self.update_inner(ctx); }
}
