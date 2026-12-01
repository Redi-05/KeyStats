//! Barre de défilement sous la frise.
use super::*;

impl App {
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

    pub(super) fn scrollbar(&mut self, ui: &mut Ui, track: Rect) {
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
}
