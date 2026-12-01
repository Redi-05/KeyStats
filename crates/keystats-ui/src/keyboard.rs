//! Onglet Clavier : clavier en heatmap, filtre de touches, layouts, panneau de stats (touche, multi-sélection ou global).
use crate::data::AppMeta;
use crate::icons::Icon;
use crate::keydata::{self, DetailSel, KMsg, KReq, KeyDetail, KeysResult, KeyTotals};
use crate::theme::*;
use crate::timectl::{fmt_range, local_naive};
use crate::ui_extra::*;
use crate::widgets::{clicked_outside, icon_toggle, popup, tri, H};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Id, Rect, Sense, Stroke, Ui};
use std::collections::{HashMap, HashSet};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{Receiver, Sender};
use std::sync::Arc;
use std::time::{Duration, Instant};

pub struct KbEnv<'a> {
    /// Période prise en compte : sélection ∩ frise visible, ou toute la frise visible.
    pub period: (i64, i64),
    /// Sélection entièrement hors de la frise visible : aucune donnée.
    pub empty: bool,
    pub data_range: (i64, i64),
    pub hidden: &'a HashSet<i64>,
    pub apps: &'a HashMap<i64, AppMeta>,
    pub colors: &'a HashMap<i64, Color32>,
}

// ---------------- layouts ----------------
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Layout { QwertyUs, QwertyIso, AzertyFr, AzertyBe, QwertzDe }

impl Layout {
    const ALL: [Layout; 5] = [Layout::QwertyUs, Layout::QwertyIso, Layout::AzertyFr, Layout::AzertyBe, Layout::QwertzDe];
    fn name(self) -> &'static str {
        match self {
            Layout::QwertyUs => "QWERTY (US)", Layout::QwertyIso => "QWERTY (ISO)", Layout::AzertyFr => "AZERTY (FR)",
            Layout::AzertyBe => "AZERTY (BE)", Layout::QwertzDe => "QWERTZ (DE)",
        }
    }
    fn iso(self) -> bool { self != Layout::QwertyUs }
    fn label(self, id: i64) -> Option<&'static str> {
        let o = match self {
            Layout::AzertyFr => az_fr(id),
            Layout::AzertyBe => az_be(id).or_else(|| az_fr(id)),
            Layout::QwertzDe => qwertz(id),
            _ => None,
        };
        o.or_else(|| {
            if self == Layout::QwertyIso && id == 0x02B { return Some("#"); }
            if self == Layout::QwertyIso && id == 0x056 { return Some("\\"); }
            us(id)
        })
    }
}

fn us(id: i64) -> Option<&'static str> {
    Some(match id {
        0x029 => "`", 0x002 => "1", 0x003 => "2", 0x004 => "3", 0x005 => "4", 0x006 => "5", 0x007 => "6", 0x008 => "7",
        0x009 => "8", 0x00A => "9", 0x00B => "0", 0x00C => "-", 0x00D => "=",
        0x010 => "Q", 0x011 => "W", 0x012 => "E", 0x013 => "R", 0x014 => "T", 0x015 => "Y", 0x016 => "U", 0x017 => "I",
        0x018 => "O", 0x019 => "P", 0x01A => "[", 0x01B => "]", 0x02B => "\\",
        0x01E => "A", 0x01F => "S", 0x020 => "D", 0x021 => "F", 0x022 => "G", 0x023 => "H", 0x024 => "J", 0x025 => "K",
        0x026 => "L", 0x027 => ";", 0x028 => "'",
        0x056 => "<", 0x02C => "Z", 0x02D => "X", 0x02E => "C", 0x02F => "V", 0x030 => "B", 0x031 => "N", 0x032 => "M",
        0x033 => ",", 0x034 => ".", 0x035 => "/",
        _ => return None,
    })
}
fn az_fr(id: i64) -> Option<&'static str> {
    Some(match id {
        0x029 => "²", 0x002 => "&", 0x003 => "é", 0x004 => "\"", 0x005 => "'", 0x006 => "(", 0x007 => "-", 0x008 => "è",
        0x009 => "_", 0x00A => "ç", 0x00B => "à", 0x00C => ")", 0x00D => "=",
        0x010 => "A", 0x011 => "Z", 0x01A => "^", 0x01B => "$", 0x02B => "*",
        0x01E => "Q", 0x027 => "M", 0x028 => "ù", 0x056 => "<",
        0x02C => "W", 0x032 => ",", 0x033 => ";", 0x034 => ":", 0x035 => "!",
        _ => return None,
    })
}
fn az_be(id: i64) -> Option<&'static str> {
    Some(match id {
        0x007 => "§", 0x009 => "!", 0x00C => ")", 0x00D => "-", 0x01A => "^", 0x01B => "$", 0x02B => "µ",
        0x033 => ";", 0x034 => ":", 0x035 => "=",
        _ => return None,
    })
}
fn qwertz(id: i64) -> Option<&'static str> {
    Some(match id {
        0x029 => "^", 0x00C => "ß", 0x00D => "´", 0x015 => "Z", 0x02C => "Y", 0x01A => "Ü", 0x01B => "+", 0x02B => "#",
        0x027 => "Ö", 0x028 => "Ä", 0x056 => "<", 0x035 => "-",
        _ => return None,
    })
}
fn fixed(id: i64) -> Option<&'static str> {
    Some(match id {
        0x001 => "Échap", 0x00E => "Retour", 0x00F => "Tab", 0x01C => "Entrée", 0x01D | 0x11D => "Ctrl", 0x02A | 0x036 => "Maj",
        0x037 => "*", 0x038 => "Alt", 0x039 => "Espace", 0x03A => "Verr Maj",
        0x03B => "F1", 0x03C => "F2", 0x03D => "F3", 0x03E => "F4", 0x03F => "F5", 0x040 => "F6", 0x041 => "F7", 0x042 => "F8",
        0x043 => "F9", 0x044 => "F10", 0x057 => "F11", 0x058 => "F12",
        0x045 => "Verr Num", 0x046 => "Arrêt défil", 0x213 => "Pause", 0x22C => "Impr",
        0x047 => "7", 0x048 => "8", 0x049 => "9", 0x04A => "-", 0x04B => "4", 0x04C => "5", 0x04D => "6", 0x04E => "+",
        0x04F => "1", 0x050 => "2", 0x051 => "3", 0x052 => "0", 0x053 => ".", 0x11C => "Entrée", 0x135 => "/",
        0x138 => "Alt Gr", 0x147 => "Origine", 0x149 => "Pg préc.", 0x14F => "Fin", 0x151 => "Pg suiv.", 0x152 => "Inser",
        0x153 => "Suppr", 0x15B | 0x15C => "Win", 0x15D => "Menu",
        0x148 => "Haut", 0x150 => "Bas", 0x14B => "Gauche", 0x14D => "Droite",
        0x27C => "F13", 0x27D => "F14", 0x27E => "F15", 0x27F => "F16", 0x280 => "F17", 0x281 => "F18", 0x282 => "F19",
        0x283 => "F20", 0x284 => "F21", 0x285 => "F22", 0x286 => "F23", 0x287 => "F24",
        0x2AD => "Muet", 0x2AE => "Vol -", 0x2AF => "Vol +", 0x2B0 => "Piste +", 0x2B1 => "Piste -", 0x2B2 => "Stop",
        0x2B3 => "Lecture", 0x2B4 => "Mail", 0x2B5 => "Média", 0x2B6 => "App 1", 0x2B7 => "App 2",
        0x2A6 => "Nav. préc.", 0x2A7 => "Nav. suiv.", 0x2A8 => "Actualiser", 0x2A9 => "Nav. stop", 0x2AA => "Recherche",
        0x2AB => "Favoris", 0x2AC => "Accueil", 0x25F => "Veille", 0x203 => "Ctrl+Pause", 0x2FA => "Play", 0x2FB => "Zoom",
        _ => return None,
    })
}

// ---------------- géométrie (unités de touche) ----------------
type P = (f32, f32, f32, f32);
struct K { id: i64, parts: Vec<P> }
fn k(id: i64, x: f32, y: f32, w: f32, h: f32) -> K { K { id, parts: vec![(x, y, w, h)] } }
fn shift(v: Vec<K>, dx: f32, dy: f32) -> Vec<K> {
    v.into_iter().map(|key| K { id: key.id, parts: key.parts.into_iter().map(|(x, y, w, h)| (x + dx, y + dy, w, h)).collect() }).collect()
}

fn main_block(iso: bool) -> Vec<K> {
    let mut v = vec![];
    for (i, id) in std::iter::once(0x029_i64).chain(0x002..=0x00D_i64).enumerate() { v.push(k(id, i as f32, 0.0, 1.0, 1.0)); }
    v.push(k(0x00E, 13.0, 0.0, 2.0, 1.0));
    v.push(k(0x00F, 0.0, 1.0, 1.5, 1.0));
    for (i, id) in (0x010..=0x01B_i64).enumerate() { v.push(k(id, 1.5 + i as f32, 1.0, 1.0, 1.0)); }
    if iso { v.push(K { id: 0x01C, parts: vec![(13.5, 1.0, 1.5, 1.0), (13.75, 2.0, 1.25, 1.0)] }); }
    else { v.push(k(0x02B, 13.5, 1.0, 1.5, 1.0)); }
    v.push(k(0x03A, 0.0, 2.0, 1.75, 1.0));
    for (i, id) in (0x01E..=0x028_i64).enumerate() { v.push(k(id, 1.75 + i as f32, 2.0, 1.0, 1.0)); }
    if iso { v.push(k(0x02B, 12.75, 2.0, 1.0, 1.0)); } else { v.push(k(0x01C, 12.75, 2.0, 2.25, 1.0)); }
    if iso { v.push(k(0x02A, 0.0, 3.0, 1.25, 1.0)); v.push(k(0x056, 1.25, 3.0, 1.0, 1.0)); }
    else { v.push(k(0x02A, 0.0, 3.0, 2.25, 1.0)); }
    for (i, id) in (0x02C..=0x035_i64).enumerate() { v.push(k(id, 2.25 + i as f32, 3.0, 1.0, 1.0)); }
    v.push(k(0x036, 12.25, 3.0, 2.75, 1.0));
    v.push(k(0x01D, 0.0, 4.0, 1.25, 1.0));
    v.push(k(0x15B, 1.25, 4.0, 1.25, 1.0));
    v.push(k(0x038, 2.5, 4.0, 1.25, 1.0));
    v.push(k(0x039, 3.75, 4.0, 6.25, 1.0));
    v.push(k(0x138, 10.0, 4.0, 1.25, 1.0));
    v.push(k(0x15C, 11.25, 4.0, 1.25, 1.0));
    v.push(k(0x15D, 12.5, 4.0, 1.25, 1.0));
    v.push(k(0x11D, 13.75, 4.0, 1.25, 1.0));
    v
}
fn fn_row() -> Vec<K> {
    let mut v = vec![k(0x001, 0.0, 0.0, 1.0, 1.0)];
    for (i, id) in [0x03B_i64, 0x03C, 0x03D, 0x03E].into_iter().enumerate() { v.push(k(id, 2.0 + i as f32, 0.0, 1.0, 1.0)); }
    for (i, id) in [0x03F_i64, 0x040, 0x041, 0x042].into_iter().enumerate() { v.push(k(id, 6.5 + i as f32, 0.0, 1.0, 1.0)); }
    for (i, id) in [0x043_i64, 0x044, 0x057, 0x058].into_iter().enumerate() { v.push(k(id, 11.0 + i as f32, 0.0, 1.0, 1.0)); }
    v
}
fn nav_block() -> Vec<K> {
    vec![
        k(0x152, 0.0, 0.0, 1.0, 1.0), k(0x147, 1.0, 0.0, 1.0, 1.0), k(0x149, 2.0, 0.0, 1.0, 1.0),
        k(0x153, 0.0, 1.0, 1.0, 1.0), k(0x14F, 1.0, 1.0, 1.0, 1.0), k(0x151, 2.0, 1.0, 1.0, 1.0),
        k(0x148, 1.0, 3.0, 1.0, 1.0), k(0x14B, 0.0, 4.0, 1.0, 1.0), k(0x150, 1.0, 4.0, 1.0, 1.0), k(0x14D, 2.0, 4.0, 1.0, 1.0),
    ]
}
fn psb() -> Vec<K> { vec![k(0x22C, 0.0, 0.0, 1.0, 1.0), k(0x046, 1.0, 0.0, 1.0, 1.0), k(0x213, 2.0, 0.0, 1.0, 1.0)] }
fn numpad() -> Vec<K> {
    vec![
        k(0x045, 0.0, 0.0, 1.0, 1.0), k(0x135, 1.0, 0.0, 1.0, 1.0), k(0x037, 2.0, 0.0, 1.0, 1.0), k(0x04A, 3.0, 0.0, 1.0, 1.0),
        k(0x047, 0.0, 1.0, 1.0, 1.0), k(0x048, 1.0, 1.0, 1.0, 1.0), k(0x049, 2.0, 1.0, 1.0, 1.0), k(0x04E, 3.0, 1.0, 1.0, 2.0),
        k(0x04B, 0.0, 2.0, 1.0, 1.0), k(0x04C, 1.0, 2.0, 1.0, 1.0), k(0x04D, 2.0, 2.0, 1.0, 1.0),
        k(0x04F, 0.0, 3.0, 1.0, 1.0), k(0x050, 1.0, 3.0, 1.0, 1.0), k(0x051, 2.0, 3.0, 1.0, 1.0), k(0x11C, 3.0, 3.0, 1.0, 2.0),
        k(0x052, 0.0, 4.0, 2.0, 1.0), k(0x053, 2.0, 4.0, 1.0, 1.0),
    ]
}
fn row_of(ids: &[i64], kw: f32) -> (Vec<K>, f32, f32) {
    (ids.iter().enumerate().map(|(i, id)| k(*id, i as f32 * kw, 0.0, kw, 1.0)).collect(), ids.len() as f32 * kw, 1.0)
}

#[derive(Clone, Copy)]
struct Opts { extra: bool, counts: bool }

struct Geo { keys: Vec<K>, w: f32, h: f32 }

fn build(iso: bool, o: &Opts, result_ids: &[i64]) -> Geo {
    let oy = 1.5;
    let mut keys = shift(main_block(iso), 0.0, oy);
    keys.extend(fn_row());
    let mut x = 15.25;
    keys.extend(shift(nav_block(), x, oy));
    keys.extend(shift(psb(), x, 0.0));
    x += 3.25;
    keys.extend(shift(numpad(), x, oy));
    x += 4.0;
    let (main_w, main_h) = (x, oy + 5.0);
    let mut h = main_h;
    if o.extra {
        let mut blocks: Vec<(Vec<K>, f32, f32)> = vec![];
        if !iso { blocks.push((vec![k(0x056, 0.0, 0.0, 1.0, 1.0)], 1.0, 1.0)); }
        let f_ids: Vec<K> = (0x27C..=0x287_i64).enumerate().map(|(i, id)| k(id, (i % 6) as f32, (i / 6) as f32, 1.0, 1.0)).collect();
        blocks.push((f_ids, 6.0, 2.0));
        blocks.push(row_of(&[0x2AD, 0x2AE, 0x2AF, 0x2B1, 0x2B0, 0x2B2, 0x2B3], 1.5));
        blocks.push(row_of(&[0x2A6, 0x2A7, 0x2A8, 0x2A9, 0x2AA, 0x2AB, 0x2AC], 1.5));
        blocks.push(row_of(&[0x2B4, 0x2B5, 0x2B6, 0x2B7, 0x25F, 0x203, 0x2FA, 0x2FB], 1.5));
        let mut drawn: HashSet<i64> = keys.iter().map(|key| key.id).collect();
        for (b, _, _) in &blocks { for key in b { drawn.insert(key.id); } }
        let mut unknown: Vec<i64> = result_ids.iter().copied().filter(|i| !drawn.contains(i)).collect();
        unknown.sort();
        if !unknown.is_empty() {
            let rows = (unknown.len() + 7) / 8;
            let v: Vec<K> = unknown.iter().enumerate().map(|(i, id)| k(*id, (i % 8) as f32 * 1.5, (i / 8) as f32, 1.5, 1.0)).collect();
            blocks.push((v, unknown.len().min(8) as f32 * 1.5, rows as f32));
        }
        let (mut cx, mut cy, mut rh) = (0.0_f32, main_h + 0.75, 0.0_f32);
        for (b, bw, bh) in blocks {
            if cx > 0.0 && cx + bw > main_w { cx = 0.0; cy += rh + 0.5; rh = 0.0; }
            keys.extend(shift(b, cx, cy));
            cx += bw + 0.5;
            rh = rh.max(bh);
        }
        h = cy + rh;
    }
    Geo { keys, w: main_w, h }
}

// ---------------- couleurs ----------------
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
fn lum(c: Color32) -> f32 { 0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32 }

const SCALES: [&str; 4] = ["Linéaire", "Logarithmique", "Racine carrée", "Par rang"];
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

// ---------------- formats ----------------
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
fn fmt_ts(t: i64) -> String { local_naive(t).format("%d/%m/%Y %H:%M").to_string() }

// ---------------- agrégats ----------------
fn opt_min(a: Option<i64>, b: Option<i64>) -> Option<i64> { match (a, b) { (Some(x), Some(y)) => Some(x.min(y)), (x, None) => x, (None, y) => y } }
fn opt_max(a: Option<i64>, b: Option<i64>) -> Option<i64> { match (a, b) { (Some(x), Some(y)) => Some(x.max(y)), (x, None) => x, (None, y) => y } }
fn add_totals(a: &mut KeyTotals, b: &KeyTotals) {
    a.n += b.n; a.p_n += b.p_n; a.p_sum += b.p_sum; a.legacy_n += b.legacy_n; a.g_n += b.g_n; a.g_sum += b.g_sum;
    a.p_min = opt_min(a.p_min, b.p_min); a.p_max = opt_max(a.p_max, b.p_max); a.g_min = opt_min(a.g_min, b.g_min);
}
fn key_press_ms(t: &KeyTotals, avg_global: f64) -> f64 {
    let avg = if t.p_n > 0 { t.p_sum as f64 / t.p_n as f64 } else { avg_global };
    t.p_sum as f64 + t.legacy_n as f64 * avg
}

struct Derived { total: i64, used: usize, press_ms: f64, avg_press: f64, rank: Vec<(i64, i64)>, agg: KeyTotals }

const AVG_LABELS: [&str; 6] = ["min", "h", "j", "sem", "mois", "an"];
const AVG_SECS: [f64; 6] = [60.0, 3600.0, 86_400.0, 604_800.0, 2_629_800.0, 31_557_600.0];

pub struct Keyboard {
    tx: Sender<(u64, KReq)>,
    rx: Receiver<KMsg>,
    latest: Arc<AtomicU64>,
    req: u64,
    result: Option<KeysResult>,
    detail: Option<KeyDetail>,
    layout: Layout,
    opt: Opts,
    scale: usize,
    filter_mode: bool,
    drag_target: Option<bool>,
    disabled: HashSet<i64>,
    pinned: HashSet<i64>,
    avg_unit: usize,
    last_q: Option<((i64, i64), Vec<i64>)>,
    last_dq: Option<(DetailSel, (i64, i64), Vec<i64>)>,
    last_send: Instant,
    last_full: Instant,
}

impl Keyboard {
    pub fn new(ctx: egui::Context, path: std::path::PathBuf) -> Self {
        let latest = Arc::new(AtomicU64::new(0));
        let (tx, rx) = keydata::spawn(path, ctx, latest.clone());
        Self {
            tx, rx, latest, req: 0, result: None, detail: None, layout: Layout::AzertyFr,
            opt: Opts { extra: true, counts: true },
            scale: 1, filter_mode: false, drag_target: None, disabled: HashSet::new(), pinned: HashSet::new(), avg_unit: 1,
            last_q: None, last_dq: None, last_send: Instant::now() - Duration::from_secs(10), last_full: Instant::now(),
        }
    }

    /// Réglages à conserver entre deux lancements / mises à jour.
    pub fn export(&self) -> Vec<(String, String)> {
        let li = Layout::ALL.iter().position(|l| *l == self.layout).unwrap_or(2);
        let mut dis: Vec<i64> = self.disabled.iter().copied().filter(|i| *i < 0x1000).collect();
        dis.sort();
        vec![
            ("kb.layout".into(), li.to_string()),
            ("kb.extra".into(), self.opt.extra.to_string()),
            ("kb.counts".into(), self.opt.counts.to_string()),
            ("kb.scale".into(), self.scale.to_string()),
            ("kb.avg_unit".into(), self.avg_unit.to_string()),
            ("kb.disabled".into(), dis.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",")),
        ]
    }

    pub fn import(&mut self, m: &HashMap<String, String>) {
        if let Some(l) = m.get("kb.layout").and_then(|s| s.parse::<usize>().ok()).and_then(|i| Layout::ALL.get(i)) { self.layout = *l; }
        if let Some(b) = m.get("kb.extra").and_then(|s| s.parse::<bool>().ok()) { self.opt.extra = b; }
        if let Some(b) = m.get("kb.counts").and_then(|s| s.parse::<bool>().ok()) { self.opt.counts = b; }
        if let Some(i) = m.get("kb.scale").and_then(|s| s.parse::<usize>().ok()) { if i < SCALES.len() { self.scale = i; } }
        if let Some(i) = m.get("kb.avg_unit").and_then(|s| s.parse::<usize>().ok()) { if i < AVG_LABELS.len() { self.avg_unit = i; } }
        if let Some(s) = m.get("kb.disabled") { self.disabled = s.split(',').filter_map(|x| x.trim().parse::<i64>().ok()).collect(); }
    }

    fn key_name(&self, id: i64) -> String {
        self.layout.label(id).map(|s| s.to_string())
            .or_else(|| fixed(id).map(|s| s.to_string()))
            .or_else(|| self.result.as_ref().and_then(|r| r.names.get(&id).cloned()))
            .unwrap_or_else(|| format!("#{id:X}"))
    }

    fn poll(&mut self) {
        while let Ok(m) = self.rx.try_recv() {
            match m { KMsg::Keys(r) => self.result = Some(r), KMsg::Detail(d) => self.detail = Some(d) }
        }
    }

    fn send(&mut self, r: KReq) {
        self.req += 1;
        self.latest.store(self.req, Ordering::Relaxed);
        let _ = self.tx.send((self.req, r));
    }

    fn derive(&self) -> Derived {
        let mut d = Derived { total: 0, used: 0, press_ms: 0.0, avg_press: 0.0, rank: vec![], agg: KeyTotals::default() };
        let Some(res) = &self.result else { return d };
        for (id, t) in &res.by_key {
            if self.disabled.contains(id) || t.n == 0 { continue; }
            d.total += t.n;
            d.used += 1;
            d.press_ms += key_press_ms(t, res.avg_press_ms);
            add_totals(&mut d.agg, t);
            d.rank.push((*id, t.n));
        }
        d.rank.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
        d.avg_press = if d.total > 0 { d.press_ms / d.total as f64 } else { 0.0 };
        d
    }

    pub fn ui(&mut self, ui: &mut Ui, r: Rect, env: &KbEnv) {
        let ctx = ui.ctx().clone();
        self.poll();

        // période = sélection de la frise ∩ frise visible (ou toute la frise visible)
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
        let ready = self.last_send.elapsed() >= Duration::from_millis(120);
        if (changed || self.last_full.elapsed() > Duration::from_secs(60)) && ready {
            self.send(KReq::Keys { from, to, hidden: hid.clone() });
            self.last_q = Some(q);
            self.last_send = Instant::now();
            self.last_full = Instant::now();
        } else if changed { ctx.request_repaint_after(Duration::from_millis(130)); }

        let right_w = (r.width() * 0.34).clamp(300.0, 520.0);
        let kb_area = Rect::from_min_max(r.min, pos2(r.max.x - right_w - 10.0, r.max.y));
        let panel = Rect::from_min_max(pos2(r.max.x - right_w, r.min.y), r.max);
        let strip_h = 38.0;
        let aside = Rect::from_min_max(pos2(kb_area.min.x, kb_area.min.y + strip_h), kb_area.max);

        let fb = Rect::from_min_size(pos2(kb_area.max.x - H - 8.0, kb_area.min.y + 8.0), vec2(H, H));
        let lb = Rect::from_min_size(pos2(fb.min.x - 8.0 - 150.0, fb.min.y), vec2(150.0, H));
        let abtn = |i: usize| Rect::from_min_size(pos2(fb.max.x - 108.0, fb.max.y + 6.0 + i as f32 * (H + 4.0)), vec2(108.0, H));
        let mut btn_rects = vec![fb, lb];
        if self.filter_mode { btn_rects.push(abtn(0)); btn_rects.push(abtn(1)); }

        let der = self.derive();
        let counts: HashMap<i64, i64> = self.result.as_ref().map(|res| res.by_key.iter().map(|(k, t)| (*k, t.n)).collect()).unwrap_or_default();
        let result_ids: Vec<i64> = counts.iter().filter(|(_, n)| **n > 0).map(|(k, _)| *k).collect();
        let max = counts.iter().filter(|(k, _)| !self.disabled.contains(k)).map(|(_, n)| *n).max().unwrap_or(0);
        let mut sorted: Vec<i64> = counts.iter().filter(|(k, n)| !self.disabled.contains(k) && **n > 0).map(|(_, n)| *n).collect();
        sorted.sort();

        ui.painter().rect_filled(kb_area, 0.0, BG0);
        let geo = build(self.layout.iso(), &self.opt, &result_ids);
        let pad = 12.0;
        let u = ((kb_area.width() - 2.0 * pad) / geo.w).min((kb_area.height() - strip_h - pad) / geo.h).clamp(14.0, 64.0);
        let origin = pos2(kb_area.center().x - geo.w * u / 2.0, kb_area.min.y + strip_h);
        let (fs, cs) = ((u * 0.28).clamp(8.0, 14.0), (u * 0.22).clamp(7.0, 11.0));
        let p = ui.painter_at(kb_area);
        let ptr = ctx.input(|i| i.pointer.hover_pos());
        let on_btn = ptr.map_or(false, |pp| btn_rects.iter().any(|b| b.contains(pp)));
        let mut hovered_key: Option<i64> = None;
        let mut draw_order: Vec<(usize, bool)> = vec![];
        for (idx, key) in geo.keys.iter().enumerate() {
            let rects: Vec<Rect> = key.parts.iter().map(|(x, y, w, h)| Rect::from_min_size(origin + vec2(x * u, y * u), vec2(w * u, h * u))).collect();
            let over = !on_btn && ptr.map_or(false, |pp| aside.contains(pp)) && rects.iter().any(|rc| ui.rect_contains_pointer(*rc));
            if over { hovered_key = Some(key.id); }
            draw_order.push((idx, over));
        }
        draw_order.sort_by_key(|(_, over)| *over);

        let (clicked, pressed, down, mods) = ctx.input(|i| (i.pointer.primary_clicked(), i.pointer.primary_pressed(), i.pointer.primary_down(), i.modifiers));
        if self.filter_mode {
            if pressed { if let Some(id) = hovered_key { self.drag_target = Some(self.disabled.contains(&id)); } }
            if !down { self.drag_target = None; }
            if let (Some(enable), Some(id)) = (self.drag_target, hovered_key) {
                if enable { self.disabled.remove(&id); } else { self.disabled.insert(id); }
            }
        } else {
            self.drag_target = None;
            if clicked {
                if let Some(id) = hovered_key {
                    if mods.shift || mods.ctrl || mods.command {
                        if !self.pinned.remove(&id) { self.pinned.insert(id); }
                    } else { self.pinned.clear(); self.pinned.insert(id); }
                } else if let Some(pp) = ctx.input(|i| i.pointer.interact_pos()) {
                    if aside.contains(pp) && !on_btn && ctx.layer_id_at(pp) == Some(ui.layer_id()) { self.pinned.clear(); }
                }
            }
        }

        let mut shown: Vec<i64> = if !self.pinned.is_empty() { self.pinned.iter().copied().collect() } else { hovered_key.into_iter().collect() };
        shown.sort();
        let dsel = if shown.is_empty() {
            let mut ex: Vec<i64> = self.disabled.iter().copied().collect();
            ex.sort();
            DetailSel { keys: vec![], global: true, excl: ex }
        } else { DetailSel { keys: shown.clone(), global: false, excl: vec![] } };
        {
            let dq = (dsel.clone(), period, hid.clone());
            let dchanged = self.last_dq.as_ref() != Some(&dq);
            let new_sel = self.last_dq.as_ref().map_or(true, |d| d.0 != dsel);
            if dchanged && (ready || new_sel) {
                self.send(KReq::Detail { sel: dsel.clone(), from, to, hidden: hid.clone() });
                self.last_dq = Some(dq);
            } else if dchanged { ctx.request_repaint_after(Duration::from_millis(130)); }
        }

        for (idx, over) in draw_order {
            let key = &geo.keys[idx];
            let rects: Vec<Rect> = key.parts.iter().map(|(x, y, w, h)| Rect::from_min_size(origin + vec2(x * u, y * u), vec2(w * u, h * u)).shrink(1.5)).collect();
            let n = counts.get(&key.id).copied().unwrap_or(0);
            let off = self.disabled.contains(&key.id);
            let fill = if off { Color32::from_rgb(20, 21, 23) } else if n == 0 { BG2 } else { heat(norm(self.scale, n, max, &sorted)) };
            let is_pinned = self.pinned.contains(&key.id);
            let stroke = if is_pinned { Stroke::new(2.0_f32, ACCENT_HI) } else if over { st(ACCENT_HI) } else if self.filter_mode && !off { st(ACCENT) } else if off { st(BG2) } else { st(BG0) };
            for rc in &rects { p.rect_filled(*rc, 0.0, fill); }
            for rc in &rects { p.rect_stroke(*rc, 0.0, stroke); }
            let tc = if off { Color32::from_rgb(70, 72, 78) } else if lum(fill) > 150.0 { Color32::from_rgb(20, 22, 25) } else { Color32::from_rgb(235, 238, 240) };
            let r0 = rects[0];
            let last = rects[rects.len() - 1];
            match key.id {
                0x148 | 0x150 | 0x14B | 0x14D => {
                    let (dx, dy) = match key.id { 0x148 => (0.0, -1.0), 0x150 => (0.0, 1.0), 0x14B => (-1.0, 0.0), _ => (1.0, 0.0) };
                    tri(ui, pos2(r0.center().x, r0.min.y + r0.height() * 0.38), dx, dy, tc);
                }
                0x039 => {}
                id => {
                    let mut lab = self.key_name(id);
                    let maxc = ((r0.width() / (fs * 0.55)) as usize).max(3);
                    if lab.chars().count() > maxc { lab = lab.chars().take(maxc).collect(); }
                    p.text(r0.min + vec2(4.0, 2.0), Align2::LEFT_TOP, lab, FontId::proportional(fs), tc);
                }
            }
            if self.opt.counts && u >= 30.0 && n > 0 && !off {
                p.text(pos2(last.center().x, last.max.y - 2.0), Align2::CENTER_BOTTOM, fmt_compact(n), FontId::proportional(cs), tc);
            }
        }
        if self.result.is_none() {
            p.text(kb_area.center(), Align2::CENTER_CENTER, "chargement…", FontId::proportional(14.0), TEXT_DIM);
        }

        self.legend(ui, kb_area, max, &sorted);
        self.layout_selector(ui, lb);
        if icon_toggle(ui, Id::new("kb_filter"), fb, Icon::Filter, "Filtrer les touches (maintenir le clic pour en balayer plusieurs)", self.filter_mode) {
            self.filter_mode = !self.filter_mode;
        }
        if self.filter_mode {
            let all_ids: Vec<i64> = self.result.as_ref().map(|res| res.by_key.keys().copied().collect()).unwrap_or_default();
            for (i, (label, on)) in [("Tout activer", true), ("Tout désactiver", false)].into_iter().enumerate() {
                let b = abtn(i);
                let rs = ui.interact(b, Id::new(("kb_all", i)), Sense::click());
                let c = edge(&ctx, Id::new(("kb_all", i)), b, rs.hovered());
                ui.painter().rect_filled(b, 0.0, BG1);
                ui.painter().rect_stroke(b, 0.0, st(c));
                ui.painter().text(b.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), TEXT);
                if rs.clicked() {
                    if on { self.disabled.clear(); }
                    else { for id in &all_ids { self.disabled.insert(*id); } for id in 0..0x300_i64 { self.disabled.insert(id); } }
                }
            }
        }

        self.detail_panel(ui, panel, env, period, &der, &shown);
    }

    fn layout_selector(&mut self, ui: &mut Ui, lb: Rect) {
        let ctx = ui.ctx().clone();
        let lid = Id::new("kb_layout");
        let mut open = ctx.data(|d| d.get_temp::<bool>(lid)).unwrap_or(false);
        let resp = ui.interact(lb, lid.with("btn"), Sense::click());
        let col = edge(&ctx, lid, lb, resp.hovered() || open);
        ui.painter().rect_filled(lb, 0.0, BG1);
        ui.painter().rect_stroke(lb, 0.0, st(col));
        ui.painter().text(pos2(lb.min.x + 8.0, lb.center().y), Align2::LEFT_CENTER, self.layout.name(), FontId::proportional(12.0), TEXT);
        tri(ui, pos2(lb.max.x - 10.0, lb.center().y), 0.0, 1.0, ICON);
        if resp.clicked() { open = !open; }
        let steps = crate::widgets::wheel_steps(ui, lid, resp.hovered());
        if steps != 0 {
            let i = Layout::ALL.iter().position(|l| *l == self.layout).unwrap_or(0) as i32;
            self.layout = Layout::ALL[(i - steps).clamp(0, Layout::ALL.len() as i32 - 1) as usize];
        }
        resp.on_hover_text("Disposition du clavier");
        if open {
            let mut layout = self.layout;
            let mut opt = self.opt;
            let (_, prect) = popup(&ctx, lid.with("pop"), Align2::RIGHT_TOP, pos2(lb.max.x, lb.max.y + 2.0), |ui| {
                let w = 230.0;
                ui.set_width(w);
                for l in Layout::ALL { if radio_row(ui, w, l.name(), layout == l) { layout = l; } }
                ui.add_space(4.0);
                ui.separator();
                check_row(ui, w, "Touches hors clavier (dessous)", &mut opt.extra);
                check_row(ui, w, "Nombre sur les touches", &mut opt.counts);
            });
            self.layout = layout;
            self.opt = opt;
            if clicked_outside(&ctx, &[prect, lb]) { open = false; }
        }
        ctx.data_mut(|d| d.insert_temp(lid, open));
    }

    fn legend(&mut self, ui: &mut Ui, area: Rect, max: i64, sorted: &[i64]) {
        let g = Rect::from_min_size(pos2(area.min.x + 10.0, area.min.y + 8.0), vec2(190.0, 12.0));
        let n = 48;
        for i in 0..n {
            let t0 = i as f32 / n as f32;
            let rc = Rect::from_min_max(pos2(g.min.x + g.width() * t0, g.min.y), pos2(g.min.x + g.width() * (i + 1) as f32 / n as f32 + 0.5, g.max.y));
            ui.painter().rect_filled(rc, 0.0, heat(t0 + 0.5 / n as f32));
        }
        ui.painter().rect_stroke(g, 0.0, st(BG3));
        for (t, al) in [(0.0_f32, Align2::LEFT_TOP), (0.5, Align2::CENTER_TOP), (1.0, Align2::RIGHT_TOP)] {
            let v = if t == 0.0 { 0 } else { unnorm(self.scale, t, max, sorted) };
            ui.painter().text(pos2(g.min.x + g.width() * t, g.max.y + 2.0), al, fmt_compact(v), FontId::proportional(10.0), TEXT_DIM);
        }
        let sc_r = Rect::from_min_size(pos2(g.max.x + 14.0, area.min.y + 8.0), vec2(124.0, H));
        let mut sc = self.scale;
        if combo(ui, Id::new("kb_scale"), sc_r, &SCALES, &mut sc) { self.scale = sc; }
    }

    fn detail_panel(&mut self, ui: &mut Ui, r: Rect, env: &KbEnv, period: (i64, i64), der: &Derived, shown: &[i64]) {
        ui.painter().rect_filled(r, 0.0, BG0);
        let global = shown.is_empty();
        let single = shown.len() == 1;
        let res = self.result.as_ref();
        let avg_global = res.map(|x| x.avg_press_ms).unwrap_or(0.0);
        let totals: KeyTotals = if global { der.agg.clone() } else {
            let mut t = KeyTotals::default();
            if let Some(x) = res { for id in shown { if let Some(k) = x.by_key.get(id) { add_totals(&mut t, k); } } }
            t
        };
        let title = if global { "Statistiques globales".to_string() } else {
            let names: Vec<String> = shown.iter().take(4).map(|id| self.key_name(*id)).collect();
            format!("{}{}", names.join(" + "), if shown.len() > 4 { format!(" + {}", shown.len() - 4) } else { String::new() })
        };
        let subtitle = if single { format!("#{:X}", shown[0]) } else if global { format!("{} touches actives", der.used) } else { format!("{} touches", shown.len()) };
        let want = if global {
            let mut ex: Vec<i64> = self.disabled.iter().copied().collect();
            ex.sort();
            DetailSel { keys: vec![], global: true, excl: ex }
        } else { DetailSel { keys: shown.to_vec(), global: false, excl: vec![] } };
        let detail = self.detail.as_ref().filter(|d| d.sel == want);
        let is_pinned = !self.pinned.is_empty();
        let secs = (period.1 - period.0).max(1) as f64;
        let rank = if single { der.rank.iter().position(|(k, _)| *k == shown[0]).map(|i| i + 1) } else { None };
        let press = key_press_ms(&totals, avg_global);
        let top_keys: Vec<(String, i64)> = if global { der.rank.iter().take(8).map(|(id, n)| (self.key_name(*id), *n)).collect() } else { vec![] };
        let disabled_single = single && self.disabled.contains(&shown[0]);
        let inner = r.shrink(12.0);
        let mut unit = self.avg_unit;
        let (colors, apps) = (env.colors, env.apps);

        ui.allocate_new_ui(egui::UiBuilder::new().max_rect(inner), |ui| {
            ui.spacing_mut().scroll.floating = false;
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                let w = ui.available_width();
                ui.horizontal(|ui| {
                    ui.label(egui::RichText::new(&title).size(22.0).color(TEXT));
                    ui.label(egui::RichText::new(&subtitle).size(11.0).color(TEXT_DIM));
                    if is_pinned { ui.label(egui::RichText::new("(sélection)").size(10.0).color(ACCENT)); }
                });
                if disabled_single { ui.label(egui::RichText::new("Désactivée par le filtre de touches").size(11.0).color(TEXT_DIM)); }
                ui.label(egui::RichText::new(fmt_int(totals.n)).size(30.0).color(ACCENT));
                ui.add_space(4.0);

                chart(ui, w, detail, colors, period);

                group(ui, w, "Logiciels", |ui| {
                    match detail {
                        Some(d) if !d.apps.is_empty() => {
                            let top = d.apps.first().map(|a| a.1).unwrap_or(1).max(1);
                            for (a, n) in d.apps.iter().take(8) {
                                let (rr, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                                let c = colors.get(a).copied().unwrap_or(ACCENT);
                                ui.painter().rect_filled(Rect::from_min_size(rr.min, vec2(rr.width() * *n as f32 / top as f32, rr.height())), 0.0, shade(c, 0.45));
                                if resp.hovered() { ui.painter().rect_filled(rr, 0.0, Color32::from_white_alpha(20)); }
                                let nm = apps.get(a).map(|x| x.name.clone()).unwrap_or_else(|| format!("#{a}"));
                                ui.painter().text(rr.min + vec2(6.0, 3.0), Align2::LEFT_TOP, nm, FontId::proportional(12.0), TEXT);
                                ui.painter().text(pos2(rr.max.x - 6.0, rr.min.y + 3.0), Align2::RIGHT_TOP, fmt_int(*n), FontId::proportional(12.0), TEXT);
                            }
                        }
                        Some(_) => kv(ui, w, "Aucun logiciel", "—"),
                        None => kv(ui, w, "Chargement…", ""),
                    }
                });

                if global && !top_keys.is_empty() {
                    group(ui, w, "Touches les plus utilisées", |ui| {
                        let top = top_keys.first().map(|a| a.1).unwrap_or(1).max(1);
                        for (nm, n) in &top_keys {
                            let (rr, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
                            ui.painter().rect_filled(Rect::from_min_size(rr.min, vec2(rr.width() * *n as f32 / top as f32, rr.height())), 0.0, shade(ACCENT, 0.4));
                            if resp.hovered() { ui.painter().rect_filled(rr, 0.0, Color32::from_white_alpha(20)); }
                            ui.painter().text(rr.min + vec2(6.0, 3.0), Align2::LEFT_TOP, nm, FontId::proportional(12.0), TEXT);
                            ui.painter().text(pos2(rr.max.x - 6.0, rr.min.y + 3.0), Align2::RIGHT_TOP, fmt_int(*n), FontId::proportional(12.0), TEXT);
                        }
                    });
                }

                group(ui, w, "Utilisation", |ui| {
                    if global { kv(ui, w, "Touches différentes", &der.used.to_string()); }
                    else { kv(ui, w, "Part du total", &format!("{:.2} %", totals.n as f64 * 100.0 / der.total.max(1) as f64)); }
                    if single { kv(ui, w, "Classement", &rank.map(|r| format!("{}e / {}", r, der.rank.len())).unwrap_or_else(|| "—".into())); }
                    let (rr, resp) = ui.allocate_exact_size(vec2(w, H + 2.0), Sense::hover());
                    if resp.hovered() { ui.painter().rect_filled(rr, 0.0, Color32::from_white_alpha(16)); }
                    ui.painter().text(pos2(rr.min.x + 6.0, rr.center().y), Align2::LEFT_CENTER, "Moyenne par", FontId::proportional(12.0), TEXT_DIM);
                    let cb = Rect::from_min_size(pos2(rr.min.x + 90.0, rr.min.y + 1.0), vec2(70.0, H));
                    combo(ui, Id::new("kb_avg_unit"), cb, &AVG_LABELS, &mut unit);
                    ui.painter().text(pos2(rr.max.x - 6.0, rr.center().y), Align2::RIGHT_CENTER, format!("{:.2}", totals.n as f64 / (secs / AVG_SECS[unit]).max(1e-9)), FontId::proportional(12.5), TEXT);
                });

                group(ui, w, "Durées d'appui", |ui| {
                    let avg_k = if totals.p_n > 0 { totals.p_sum as f64 / totals.p_n as f64 } else { avg_global };
                    kv(ui, w, "Moyenne", &if avg_k > 0.0 { fmt_ms(avg_k) } else { "—".into() });
                    kv(ui, w, "Minimale", &totals.p_min.map(|v| fmt_ms(v as f64)).unwrap_or_else(|| "—".into()));
                    kv(ui, w, "Maximale", &totals.p_max.map(|v| fmt_ms(v as f64)).unwrap_or_else(|| "—".into()));
                    kv(ui, w, "Total", &format!("{}{}", fmt_ms(press), if totals.legacy_n > 0 { " (estimé)" } else { "" }));
                });

                group(ui, w, "Intervalles entre pressions", |ui| {
                    if global || single {
                        kv(ui, w, "Moyen", &if totals.g_n > 0 { fmt_ms(totals.g_sum as f64 / totals.g_n as f64) } else { "—".into() });
                        kv(ui, w, "Minimal", &totals.g_min.map(|v| fmt_ms(v as f64)).unwrap_or_else(|| "—".into()));
                    } else {
                        kv(ui, w, "Non disponible en multi-sélection", "");
                    }
                });

                group(ui, w, "Activité", |ui| {
                    match detail {
                        Some(d) => {
                            kv(ui, w, "Pic sur 10 s", &fmt_int(d.peak10));
                            kv(ui, w, "Minutes actives", &fmt_int(d.active_minutes));
                            kv(ui, w, "Première pression", &d.first.map(fmt_ts).unwrap_or_else(|| "—".into()));
                            kv(ui, w, "Dernière pression", &d.last.map(fmt_ts).unwrap_or_else(|| "—".into()));
                        }
                        None => kv(ui, w, "Chargement…", ""),
                    }
                });

                if let Some(d) = detail {
                    if !d.combos.is_empty() {
                        group(ui, w, "Raccourcis", |ui| { for (c, n) in &d.combos { kv(ui, w, c, &fmt_int(*n)); } });
                    }
                }
                ui.add_space(8.0);
            });
        });
        self.avg_unit = unit;
    }
}

fn group(ui: &mut Ui, w: f32, title: &str, add: impl FnOnce(&mut Ui)) {
    ui.add_space(8.0);
    ui.label(egui::RichText::new(title).size(11.0).color(TEXT_DIM));
    let bg = ui.painter().add(egui::Shape::Noop);
    let start = ui.cursor().min;
    let old = ui.spacing().item_spacing.y;
    ui.spacing_mut().item_spacing.y = 0.0;
    add(ui);
    ui.spacing_mut().item_spacing.y = old;
    let rect = Rect::from_min_max(start, pos2(start.x + w, ui.cursor().min.y));
    ui.painter().set(bg, egui::Shape::rect_filled(rect, 0.0, BG1));
    ui.painter().rect_stroke(rect, 0.0, st(BG2));
}

fn kv(ui: &mut Ui, w: f32, label: &str, value: &str) {
    let (rr, resp) = ui.allocate_exact_size(vec2(w, 20.0), Sense::hover());
    if resp.hovered() { ui.painter().rect_filled(rr, 0.0, Color32::from_white_alpha(20)); }
    ui.painter().text(pos2(rr.min.x + 6.0, rr.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.0), TEXT_DIM);
    ui.painter().text(pos2(rr.max.x - 6.0, rr.center().y), Align2::RIGHT_CENTER, value, FontId::proportional(12.5), TEXT);
}

fn chart(ui: &mut Ui, w: f32, d: Option<&KeyDetail>, colors: &HashMap<i64, Color32>, period: (i64, i64)) {
    let (cr, _) = ui.allocate_exact_size(vec2(w, 164.0), Sense::hover());
    ui.painter().rect_filled(cr, 0.0, BG1);
    let head = Rect::from_min_size(cr.min + vec2(8.0, 4.0), vec2(w - 16.0, 16.0));
    let plot = Rect::from_min_max(pos2(cr.min.x + 42.0, cr.min.y + 26.0), pos2(cr.max.x - 8.0, cr.max.y - 22.0));
    let p = ui.painter_at(cr);
    let Some(d) = d else {
        p.text(cr.center(), Align2::CENTER_CENTER, "chargement…", FontId::proportional(12.0), TEXT_DIM);
        return;
    };
    let order: HashMap<i64, usize> = d.apps.iter().enumerate().map(|(i, a)| (a.0, i)).collect();
    let totals: Vec<i64> = d.bins.iter().map(|b| b.iter().map(|x| x.1).sum()).collect();
    let m = totals.iter().copied().max().unwrap_or(0).max(1);
    let nb = d.bins.len().max(1);
    let bw = plot.width() / nb as f32;

    for v in [m, m / 2, 0] {
        let y = plot.max.y - v as f32 / m as f32 * plot.height();
        p.line_segment([pos2(plot.min.x, y), pos2(plot.max.x, y)], st(if v == 0 { BG3 } else { BG2 }));
        p.text(pos2(plot.min.x - 5.0, y), Align2::RIGHT_CENTER, fmt_compact(v), FontId::proportional(10.0), TEXT_DIM);
    }
    for (i, bin) in d.bins.iter().enumerate() {
        if bin.is_empty() { continue; }
        let mut items = bin.clone();
        items.sort_by_key(|(a, _)| order.get(a).copied().unwrap_or(usize::MAX));
        let x0 = plot.min.x + i as f32 * bw;
        let wpx = (bw - if bw > 3.0 { 1.0 } else { 0.0 }).max(1.0);
        let mut y = plot.max.y;
        for (a, n) in items {
            let h = n as f32 / m as f32 * plot.height();
            p.rect_filled(Rect::from_min_max(pos2(x0, y - h), pos2(x0 + wpx, y)), 0.0, colors.get(&a).copied().unwrap_or(ACCENT));
            y -= h;
        }
    }
    let end = d.from + d.bin_secs * d.bins.len() as i64;
    let span = end - d.from;
    let fmt = if span <= 3 * 86_400 { "%d/%m %H:%M" } else { "%d/%m/%y" };
    let lab = |t: i64| local_naive(t).format(fmt).to_string();
    p.text(pos2(plot.min.x, plot.max.y + 4.0), Align2::LEFT_TOP, lab(d.from), FontId::proportional(10.0), TEXT_DIM);
    p.text(pos2(plot.center().x, plot.max.y + 4.0), Align2::CENTER_TOP, lab(d.from + span / 2), FontId::proportional(10.0), TEXT_DIM);
    p.text(pos2(plot.max.x, plot.max.y + 4.0), Align2::RIGHT_TOP, lab(end), FontId::proportional(10.0), TEXT_DIM);

    let mut header = format!("{} · {}", fmt_range(period.0, period.1), fmt_int(totals.iter().sum()));
    if ui.rect_contains_pointer(plot) {
        if let Some(pp) = ui.input(|i| i.pointer.hover_pos()) {
            let bi = (((pp.x - plot.min.x) / bw) as usize).min(d.bins.len().saturating_sub(1));
            let t0 = d.from + bi as i64 * d.bin_secs;
            let cx = plot.min.x + (bi as f32 + 0.5) * bw;
            p.rect_filled(Rect::from_min_max(pos2(plot.min.x + bi as f32 * bw, plot.min.y), pos2(plot.min.x + (bi as f32 + 1.0) * bw, plot.max.y)), 0.0, Color32::from_white_alpha(22));
            p.line_segment([pos2(cx, plot.min.y), pos2(cx, plot.max.y)], st(Color32::from_white_alpha(110)));
            header = format!("{} · {}", fmt_range(t0, t0 + d.bin_secs), fmt_int(totals.get(bi).copied().unwrap_or(0)));
        }
    }
    p.text(head.min, Align2::LEFT_TOP, header, FontId::proportional(11.0), TEXT);
}
