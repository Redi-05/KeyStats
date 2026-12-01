//! Frise : barres empilées par logiciel, hachures, graduations, sélection, info-bulles.
use super::*;
use super::helpers::{fmt_axis, nice_ticks, fmt_ts, step_short, step_label};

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
    // ================= frise =================
    pub(super) fn timeline(&mut self, ui: &mut Ui, r: Rect, step: Step) {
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
}
