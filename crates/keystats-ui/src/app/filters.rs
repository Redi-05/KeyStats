//! Filtre de logiciels (menu déroulant avec cases à cocher).
use super::*;
use super::helpers::{fmt_int};

impl App {
    // ================= filtre de logiciels =================
    pub(super) fn filters(&mut self, ui: &mut Ui, btn: Rect) {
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
}
