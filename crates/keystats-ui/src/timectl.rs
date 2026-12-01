//! Unités de temps, pas (barres / snap), arrondis en heure locale, formats de plages.
use chrono::{DateTime, Datelike, Local, NaiveDate, NaiveDateTime, TimeZone};

pub fn local_naive(t: i64) -> NaiveDateTime {
    Local.timestamp_opt(t, 0).single().map(|d| d.naive_local())
        .unwrap_or_else(|| DateTime::from_timestamp(t, 0).map(|d| d.naive_utc()).unwrap_or_default())
}
pub fn from_local(n: NaiveDateTime) -> i64 {
    Local.from_local_datetime(&n).earliest().map(|d| d.timestamp()).unwrap_or_else(|| n.and_utc().timestamp())
}
fn offset_at(t: i64) -> i64 { local_naive(t).and_utc().timestamp() - t }
fn days_of(t: i64) -> i64 { local_naive(t).date().num_days_from_ce() as i64 }
fn midnight(days_ce: i64) -> i64 {
    NaiveDate::from_num_days_from_ce_opt(days_ce as i32).and_then(|d| d.and_hms_opt(0, 0, 0)).map(from_local).unwrap_or(0)
}
fn month_idx(t: i64) -> i64 { let n = local_naive(t); n.year() as i64 * 12 + n.month0() as i64 }
fn month_start(idx: i64) -> i64 {
    let (y, m) = (idx.div_euclid(12), idx.rem_euclid(12) + 1);
    NaiveDate::from_ymd_opt(y as i32, m as u32, 1).and_then(|d| d.and_hms_opt(0, 0, 0)).map(from_local).unwrap_or(0)
}

/// Durée courte : 45s, 12min, 1h, 1h30, 2j, 2j6h.
pub fn fmt_dur_short(secs: i64) -> String {
    let s = secs.max(0);
    if s < 60 { return format!("{}s", s); }
    if s < 3600 { return format!("{}min", s / 60); }
    if s < 86_400 {
        let (h, m) = (s / 3600, (s % 3600) / 60);
        return if m == 0 { format!("{}h", h) } else { format!("{}h{:02}", h, m) };
    }
    let (d, h) = (s / 86_400, (s % 86_400) / 3600);
    if h == 0 { format!("{}j", d) } else { format!("{}j{}h", d, h) }
}

/// "26/11/2026 11:00 - 12:00 (1h)" ; la date n'est répétée que si la plage change de jour.
pub fn fmt_range(t0: i64, t1: i64) -> String {
    let (a, b) = (local_naive(t0), local_naive(t1));
    let same_day = local_naive(t1.max(t0 + 1) - 1).date() == a.date();
    let dur = fmt_dur_short(t1 - t0);
    if same_day { format!("{} - {} ({})", a.format("%d/%m/%Y %H:%M"), b.format("%H:%M"), dur) }
    else { format!("{} - {} ({})", a.format("%d/%m/%Y %H:%M"), b.format("%d/%m/%Y %H:%M"), dur) }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Unit { Min, Hour, Day, Week, Month, Year }
impl Unit {
    pub const ALL: [Unit; 6] = [Unit::Min, Unit::Hour, Unit::Day, Unit::Week, Unit::Month, Unit::Year];
    pub fn label(self) -> &'static str {
        match self { Unit::Min => "min", Unit::Hour => "h", Unit::Day => "j", Unit::Week => "sem", Unit::Month => "M", Unit::Year => "a" }
    }
    fn secs(self) -> i64 {
        match self { Unit::Min => 60, Unit::Hour => 3600, Unit::Day => 86_400, Unit::Week => 604_800, Unit::Month => 2_592_000, Unit::Year => 31_536_000 }
    }
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Step { pub val: i64, pub unit: Unit }

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Sel { Auto, Fixed(Step) }

impl Step {
    pub fn new(val: i64, unit: Unit) -> Self { Self { val, unit } }
    pub fn secs(&self) -> i64 { self.val.max(1) * self.unit.secs() }
    pub fn unit_secs(&self) -> i64 { self.unit.secs() }
    pub fn floor(&self, t: i64) -> i64 {
        let v = self.val.max(1);
        match self.unit {
            Unit::Min | Unit::Hour => { let s = self.secs(); let off = offset_at(t); (t + off).div_euclid(s) * s - off }
            Unit::Day => midnight(days_of(t).div_euclid(v) * v),
            Unit::Week => { let w = (days_of(t) - 1).div_euclid(7); midnight(w.div_euclid(v) * v * 7 + 1) }
            Unit::Month => month_start(month_idx(t).div_euclid(v) * v),
            Unit::Year => { let per = 12 * v; month_start(month_idx(t).div_euclid(per) * per) }
        }
    }
    pub fn next(&self, s: i64) -> i64 {
        let v = self.val.max(1);
        let r = match self.unit {
            Unit::Min | Unit::Hour => s + self.secs(),
            Unit::Day => midnight(days_of(s) + v),
            Unit::Week => midnight(days_of(s) + 7 * v),
            Unit::Month => month_start(month_idx(s) + v),
            Unit::Year => month_start(month_idx(s) + 12 * v),
        };
        if r > s { r } else { s + self.secs() }
    }
    pub fn round(&self, t: i64) -> i64 {
        let a = self.floor(t);
        let b = self.next(a);
        if t - a <= b - t { a } else { b }
    }
}

const SNAPS: [(i64, Unit); 18] = [
    (1, Unit::Min), (5, Unit::Min), (15, Unit::Min), (30, Unit::Min),
    (1, Unit::Hour), (3, Unit::Hour), (6, Unit::Hour), (12, Unit::Hour),
    (1, Unit::Day), (2, Unit::Day), (1, Unit::Week), (2, Unit::Week),
    (1, Unit::Month), (3, Unit::Month), (6, Unit::Month),
    (1, Unit::Year), (2, Unit::Year), (5, Unit::Year),
];
pub fn auto_snap(width: i64) -> Step {
    let target = (width / 10).max(60);
    let mut best = SNAPS[0];
    for c in SNAPS { if Step::new(c.0, c.1).secs() <= target { best = c; } }
    Step::new(best.0, best.1)
}

const BARS: [(i64, Unit); 10] = [
    (1, Unit::Min), (5, Unit::Min), (15, Unit::Min), (1, Unit::Hour), (3, Unit::Hour),
    (6, Unit::Hour), (1, Unit::Day), (1, Unit::Week), (1, Unit::Month), (1, Unit::Year),
];
pub fn auto_bar(width: i64, px: f32) -> Step {
    let max = (px / 3.0).max(1.0) as i64;
    for c in BARS { let s = Step::new(c.0, c.1); if width / s.secs() <= max { return s; } }
    Step::new(1, Unit::Year)
}
