//! Cache des barres, regroupement par pixel, chargement et zoom.
use super::*;

impl App {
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

    pub(super) fn rebuild_agg(&mut self, k: i64, step: Step) {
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

    pub(super) fn poll(&mut self) {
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

    pub(super) fn snap_step(&self, width: i64) -> Step { match self.snap_sel { Sel::Fixed(s) => s, Sel::Auto => auto_snap(width) } }
    pub(super) fn snap(&self, t: i64, width: i64) -> i64 { self.snap_step(width).round(t) }

    pub(super) fn effective_step(&mut self, px: f32) -> Step {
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

    pub(super) fn ensure_loaded(&mut self, step: Step) {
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

    pub(super) fn zoom_at(&mut self, frac: f64, factor: f64) {
        let (s, e) = self.view;
        let w = (e - s) as f64;
        let nw = (w * factor).clamp(MIN_SPAN as f64, 3.0e9);
        let anchor = s as f64 + frac * w;
        let ns = (anchor - frac * nw).round() as i64;
        self.view = (ns, ns + nw.round() as i64);
    }
}
