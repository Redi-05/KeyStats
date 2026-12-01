//! Petits widgets supplémentaires : liste déroulante simple, cases à cocher, boutons radio.
use crate::theme::*;
use crate::widgets::{clicked_outside, popup, tri, wheel_steps, H};
use eframe::egui::{pos2, vec2, Align2, FontId, Id, Rect, Sense, Ui};

fn rows(ui: &mut Ui, labels: &[&str], cur: usize, w: f32) -> Option<usize> {
    let mut pick = None;
    for (i, l) in labels.iter().enumerate() {
        let (r, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click());
        if resp.hovered() { ui.painter().rect_filled(r, 0.0, BG3); }
        ui.painter().text(pos2(r.min.x + 8.0, r.center().y), Align2::LEFT_CENTER, *l, FontId::proportional(12.0), if i == cur { ACCENT } else { TEXT });
        if resp.clicked() { pick = Some(i); }
    }
    pick
}

pub fn combo(ui: &mut Ui, id: Id, rect: Rect, labels: &[&str], cur: &mut usize) -> bool { combo_ex(ui, id, rect, labels, cur, false).0 }

/// Liste déroulante. `wrap` : la molette boucle (décembre → janvier) ; le second résultat est le report (+1 / -1 tour).
pub fn combo_ex(ui: &mut Ui, id: Id, rect: Rect, labels: &[&str], cur: &mut usize, wrap: bool) -> (bool, i64) {
    let ctx = ui.ctx().clone();
    let oid = id.with("open");
    let mut open = ctx.data(|d| d.get_temp::<bool>(oid)).unwrap_or(false);
    let resp = ui.interact(rect, id, Sense::click());
    let col = edge(&ctx, id, rect, resp.hovered() || open);
    ui.painter().rect_filled(rect, 0.0, BG0);
    ui.painter().rect_stroke(rect, 0.0, st(col));
    ui.painter().text(pos2(rect.min.x + 8.0, rect.center().y), Align2::LEFT_CENTER, labels[*cur], FontId::proportional(12.0), TEXT);
    tri(ui, pos2(rect.max.x - 10.0, rect.center().y), 0.0, 1.0, ICON);
    let mut changed = false;
    let mut carry = 0_i64;
    if resp.clicked() { open = !open; }
    let steps = wheel_steps(ui, id, resp.hovered());
    if steps != 0 {
        let n = labels.len() as i32;
        let raw = *cur as i32 - steps;
        if wrap {
            carry = raw.div_euclid(n) as i64;
            let v = raw.rem_euclid(n) as usize;
            if v != *cur || carry != 0 { *cur = v; changed = true; }
        } else {
            let v = raw.clamp(0, n - 1) as usize;
            if v != *cur { *cur = v; changed = true; }
        }
    }
    if open {
        let w = rect.width().max(90.0);
        let c = *cur;
        let (pick, pr) = popup(&ctx, id.with("pop"), Align2::LEFT_TOP, pos2(rect.min.x, rect.max.y + 2.0), |ui| rows(ui, labels, c, w));
        if let Some(i) = pick { *cur = i; open = false; changed = true; }
        else if clicked_outside(&ctx, &[pr, rect]) { open = false; }
    }
    ctx.data_mut(|d| d.insert_temp(oid, open));
    (changed, carry)
}

pub fn check_row(ui: &mut Ui, w: f32, label: &str, on: &mut bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click());
    if resp.hovered() { ui.painter().rect_filled(r, 0.0, BG3); }
    let cb = Rect::from_min_size(pos2(r.min.x + 6.0, r.center().y - 6.0), vec2(12.0, 12.0));
    ui.painter().rect_stroke(cb, 0.0, st(if resp.hovered() { ACCENT_HI } else { EDGE }));
    if *on { ui.painter().rect_filled(cb.shrink(3.0), 0.0, ACCENT); }
    ui.painter().text(pos2(r.min.x + 26.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.0), TEXT);
    if resp.clicked() { *on = !*on; true } else { false }
}

pub fn radio_row(ui: &mut Ui, w: f32, label: &str, selected: bool) -> bool {
    let (r, resp) = ui.allocate_exact_size(vec2(w, H), Sense::click());
    if resp.hovered() { ui.painter().rect_filled(r, 0.0, BG3); }
    let c = pos2(r.min.x + 12.0, r.center().y);
    ui.painter().circle_stroke(c, 6.0, st(if resp.hovered() { ACCENT_HI } else { EDGE }));
    if selected { ui.painter().circle_filled(c, 3.0, ACCENT); }
    ui.painter().text(pos2(r.min.x + 26.0, r.center().y), Align2::LEFT_CENTER, label, FontId::proportional(12.0), if selected { TEXT } else { TEXT_DIM });
    resp.clicked()
}
