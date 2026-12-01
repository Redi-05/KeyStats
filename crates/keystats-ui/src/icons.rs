use eframe::egui::{self, Color32, Rect, Ui};

#[derive(Clone, Copy)]
pub enum Icon { Magnet, BarWidth, Calendar, Filter, Eye, EyeOff, Grab, Grabbing }

/// Dessine une icône SVG monochrome, teintée.
pub fn paint(ui: &Ui, rect: Rect, icon: Icon, tint: Color32) {
    let src = match icon {
        Icon::Magnet => egui::include_image!("../assets/icons/magnet.svg"),
        Icon::BarWidth => egui::include_image!("../assets/icons/bar-width.svg"),
        Icon::Calendar => egui::include_image!("../assets/icons/calendar.svg"),
        Icon::Filter => egui::include_image!("../assets/icons/filter.svg"),
        Icon::Eye => egui::include_image!("../assets/icons/eye.svg"),
        Icon::EyeOff => egui::include_image!("../assets/icons/eye-off.svg"),
        Icon::Grab => egui::include_image!("../assets/icons/grab.svg"),
        Icon::Grabbing => egui::include_image!("../assets/icons/grabbing.svg"),
    };
    egui::Image::new(src).tint(tint).paint_at(ui, rect);
}
