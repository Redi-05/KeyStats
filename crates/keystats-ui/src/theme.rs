use eframe::egui::{self, vec2, Color32, Id, Rect, Rounding, Stroke, Visuals};

pub const BG0: Color32 = Color32::from_rgb(30, 31, 34);
pub const BG1: Color32 = Color32::from_rgb(43, 45, 49);
pub const BG2: Color32 = Color32::from_rgb(49, 51, 56);
pub const BG3: Color32 = Color32::from_rgb(64, 66, 73);
pub const TEXT: Color32 = Color32::from_rgb(219, 222, 225);
pub const TEXT_DIM: Color32 = Color32::from_rgb(148, 155, 164);
pub const ICON: Color32 = Color32::from_rgb(140, 146, 155);
pub const EDGE: Color32 = Color32::from_rgb(86, 89, 97);
pub const ACCENT: Color32 = Color32::from_rgb(0x66, 0xe0, 0xff);
pub const ACCENT_HI: Color32 = Color32::from_rgb(0x00, 0xcc, 0xff);

pub fn st(c: Color32) -> Stroke { Stroke::new(1.0_f32, c) }

pub fn mix(a: Color32, b: Color32, t: f32) -> Color32 {
    let t = t.clamp(0.0, 1.0);
    let f = |x: u8, y: u8| (x as f32 + (y as f32 - x as f32) * t).round() as u8;
    Color32::from_rgb(f(a.r(), b.r()), f(a.g(), b.g()), f(a.b(), b.b()))
}

pub fn shade(c: Color32, f: f32) -> Color32 {
    Color32::from_rgb((c.r() as f32 * f) as u8, (c.g() as f32 * f) as u8, (c.b() as f32 * f) as u8)
}

/// Contour d'un élément interactif : gris au repos, bleuit progressivement quand la souris s'approche,
/// bleu vif au survol / à la sélection.
pub fn edge(ctx: &egui::Context, id: Id, rect: Rect, active: bool) -> Color32 {
    let d = ctx.input(|i| i.pointer.hover_pos()).map(|p| {
        let dx = (rect.min.x - p.x).max(p.x - rect.max.x).max(0.0);
        let dy = (rect.min.y - p.y).max(p.y - rect.max.y).max(0.0);
        (dx * dx + dy * dy).sqrt()
    }).unwrap_or(1.0e6);
    let prox = (1.0 - d / 90.0).clamp(0.0, 1.0);
    let a = ctx.animate_bool_with_time(id.with("edge"), active, 0.12);
    mix(mix(EDGE, ACCENT, prox * prox * 0.85), ACCENT_HI, a)
}

pub fn apply(ctx: &egui::Context) {
    let mut v = Visuals::dark();
    v.panel_fill = BG1;
    v.window_fill = BG1;
    v.extreme_bg_color = BG0;
    v.faint_bg_color = BG1;
    v.window_rounding = Rounding::ZERO;
    v.menu_rounding = Rounding::ZERO;
    v.override_text_color = Some(TEXT);
    v.selection.bg_fill = Color32::from_rgb(0, 90, 115);
    v.selection.stroke = st(ACCENT_HI);
    let w = &mut v.widgets;
    for s in [&mut w.noninteractive, &mut w.inactive, &mut w.hovered, &mut w.active, &mut w.open] {
        s.rounding = Rounding::ZERO;
    }
    w.noninteractive.bg_stroke = st(BG3);
    w.inactive.bg_fill = BG2;
    w.inactive.weak_bg_fill = BG2;
    w.inactive.bg_stroke = st(EDGE);
    w.hovered.bg_fill = BG3;
    w.hovered.weak_bg_fill = BG3;
    w.hovered.bg_stroke = st(ACCENT_HI);
    w.active.bg_fill = BG3;
    w.active.weak_bg_fill = BG3;
    w.active.bg_stroke = st(ACCENT_HI);
    w.open.bg_fill = BG3;
    w.open.weak_bg_fill = BG3;
    w.open.bg_stroke = st(ACCENT_HI);
    ctx.set_visuals(v);
    ctx.style_mut(|s| {
        s.interaction.tooltip_delay = 1.0;
        s.spacing.item_spacing = vec2(6.0, 4.0);
        s.spacing.button_padding = vec2(8.0, 3.0);
    });
}
