//! Petites fonctions de mise en forme et de conversion (sans état).
use crate::timectl::*;
use eframe::egui::Color32;

pub(super) fn fmt_int(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() { if i > 0 && i % 3 == 0 { out.push(' '); } out.push(c); }
    format!("{}{}", if n < 0 { "-" } else { "" }, out.chars().rev().collect::<String>())
}
pub(super) fn fmt_axis(n: i64) -> String {
    if n < 1000 { n.to_string() }
    else if n < 1_000_000 { let v = n as f64 / 1000.0; if (v - v.round()).abs() < 0.05 { format!("{:.0}k", v) } else { format!("{:.1}k", v) } }
    else { format!("{:.1}M", n as f64 / 1.0e6) }
}
pub(super) fn nice_ticks(max: i64) -> Vec<i64> {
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
pub(super) fn fmt_dur(ms: i64) -> String {
    let s = ms / 1000;
    if s >= 86400 { format!("{} j {:02} h", s / 86400, s % 86400 / 3600) }
    else if s >= 3600 { format!("{} h {:02} min", s / 3600, s % 3600 / 60) }
    else { format!("{} min {:02} s", s / 60, s % 60) }
}
pub(super) fn fmt_span(s: i64) -> String {
    if s >= 2 * 86400 { format!("{} j", s / 86400) }
    else if s >= 3600 { format!("{} h {:02} min", s / 3600, s % 3600 / 60) }
    else { format!("{} min", s / 60) }
}
pub(super) fn fmt_bytes(b: u64) -> String {
    if b >= 1 << 30 { format!("{:.2} Go", b as f64 / (1u64 << 30) as f64) }
    else if b >= 1 << 20 { format!("{:.1} Mo", b as f64 / (1u64 << 20) as f64) }
    else { format!("{} Ko", b / 1024) }
}
pub(super) fn fmt_ts(t: i64) -> String { local_naive(t).format("%d/%m/%Y %H:%M").to_string() }
pub(super) fn step_short(s: Step) -> String { format!("{}{}", s.val, s.unit.label()) }
pub(super) fn step_label(s: Step) -> String { format!("{} {}", s.val, s.unit.label()) }

pub(super) fn sel_to_str(s: Sel) -> String {
    match s {
        Sel::Auto => "auto".to_string(),
        Sel::Fixed(st) => format!("{}:{}", st.val, Unit::ALL.iter().position(|u| *u == st.unit).unwrap_or(0)),
    }
}
pub(super) fn sel_from_str(s: &str) -> Option<Sel> {
    if s == "auto" { return Some(Sel::Auto); }
    let (v, u) = s.split_once(':')?;
    let v: i64 = v.parse().ok()?;
    let u: usize = u.parse().ok()?;
    Some(Sel::Fixed(Step::new(v.clamp(1, 999), *Unit::ALL.get(u)?)))
}

pub(super) fn hsv(h: f32, s: f32, v: f32) -> Color32 {
    let i = (h * 6.0).floor();
    let f = h * 6.0 - i;
    let (p, q, t) = (v * (1.0 - s), v * (1.0 - f * s), v * (1.0 - (1.0 - f) * s));
    let (r, g, b) = match (i as i32).rem_euclid(6) { 0 => (v, t, p), 1 => (q, v, p), 2 => (p, v, t), 3 => (p, q, v), 4 => (t, p, v), _ => (v, p, q) };
    Color32::from_rgb((r * 255.0) as u8, (g * 255.0) as u8, (b * 255.0) as u8)
}
