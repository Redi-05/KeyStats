//! Champs maison : nombre, date/heure en sous-champs, champ à deux sous-champs (nombre + unité / Auto),
//! calendrier, popups (qui s'estompent quand la souris s'éloigne).
use crate::icons::{self, Icon};
use crate::theme::*;
use crate::timectl::*;
use crate::ui_extra::combo_ex;
use chrono::{Datelike, Duration, Months, NaiveDate, NaiveDateTime, Timelike};
use eframe::egui::text::{CCursor, CCursorRange};
use eframe::egui::text_edit::TextEditState;
use eframe::egui::{self, pos2, vec2, Align, Align2, Color32, FontId, Id, Key, Margin, Rect, Sense, Shape, Stroke, TextEdit, Ui};

pub const H: f32 = 22.0;
const UNIT_LABELS: [&str; 7] = ["Auto", "min", "h", "j", "sem", "M", "a"];
const MONTHS: [&str; 12] = ["janvier", "février", "mars", "avril", "mai", "juin", "juillet", "août", "septembre", "octobre", "novembre", "décembre"];
const FIELD_FONT: f32 = 13.0;

// ---------- popups avec estompage ----------
fn rect_dist(r: Rect, p: egui::Pos2) -> f32 {
    let dx = (r.min.x - p.x).max(p.x - r.max.x).max(0.0);
    let dy = (r.min.y - p.y).max(p.y - r.max.y).max(0.0);
    (dx * dx + dy * dy).sqrt()
}

/// Opacité d'un menu : 1 près du menu, décroît quand la souris s'en éloigne, 0 au-delà de ~240 px.
fn popup_alpha(ctx: &egui::Context, id: Id) -> f32 {
    let Some(pp) = ctx.input(|i| i.pointer.hover_pos()) else { return 1.0 };
    let Some(own) = ctx.memory(|m| m.area_rect(id)) else { return 1.0 };
    let now = ctx.input(|i| i.time);
    let mut d = rect_dist(own, pp);
    let others: Vec<(f64, Rect)> = ctx.data(|dd| dd.get_temp(Id::new("popup_rects"))).unwrap_or_default();
    for (t, r) in others { if now - t <= 0.3 { d = d.min(rect_dist(r, pp)); } }
    (1.0 - (d - 75.0) / 165.0).clamp(0.0, 1.0)
}

pub fn popup<R>(ctx: &egui::Context, id: Id, pivot: Align2, pos: egui::Pos2, add: impl FnOnce(&mut Ui) -> R) -> (R, Rect) {
    ctx.data_mut(|d| d.insert_temp(Id::new("popup_faded"), false));
    let alpha = popup_alpha(ctx, id);
    let mut out: Option<R> = None;
    let resp = egui::Area::new(id).order(egui::Order::Foreground).pivot(pivot).fixed_pos(pos).show(ctx, |ui| {
        ui.set_opacity(alpha);
        egui::Frame::none().fill(BG2).stroke(st(EDGE)).inner_margin(Margin::same(4.0)).show(ui, |ui| {
            out = Some(add(ui));
        });
    });
    let rect = resp.response.rect;
    let now = ctx.input(|i| i.time);
    ctx.data_mut(|d| {
        let v = d.get_temp_mut_or_insert_with(Id::new("popup_rects"), || Vec::<(f64, Rect)>::new());
        v.retain(|(t, _)| now - *t <= 0.3);
        v.push((now, rect));
    });
    if alpha <= 0.02 { ctx.data_mut(|d| d.insert_temp(Id::new("popup_faded"), true)); }
    (out.expect("popup"), rect)
}

/// Vrai si le menu doit se fermer : clic en dehors, Échap, ou menu devenu totalement transparent.
pub fn clicked_outside(ctx: &egui::Context, inside: &[Rect]) -> bool {
    let faded = ctx.data(|d| d.get_temp::<bool>(Id::new("popup_faded"))).unwrap_or(false);
    if faded {
        ctx.data_mut(|d| d.insert_temp(Id::new("popup_faded"), false));
        return true;
    }
    let now = ctx.input(|i| i.time);
    let others: Vec<(f64, Rect)> = ctx.data(|dd| dd.get_temp(Id::new("popup_rects"))).unwrap_or_default();
    ctx.input(|i| {
        i.key_pressed(Key::Escape)
            || (i.pointer.any_pressed() && i.pointer.interact_pos().map_or(false, |p| {
                !inside.iter().any(|r| r.contains(p)) && !others.iter().any(|(t, r)| now - *t <= 0.3 && r.contains(p))
            }))
    })
}

fn list_rows(ui: &mut Ui, labels: &[&str], cur: usize, w: f32) -> Option<usize> {
    let mut pick = None;
    for (i, l) in labels.iter().enumerate() {
        let (r, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click());
        if resp.hovered() { ui.painter().rect_filled(r, 0.0, BG3); }
        ui.painter().text(pos2(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, *l, FontId::proportional(13.0), if i == cur { ACCENT } else { TEXT });
        if resp.clicked() { pick = Some(i); }
    }
    pick
}

pub fn tri(ui: &Ui, c: egui::Pos2, dx: f32, dy: f32, col: Color32) {
    let pts = if dy != 0.0 {
        vec![pos2(c.x - 3.5, c.y + dy * -2.5), pos2(c.x + 3.5, c.y + dy * -2.5), pos2(c.x, c.y + dy * 2.5)]
    } else {
        vec![pos2(c.x + dx * -2.5, c.y - 3.5), pos2(c.x + dx * -2.5, c.y + 3.5), pos2(c.x + dx * 2.5, c.y)]
    };
    ui.painter().add(Shape::convex_polygon(pts, col, Stroke::NONE));
}

pub fn wheel_steps(ui: &Ui, id: Id, hovered: bool) -> i32 {
    if !hovered { return 0; }
    let dy = ui.input(|i| i.raw_scroll_delta.y);
    if dy == 0.0 { return 0; }
    let key = id.with("wacc");
    let mut acc = ui.data(|d| d.get_temp::<f32>(key)).unwrap_or(0.0) + dy;
    let n = (acc / 40.0) as i32;
    acc -= n as f32 * 40.0;
    ui.data_mut(|d| d.insert_temp(key, acc));
    n
}

// ---------- champ numérique ----------
/// `wrap` : en dépassant une borne (molette, flèches), la valeur reboucle et un report (+1 / -1) est laissé
/// pour l'appelant (voir `take_carry`) : 31 -> 1 avec le mois suivant, 12 -> 1 avec l'année suivante…
pub struct Num { pub lo: i64, pub hi: i64, pub pad: usize, pub align: Align, pub arrows: bool, pub wrap: bool, pub prev: Option<Id>, pub next: Option<Id> }

fn fmt_num(v: i64, pad: usize) -> String { format!("{:0w$}", v, w = pad) }

pub fn take_carry(ctx: &egui::Context, id: Id) -> i64 {
    let c = ctx.data(|d| d.get_temp::<i64>(id.with("carry"))).unwrap_or(0);
    if c != 0 { ctx.data_mut(|d| d.insert_temp(id.with("carry"), 0_i64)); }
    c
}

fn goto(ctx: &egui::Context, target: Id, to_end: bool) {
    let mut ts = TextEditState::load(ctx, target).unwrap_or_default();
    let idx = if to_end { 10 } else { 0 };
    ts.cursor.set_char_range(Some(CCursorRange::one(CCursor::new(idx))));
    ts.store(ctx, target);
    ctx.memory_mut(|m| m.request_focus(target));
}

pub fn num_field(ui: &mut Ui, id: Id, rect: Rect, value: &mut i64, o: &Num) -> bool {
    let ctx = ui.ctx().clone();
    let hovered = ui.rect_contains_pointer(rect);
    let focused = ctx.memory(|m| m.has_focus(id));
    let strip = if o.arrows { 12.0 } else { 0.0 };
    let trect = Rect::from_min_max(rect.min, pos2(rect.max.x - strip, rect.max.y));
    let buf_id = id.with("buf");
    let mut changed = false;

    let mut text: String = if focused {
        ui.data(|d| d.get_temp::<String>(buf_id)).unwrap_or_else(|| fmt_num(*value, o.pad))
    } else { fmt_num(*value, o.pad) };

    if focused && (o.prev.is_some() || o.next.is_some()) {
        let (right, left) = ctx.input(|i| (i.key_pressed(Key::ArrowRight) && i.modifiers.is_none(), i.key_pressed(Key::ArrowLeft) && i.modifiers.is_none()));
        if right || left {
            if let Some(stt) = TextEditState::load(&ctx, id) {
                if let Some(r) = stt.cursor.char_range() {
                    let (a, b) = (r.primary.index, r.secondary.index);
                    let len = text.chars().count();
                    if a == b {
                        if right && a >= len { if let Some(n) = o.next { goto(&ctx, n, false); } }
                        if left && a == 0 { if let Some(p) = o.prev { goto(&ctx, p, true); } }
                    }
                }
            }
        }
    }

    let te = TextEdit::singleline(&mut text).id(id).frame(false)
        .font(FontId::proportional(FIELD_FONT))
        .desired_width(trect.width() - 2.0)
        .horizontal_align(o.align)
        .vertical_align(Align::Center);
    let resp = ui.put(trect, te);
    if resp.changed() { ui.data_mut(|d| d.insert_temp(buf_id, text.clone())); }
    if resp.lost_focus() {
        let digits: String = text.chars().filter(|c| c.is_ascii_digit()).collect();
        if let Ok(v) = digits.parse::<i64>() {
            let v = v.clamp(o.lo, o.hi);
            if v != *value { *value = v; changed = true; }
        }
        ui.data_mut(|d| d.remove::<String>(buf_id));
    }

    let mut delta = wheel_steps(ui, id, hovered) as i64;
    if o.arrows && (hovered || focused) {
        let strip_r = Rect::from_min_max(pos2(rect.max.x - strip, rect.min.y), rect.max);
        let up_r = Rect::from_min_max(strip_r.min, pos2(strip_r.max.x, strip_r.center().y));
        let dn_r = Rect::from_min_max(pos2(strip_r.min.x, strip_r.center().y), strip_r.max);
        let (ru, rd) = (ui.interact(up_r, id.with("u"), Sense::click()), ui.interact(dn_r, id.with("d"), Sense::click()));
        tri(ui, up_r.center(), 0.0, -1.0, if ru.hovered() { ACCENT_HI } else { ICON });
        tri(ui, dn_r.center(), 0.0, 1.0, if rd.hovered() { ACCENT_HI } else { ICON });
        if ru.clicked() { delta += 1; }
        if rd.clicked() { delta -= 1; }
    }
    if focused {
        if ctx.input(|i| i.key_pressed(Key::ArrowUp)) { delta += 1; }
        if ctx.input(|i| i.key_pressed(Key::ArrowDown)) { delta -= 1; }
    }
    if delta != 0 {
        let raw = *value + delta;
        let (nv, carry) = if o.wrap {
            let span = o.hi - o.lo + 1;
            (o.lo + (raw - o.lo).rem_euclid(span), (raw - o.lo).div_euclid(span))
        } else { (raw.clamp(o.lo, o.hi), 0) };
        if nv != *value || carry != 0 { *value = nv; changed = true; }
        if carry != 0 { ctx.data_mut(|d| d.insert_temp(id.with("carry"), carry)); }
        ui.data_mut(|d| d.remove::<String>(buf_id));
    }
    changed
}

/// Champ numérique encadré. Renvoie (modifié, report de tour si `wrap`).
pub fn framed_num_ex(ui: &mut Ui, id: Id, value: &mut i64, lo: i64, hi: i64, pad: usize, w: f32, wrap: bool) -> (bool, i64) {
    let (rect, _) = ui.allocate_exact_size(vec2(w, H), Sense::hover());
    let hov = ui.rect_contains_pointer(rect);
    let foc = ui.ctx().memory(|m| m.has_focus(id));
    let col = edge(ui.ctx(), id, rect, hov || foc);
    ui.painter().rect_filled(rect, 0.0, BG0);
    ui.painter().rect_stroke(rect, 0.0, st(col));
    let ch = num_field(ui, id, rect, value, &Num { lo, hi, pad, align: Align::Center, arrows: false, wrap, prev: None, next: None });
    (ch, take_carry(ui.ctx(), id))
}

pub fn framed_num(ui: &mut Ui, id: Id, value: &mut i64, lo: i64, hi: i64, pad: usize, w: f32) -> bool {
    framed_num_ex(ui, id, value, lo, hi, pad, w, false).0
}

// ---------- date/heure ----------
fn days_in_month(y: i32, m: u32) -> u32 {
    let (ny, nm) = if m == 12 { (y + 1, 1) } else { (y, m + 1) };
    NaiveDate::from_ymd_opt(ny, nm, 1).and_then(|d| d.pred_opt()).map(|d| d.day()).unwrap_or(28)
}
fn rebuild(y: i64, mo: i64, d: i64, h: i64, mi: i64) -> NaiveDateTime {
    let y = y.clamp(1971, 2100) as i32;
    let mo = mo.clamp(1, 12) as u32;
    let d = (d.max(1) as u32).min(days_in_month(y, mo));
    NaiveDate::from_ymd_opt(y, mo, d).and_then(|x| x.and_hms_opt(h.clamp(0, 23) as u32, mi.clamp(0, 59) as u32, 0)).unwrap_or_default()
}
fn add_months(dt: NaiveDateTime, m: i64) -> NaiveDateTime {
    if m >= 0 { dt.checked_add_months(Months::new(m as u32)).unwrap_or(dt) }
    else { dt.checked_sub_months(Months::new((-m) as u32)).unwrap_or(dt) }
}

pub const DT_W: f32 = 22.0 + 22.0 + 38.0 + 22.0 + 22.0 + 7.0 + 7.0 + 9.0 + 7.0;

pub fn datetime_field(ui: &mut Ui, id: Id, pos: egui::Pos2, t: &mut i64) -> bool {
    let ctx = ui.ctx().clone();
    let n = local_naive(*t);
    let mut v = [n.day() as i64, n.month() as i64, n.year() as i64, n.hour() as i64, n.minute() as i64];
    let widths = [22.0_f32, 22.0, 38.0, 22.0, 22.0];
    let seps = ["/", "/", " ", ":"];
    let sepw = [7.0_f32, 7.0, 9.0, 7.0];
    let dim = days_in_month(n.year(), n.month()) as i64;
    let (los, his, pads) = ([1_i64, 1, 1971, 0, 0], [dim, 12, 2100, 23, 59], [2_usize, 2, 4, 2, 2]);
    let wraps = [true, true, false, true, true];
    let rect = Rect::from_min_size(pos, vec2(DT_W, H));
    let ids: [Id; 5] = std::array::from_fn(|i| id.with(i));
    let focused = ids.iter().any(|i| ctx.memory(|m| m.has_focus(*i)));
    let hovered = ui.rect_contains_pointer(rect);
    let col = edge(&ctx, id, rect, hovered || focused);
    ui.painter().rect_filled(rect, 0.0, BG0);
    ui.painter().rect_stroke(rect, 0.0, st(col));
    let mut x = rect.min.x;
    let mut ch = false;
    for i in 0..5 {
        let r = Rect::from_min_size(pos2(x, rect.min.y), vec2(widths[i], H));
        let o = Num { lo: los[i], hi: his[i], pad: pads[i], align: Align::Center, arrows: false, wrap: wraps[i],
            prev: if i > 0 { Some(ids[i - 1]) } else { None }, next: if i < 4 { Some(ids[i + 1]) } else { None } };
        ch |= num_field(ui, ids[i], r, &mut v[i], &o);
        x += widths[i];
        if i < 4 {
            ui.painter().text(pos2(x + sepw[i] / 2.0, rect.center().y), Align2::CENTER_CENTER, seps[i], FontId::proportional(FIELD_FONT), TEXT_DIM);
            x += sepw[i];
        }
    }
    let c: [i64; 5] = std::array::from_fn(|i| take_carry(&ctx, ids[i]));
    if ch {
        // un champ qui boucle fait avancer le suivant : jour -> mois, mois -> année, heure -> jour, minute -> heure
        let mut dt = rebuild(v[2], v[1], v[0], v[3], v[4]);
        if c[4] != 0 { dt = dt + Duration::hours(c[4]); }
        if c[3] != 0 { dt = dt + Duration::days(c[3]); }
        if c[0] != 0 { dt = add_months(dt, c[0]); }
        if c[1] != 0 { dt = add_months(dt, 12 * c[1]); }
        *t = from_local(dt);
    }
    ch
}

// ---------- boutons ----------
pub fn icon_button(ui: &mut Ui, id: Id, rect: Rect, icon: Icon, tip: &str) -> bool { icon_toggle(ui, id, rect, icon, tip, false) }

pub fn icon_toggle(ui: &mut Ui, id: Id, rect: Rect, icon: Icon, tip: &str, active: bool) -> bool {
    let r = ui.interact(rect, id, Sense::click());
    let col = edge(ui.ctx(), id, rect, r.hovered() || active);
    ui.painter().rect_filled(rect, 0.0, if active { Color32::from_rgb(0, 62, 80) } else { BG0 });
    ui.painter().rect_stroke(rect, 0.0, st(col));
    icons::paint(ui, rect.shrink(4.0), icon, if r.hovered() || active { TEXT } else { ICON });
    let c = r.clicked();
    r.on_hover_text(tip);
    c
}

pub fn flat_button(ui: &mut Ui, id: Id, label: &str) -> bool { flat_toggle(ui, id, label, false) }

pub fn flat_toggle(ui: &mut Ui, id: Id, label: &str, active: bool) -> bool {
    let w = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), FontId::proportional(12.0), TEXT).size().x) + 16.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, H), Sense::hover());
    let r = ui.interact(rect, id, Sense::click());
    let col = edge(ui.ctx(), id, rect, r.hovered() || active);
    ui.painter().rect_filled(rect, 0.0, if active { Color32::from_rgb(0, 62, 80) } else { BG0 });
    ui.painter().rect_stroke(rect, 0.0, st(col));
    ui.painter().text(rect.center(), Align2::CENTER_CENTER, label, FontId::proportional(12.0), TEXT);
    r.clicked()
}

fn arrow_btn(ui: &mut Ui, id: Id, dir: f32) -> bool {
    let (rect, _) = ui.allocate_exact_size(vec2(H, H), Sense::hover());
    let r = ui.interact(rect, id, Sense::click());
    let col = edge(ui.ctx(), id, rect, r.hovered());
    ui.painter().rect_filled(rect, 0.0, BG0);
    ui.painter().rect_stroke(rect, 0.0, st(col));
    tri(ui, rect.center(), dir, 0.0, if r.hovered() { TEXT } else { ICON });
    r.clicked()
}

// ---------- champ à deux sous-champs ----------
fn cur_idx(sel: Sel) -> usize {
    match sel { Sel::Auto => 0, Sel::Fixed(s) => 1 + Unit::ALL.iter().position(|u| *u == s.unit).unwrap_or(0) }
}
fn set_idx(sel: &mut Sel, i: usize) {
    let val = match *sel { Sel::Fixed(s) => s.val, Sel::Auto => 1 };
    *sel = if i == 0 { Sel::Auto } else { Sel::Fixed(Step::new(val, Unit::ALL[i - 1])) };
}

pub fn sel_field(ui: &mut Ui, id: Id, rect: Rect, icon: Icon, sel: &mut Sel, tip: &str, hint: Option<&str>) -> bool {
    let ctx = ui.ctx().clone();
    let icon_r = Rect::from_min_size(rect.min, vec2(H, H));
    let f = Rect::from_min_max(pos2(rect.min.x + H + 2.0, rect.min.y), rect.max);
    let ir = ui.interact(icon_r, id.with("ic"), Sense::hover());
    icons::paint(ui, icon_r.shrink(3.0), icon, if ir.hovered() { TEXT } else { ICON });
    ir.on_hover_text(tip);

    let open_id = id.with("open");
    let mut open = ctx.data(|d| d.get_temp::<bool>(open_id)).unwrap_or(false);
    let hovered = ui.rect_contains_pointer(f);
    let focused = ctx.memory(|m| m.has_focus(id.with("num")));
    let active = hovered || focused || open;
    let col = edge(&ctx, id, f, active);
    ui.painter().rect_filled(f, 0.0, BG0);
    ui.painter().rect_stroke(f, 0.0, st(col));
    let a = ctx.animate_bool_with_time(id.with("div"), active, 0.12);
    let mut changed = false;

    let unit_w = 40.0;
    let unit_r = match *sel {
        Sel::Auto => f,
        Sel::Fixed(_) => Rect::from_min_max(pos2(f.max.x - unit_w, f.min.y), f.max),
    };
    if let Sel::Fixed(mut s) = *sel {
        let nr = Rect::from_min_max(f.min, pos2(unit_r.min.x, f.max.y));
        if num_field(ui, id.with("num"), nr, &mut s.val, &Num { lo: 1, hi: 999, pad: 1, align: Align::Min, arrows: true, wrap: false, prev: None, next: None }) {
            *sel = Sel::Fixed(s);
            changed = true;
        }
        ui.painter().line_segment([pos2(unit_r.min.x, f.min.y + 3.0), pos2(unit_r.min.x, f.max.y - 3.0)], st(mix(BG0, EDGE, a)));
    }

    let ur = ui.interact(unit_r, id.with("unit"), Sense::click());
    let label: String = match *sel {
        Sel::Auto => match hint { Some(h) => format!("Auto ({h})"), None => "Auto".to_string() },
        Sel::Fixed(s) => s.unit.label().to_string(),
    };
    let (tpos, anchor) = match *sel {
        Sel::Auto => (pos2(unit_r.min.x + 5.0, unit_r.center().y), Align2::LEFT_CENTER),
        Sel::Fixed(_) => (pos2(unit_r.max.x - 13.0, unit_r.center().y), Align2::RIGHT_CENTER),
    };
    ui.painter().text(tpos, anchor, label, FontId::proportional(if *sel == Sel::Auto { 11.0 } else { 12.0 }), TEXT);
    if a > 0.01 { tri(ui, pos2(unit_r.max.x - 7.0, unit_r.center().y), 0.0, 1.0, mix(BG0, ICON, a)); }
    if ur.clicked() { open = !open; }
    let steps = wheel_steps(ui, id.with("unit"), ur.hovered());
    if steps != 0 {
        let idx = (cur_idx(*sel) as i32 - steps).clamp(0, 6) as usize;
        if idx != cur_idx(*sel) { set_idx(sel, idx); changed = true; }
    }

    if open {
        let w = unit_r.width().max(64.0);
        let cur = cur_idx(*sel);
        let (pick, prect) = popup(&ctx, id.with("pop"), Align2::LEFT_TOP, pos2(unit_r.min.x, f.max.y + 2.0), |ui| list_rows(ui, &UNIT_LABELS, cur, w));
        if let Some(i) = pick { set_idx(sel, i); open = false; changed = true; }
        else if clicked_outside(&ctx, &[prect, f]) { open = false; }
    }
    ctx.data_mut(|d| d.insert_temp(open_id, open));
    changed
}

// ---------- calendrier ----------
pub fn calendar_popup(ctx: &egui::Context, id: Id, anchor: Rect, open: &mut bool, t: &mut i64) -> bool {
    let n = local_naive(*t);
    let mut v = [n.year() as i64, n.month() as i64, n.day() as i64, n.hour() as i64, n.minute() as i64];
    let dim0 = days_in_month(n.year().clamp(1971, 2100), n.month()) as i64;
    let mut ch = false;
    let (mut c_month, mut c_year, mut c_hour, mut c_min) = (0_i64, 0_i64, 0_i64, 0_i64);
    let (_, rect) = popup(ctx, id, Align2::RIGHT_TOP, pos2(anchor.max.x, anchor.max.y + 2.0), |ui| {
        ui.set_width(210.0);
        ui.spacing_mut().item_spacing = vec2(4.0, 4.0);
        let wide = 210.0 - 2.0 * H - 8.0;
        ui.horizontal(|ui| {
            if arrow_btn(ui, id.with("yl"), -1.0) { v[0] -= 1; ch = true; }
            ch |= framed_num(ui, id.with("y"), &mut v[0], 1971, 2100, 4, wide);
            if arrow_btn(ui, id.with("yr"), 1.0) { v[0] += 1; ch = true; }
        });
        // jour (champ numérique) ET mois (liste déroulante) côte à côte ; les deux bouclent
        // (dernier jour -> 1 avec le mois suivant, décembre -> janvier avec l'année suivante)
        ui.horizontal(|ui| {
            if arrow_btn(ui, id.with("ml"), -1.0) { v[1] -= 1; ch = true; }
            let (a, c) = framed_num_ex(ui, id.with("d"), &mut v[2], 1, dim0, 2, 40.0, true);
            if a { ch = true; c_month += c; }
            let (mr, _) = ui.allocate_exact_size(vec2(wide - 40.0 - 4.0, H), Sense::hover());
            let mut mi = (v[1].clamp(1, 12) - 1) as usize;
            let (a2, c2) = combo_ex(ui, id.with("mcombo"), mr, &MONTHS, &mut mi, true);
            if a2 { v[1] = mi as i64 + 1; c_year += c2; ch = true; }
            if arrow_btn(ui, id.with("mr"), 1.0) { v[1] += 1; ch = true; }
        });
        v[1] += c_month;
        v[0] += c_year;
        while v[1] < 1 { v[1] += 12; v[0] -= 1; }
        while v[1] > 12 { v[1] -= 12; v[0] += 1; }
        let y = v[0].clamp(1971, 2100) as i32;
        let first = NaiveDate::from_ymd_opt(y, v[1] as u32, 1).unwrap_or_default();
        let lead = first.weekday().num_days_from_monday() as i64;
        let dim = days_in_month(y, v[1] as u32) as i64;
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            for l in ["L", "M", "M", "J", "V", "S", "D"] {
                ui.add_sized([30.0, H], egui::Label::new(egui::RichText::new(l).color(TEXT_DIM).size(11.0)));
            }
        });
        for row in 0..6_i64 {
            if row * 7 - lead + 1 > dim { break; }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 0.0;
                for col in 0..7_i64 {
                    let day = row * 7 + col - lead + 1;
                    let (r, resp) = ui.allocate_exact_size(vec2(30.0, H), Sense::click());
                    if day >= 1 && day <= dim {
                        let sel = day == v[2];
                        if sel { ui.painter().rect_filled(r.shrink(1.0), 0.0, Color32::from_rgb(0, 90, 115)); }
                        else if resp.hovered() { ui.painter().rect_filled(r.shrink(1.0), 0.0, BG3); }
                        ui.painter().text(r.center(), Align2::CENTER_CENTER, day.to_string(), FontId::proportional(12.0), if sel { Color32::WHITE } else { TEXT });
                        if resp.clicked() { v[2] = day; ch = true; }
                    }
                }
            });
        }
        ui.horizontal(|ui| {
            let (a, c) = framed_num_ex(ui, id.with("h"), &mut v[3], 0, 23, 2, 48.0, true);
            if a { ch = true; c_hour += c; }
            ui.label(":");
            let (a, c) = framed_num_ex(ui, id.with("mi"), &mut v[4], 0, 59, 2, 48.0, true);
            if a { ch = true; c_min += c; }
        });
    });
    if ch {
        let mut dt = rebuild(v[0], v[1], v[2], v[3], v[4]);
        if c_min != 0 { dt = dt + Duration::hours(c_min); }
        if c_hour != 0 { dt = dt + Duration::days(c_hour); }
        *t = from_local(dt);
    }
    if clicked_outside(ctx, &[rect, anchor]) { *open = false; }
    ch
}
