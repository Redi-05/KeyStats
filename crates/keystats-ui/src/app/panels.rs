//! Zone de droite (dates, infos) et pied de page.
use super::*;
use super::helpers::{fmt_int, fmt_dur, fmt_span, fmt_bytes};

impl App {
    // ================= zone de droite : dates + infos =================
    pub(super) fn config_zone(&mut self, ui: &mut Ui, r: Rect) {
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

    pub(super) fn footer(&mut self, ui: &mut Ui) {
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
