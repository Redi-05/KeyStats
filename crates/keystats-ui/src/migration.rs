//! Assistant de migration v4/v5 -> v6 : laisse l'utilisateur choisir sous quelle disposition
//! (layout) ses anciennes touches ont été enregistrées, avec aperçu en direct de ses propres stats.
use crate::settings;
use crate::theme::*;
use crate::ui_extra::radio_row;
use crate::widgets::{flat_button, H};
use eframe::egui::{self, pos2, vec2, Align2, Color32, FontId, Id, Margin, Rect, Sense, Ui};
use keystats_db::keys::{char_label, Layout, MigrationLayout, LAYOUT_SCANS};
use keystats_db::{MigrationPreview, Report};
use std::collections::{HashMap, HashSet};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{channel, Receiver};
use std::time::Duration;
use windows::core::HSTRING;
use windows::Win32::Foundation::CloseHandle;
use windows::Win32::System::Threading::{
    CreateEventW, OpenMutexW, SetEvent, SYNCHRONIZATION_ACCESS_RIGHTS,
};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyboardLayout, GetKeyboardLayoutList, MapVirtualKeyExW, ToUnicodeEx, HKL,
    MAPVK_VK_TO_CHAR, MAPVK_VSC_TO_VK_EX,
};

const DETACHED: u32 = 0x0000_0008;
const STOP_EVENT: &str = "Local\\KeyStatsCoreStop";
const CORE_MUTEX: &str = "Local\\KeyStatsCore";

pub enum MigAction {
    None,
    OpenDashboard(PathBuf),
}

struct LayoutChoice {
    layout: MigrationLayout,
    badge: Option<String>,
}

enum MigState {
    Idle,
    Running(Receiver<Result<Report, String>>),
    Done(Report),
    Error(String),
}

pub struct MigrationScreen {
    path: PathBuf,
    from_version: i64,
    preview: MigrationPreview,
    choices: Vec<LayoutChoice>,
    selected: usize,
    state: MigState,
}

impl MigrationScreen {
    pub fn new(path: PathBuf, from_version: i64) -> Self {
        let preview = keystats_db::preview_old_keys(&path).unwrap_or_else(|_| MigrationPreview {
            from_version,
            ..Default::default()
        });
        let settings_path = path.with_file_name("ui-settings.ini");
        let cfg = settings::load(&settings_path);
        let saved_layout = cfg
            .get("kb.layout")
            .and_then(|s| s.parse::<usize>().ok())
            .and_then(|i| Layout::ALL.get(i).copied());

        let (win_active, win_customs) = detect_windows_layouts();
        let mut choices: Vec<LayoutChoice> = Layout::ALL
            .iter()
            .map(|&l| {
                let badge = if saved_layout == Some(l) {
                    Some("réglage actuel".to_string())
                } else if win_active == Some(WinDetected::Preset(l)) {
                    Some("détecté sous Windows".to_string())
                } else {
                    None
                };
                LayoutChoice {
                    layout: MigrationLayout::from_preset(l),
                    badge,
                }
            })
            .collect();

        let mut active_custom_idx = None;
        for (is_active, custom) in win_customs {
            let idx = choices.len();
            if is_active {
                active_custom_idx = Some(idx);
            }
            choices.push(LayoutChoice {
                layout: custom,
                badge: if is_active { Some("actif sous Windows".to_string()) } else { Some("installé sous Windows".to_string()) },
            });
        }

        // Sélection par défaut : réglage ui-settings.ini -> layout Windows actif -> AZERTY (FR)
        let selected = if let Some(l) = saved_layout {
            Layout::ALL.iter().position(|x| *x == l).unwrap_or(2)
        } else if let Some(WinDetected::Preset(l)) = win_active {
            Layout::ALL.iter().position(|x| *x == l).unwrap_or(2)
        } else if let Some(idx) = active_custom_idx {
            idx
        } else {
            2 // AZERTY (FR)
        };

        Self {
            path,
            from_version,
            preview,
            choices,
            selected,
            state: MigState::Idle,
        }
    }

    pub fn ui(&mut self, ctx: &egui::Context) -> MigAction {
        let mut action = MigAction::None;

        if let MigState::Running(rx) = &self.state {
            if let Ok(res) = rx.try_recv() {
                self.state = match res {
                    Ok(rep) => MigState::Done(rep),
                    Err(e) => MigState::Error(e),
                };
            } else {
                ctx.request_repaint_after(Duration::from_millis(80));
            }
        }

        egui::CentralPanel::default()
            .frame(egui::Frame::none().fill(BG0).inner_margin(Margin::same(24.0)))
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                    let avail = ui.available_rect_before_wrap();
                    let card_w = avail.width().clamp(560.0, 860.0);
                    let inner_w = card_w - 44.0;
                    let left_pad = ((avail.width() - card_w) * 0.5).max(0.0);

                    ui.horizontal(|ui| {
                        ui.add_space(left_pad);
                        egui::Frame::none()
                            .fill(BG1)
                            .stroke(st(BG3))
                            .inner_margin(Margin::same(22.0))
                            .show(ui, |ui| {
                                ui.vertical(|ui| {
                                    ui.set_min_width(inner_w);
                                    ui.set_max_width(inner_w);
                                    action = self.card_contents(ui, ctx, inner_w);
                                });
                            });
                    });
                });
            });

        action
    }

    fn card_contents(&mut self, ui: &mut Ui, ctx: &egui::Context, card_inner_w: f32) -> MigAction {
        let mut action = MigAction::None;

        ui.label(
            egui::RichText::new(format!("Mise à jour KeyStats {}", env!("CARGO_PKG_VERSION")))
                .size(22.0)
                .color(ACCENT),
        );
        ui.label(
            egui::RichText::new(format!(
                "Migration de la base de données (schéma v{} -> v{})",
                self.from_version,
                keystats_db::CURRENT
            ))
            .size(13.0)
            .color(TEXT_DIM),
        );
        ui.add_space(12.0);

        let box_w = card_inner_w - 24.0;
        egui::Frame::none()
            .fill(BG0)
            .stroke(st(BG2))
            .inner_margin(Margin::same(12.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(box_w);
                    ui.set_max_width(box_w);
                    ui.label(
                        egui::RichText::new(
                            "Désormais, les touches sont enregistrées en fonction de la disposition active du clavier (le caractère tapé) et non plus selon leur position physique.",
                        )
                        .size(13.0)
                        .color(TEXT),
                    );
                    ui.add_space(4.0);
                    ui.label(
                        egui::RichText::new(
                            "Choisissez la disposition sous laquelle vos anciennes touches ont été enregistrées afin de convertir votre historique. Une sauvegarde complète (.bak) est créée automatiquement avant toute modification.",
                        )
                        .size(12.0)
                        .color(TEXT_DIM),
                    );
                });
            });

        ui.add_space(16.0);

        match &self.state {
            MigState::Done(rep) => {
                let done_w = card_inner_w - 28.0;
                egui::Frame::none()
                    .fill(Color32::from_rgb(20, 48, 56))
                    .stroke(st(ACCENT))
                    .inner_margin(Margin::same(14.0))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_min_width(done_w);
                            ui.set_max_width(done_w);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Migration réussie (v{} -> v{}) !",
                                    rep.from, rep.to
                                ))
                                .size(16.0)
                                .color(ACCENT),
                            );
                            ui.add_space(4.0);
                            ui.label(
                                egui::RichText::new(format!(
                                    "Disposition appliquée : {}",
                                    self.choices[self.selected].layout.name
                                ))
                                .size(13.0)
                                .color(TEXT),
                            );
                            if let Some(bak) = &rep.backup {
                                ui.add_space(4.0);
                                ui.label(
                                    egui::RichText::new(format!("Sauvegarde créée : {}", bak.display()))
                                        .size(11.5)
                                        .color(TEXT_DIM),
                                );
                            }
                        });
                    });
                ui.add_space(16.0);
                let enter = ctx.input(|i| i.key_pressed(egui::Key::Enter));
                if accent_button(ui, Id::new("mig_open"), "Ouvrir KeyStats") || enter {
                    action = MigAction::OpenDashboard(self.path.clone());
                }
                return action;
            }
            MigState::Running(_) => {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.add_space(8.0);
                    ui.label(
                        egui::RichText::new("Sauvegarde et conversion de la base en cours…")
                            .size(14.0)
                            .color(TEXT),
                    );
                });
                ui.add_space(8.0);
                ui.label(
                    egui::RichText::new("Ne fermez pas cette fenêtre : l'opération ne prend que quelques secondes.")
                        .size(12.0)
                        .color(TEXT_DIM),
                );
                return action;
            }
            _ => {}
        }

        // Deux colonnes : choix du layout à gauche, aperçu clavier + top touches à droite
        let col_gap = 16.0;
        let left_w = 230.0_f32.min(card_inner_w * 0.34);
        let right_w = (card_inner_w - left_w - col_gap).max(260.0);

        ui.horizontal_top(|ui| {
            ui.spacing_mut().item_spacing.x = 0.0;
            ui.vertical(|ui| {
                ui.set_min_width(left_w);
                ui.set_max_width(left_w);
                ui.label(egui::RichText::new("Disposition d'origine").size(12.0).color(TEXT_DIM));
                ui.add_space(6.0);
                let row_w = left_w - 12.0;
                egui::Frame::none()
                    .fill(BG0)
                    .stroke(st(BG2))
                    .inner_margin(Margin::same(6.0))
                    .show(ui, |ui| {
                        ui.vertical(|ui| {
                            ui.set_min_width(row_w);
                            ui.set_max_width(row_w);
                            for (i, ch) in self.choices.iter().enumerate() {
                                if radio_row(ui, row_w, &ch.layout.name, self.selected == i) {
                                    self.selected = i;
                                }
                                if let Some(b) = &ch.badge {
                                    ui.horizontal(|ui| {
                                        ui.add_space(26.0);
                                        ui.label(egui::RichText::new(b).size(10.5).color(ACCENT));
                                    });
                                    ui.add_space(2.0);
                                }
                            }
                        });
                    });
            });

            ui.add_space(col_gap);

            ui.vertical(|ui| {
                ui.set_min_width(right_w);
                ui.set_max_width(right_w);
                let chosen = &self.choices[self.selected].layout;
                ui.label(
                    egui::RichText::new(format!("Aperçu : {}", chosen.name))
                        .size(12.0)
                        .color(TEXT_DIM),
                );
                ui.add_space(6.0);
                self.draw_mini_keyboard(ui, right_w, chosen);
                ui.add_space(12.0);
                self.draw_top_preview(ui, right_w, chosen);
            });
        });

        if let MigState::Error(msg) = &self.state {
            ui.add_space(12.0);
            let err_w = card_inner_w - 20.0;
            egui::Frame::none()
                .fill(Color32::from_rgb(60, 22, 24))
                .stroke(st(Color32::from_rgb(200, 75, 75)))
                .inner_margin(Margin::same(10.0))
                .show(ui, |ui| {
                    ui.vertical(|ui| {
                        ui.set_min_width(err_w);
                        ui.set_max_width(err_w);
                        ui.label(
                            egui::RichText::new(format!("Échec de la migration : {msg}"))
                                .size(12.5)
                                .color(Color32::from_rgb(255, 160, 160)),
                        );
                        ui.label(
                            egui::RichText::new("La base d'origine n'a pas été modifiée.")
                                .size(11.5)
                                .color(TEXT_DIM),
                        );
                    });
                });
        }

        ui.add_space(18.0);
        ui.horizontal(|ui| {
            if accent_button(ui, Id::new("mig_start"), "Migrer la base de données") {
                self.start_migration(ctx.clone());
            }
            ui.add_space(8.0);
            if flat_button(ui, Id::new("mig_quit"), "Quitter") {
                ctx.send_viewport_cmd(egui::ViewportCommand::Close);
            }
        });
        ui.add_space(6.0);
        ui.label(
            egui::RichText::new(format!("Base : {}", self.path.display()))
                .size(11.0)
                .color(TEXT_DIM),
        );

        action
    }

    fn draw_mini_keyboard(&self, ui: &mut Ui, w: f32, layout: &MigrationLayout) {
        let rows: [&[i64]; 4] = [
            &[0x029, 0x002, 0x003, 0x004, 0x005, 0x006, 0x007, 0x008, 0x009, 0x00A, 0x00B, 0x00C, 0x00D],
            if layout.iso {
                &[0x010, 0x011, 0x012, 0x013, 0x014, 0x015, 0x016, 0x017, 0x018, 0x019, 0x01A, 0x01B]
            } else {
                &[0x010, 0x011, 0x012, 0x013, 0x014, 0x015, 0x016, 0x017, 0x018, 0x019, 0x01A, 0x01B, 0x02B]
            },
            if layout.iso {
                &[0x01E, 0x01F, 0x020, 0x021, 0x022, 0x023, 0x024, 0x025, 0x026, 0x027, 0x028, 0x02B]
            } else {
                &[0x01E, 0x01F, 0x020, 0x021, 0x022, 0x023, 0x024, 0x025, 0x026, 0x027, 0x028]
            },
            if layout.iso {
                &[0x056, 0x02C, 0x02D, 0x02E, 0x02F, 0x030, 0x031, 0x032, 0x033, 0x034, 0x035]
            } else {
                &[0x02C, 0x02D, 0x02E, 0x02F, 0x030, 0x031, 0x032, 0x033, 0x034, 0x035]
            },
        ];
        let offsets = [0.0_f32, 0.5, 0.75, if layout.iso { 0.25 } else { 1.25 }];
        let top_set: HashSet<i64> = self.preview.top_layout_keys.iter().take(8).map(|(k, _)| *k).collect();
        let counts: HashMap<i64, i64> = self.preview.top_layout_keys.iter().copied().collect();

        let pad = 8.0;
        let max_cols = 13.5_f32;
        let u = ((w - 2.0 * pad) / max_cols).clamp(18.0, 34.0);
        let kb_w = max_cols * u;
        let h = pad * 2.0 + 4.0 * u;
        let (rect, _) = ui.allocate_exact_size(vec2(w, h), Sense::hover());
        ui.painter().rect_filled(rect, 0.0, BG0);
        ui.painter().rect_stroke(rect, 0.0, st(BG2));

        let origin = pos2(rect.center().x - kb_w * 0.5, rect.min.y + pad);
        for (ri, row) in rows.iter().enumerate() {
            for (ci, &sc) in row.iter().enumerate() {
                let kr = Rect::from_min_size(
                    origin + vec2((offsets[ri] + ci as f32) * u, ri as f32 * u),
                    vec2(u, u),
                )
                .shrink(1.5);
                let is_top = top_set.contains(&sc);
                let fill = if is_top { Color32::from_rgb(28, 66, 82) } else { BG2 };
                let border = if is_top { ACCENT } else { BG3 };
                ui.painter().rect_filled(kr, 0.0, fill);
                ui.painter().rect_stroke(kr, 0.0, st(border));
                let lab = layout.resolve_scan(sc).map(|(_, s)| s).unwrap_or("?");
                ui.painter().text(
                    kr.center(),
                    Align2::CENTER_CENTER,
                    lab,
                    FontId::proportional((u * 0.42).clamp(10.0, 14.0)),
                    if is_top { Color32::WHITE } else { TEXT },
                );
                if let Some(&n) = counts.get(&sc) {
                    let resp = ui.interact(kr, Id::new(("mig_k", ri, ci)), Sense::hover());
                    resp.on_hover_text(format!("{lab} : {} pressions enregistrées", fmt_int(n)));
                }
            }
        }
    }

    fn draw_top_preview(&self, ui: &mut Ui, w: f32, layout: &MigrationLayout) {
        ui.label(
            egui::RichText::new(format!(
                "Aperçu de vos touches les plus utilisées ({} pressions au total)",
                fmt_int(self.preview.total_presses)
            ))
            .size(12.0)
            .color(TEXT_DIM),
        );
        ui.add_space(6.0);
        let inner_w = w - 20.0;
        egui::Frame::none()
            .fill(BG0)
            .stroke(st(BG2))
            .inner_margin(Margin::same(10.0))
            .show(ui, |ui| {
                ui.vertical(|ui| {
                    ui.set_min_width(inner_w);
                    ui.set_max_width(inner_w);
                    if self.preview.top_layout_keys.is_empty() {
                        ui.label(
                            egui::RichText::new("Aucune touche alphanumérique trouvée dans l'ancienne base.")
                                .size(12.0)
                                .color(TEXT_DIM),
                        );
                        return;
                    }
                    let top: Vec<(String, i64)> = self
                        .preview
                        .top_layout_keys
                        .iter()
                        .take(8)
                        .map(|&(sc, n)| {
                            let name = layout
                                .resolve_scan(sc)
                                .map(|(_, s)| s.to_string())
                                .unwrap_or_else(|| format!("#{sc:X}"));
                            (name, n)
                        })
                        .collect();
                    let max_n = top.first().map(|(_, n)| *n).unwrap_or(1).max(1);
                    let gap = 10.0;
                    let col_w = ((inner_w - gap) * 0.5).max(100.0);
                    for row in 0..4 {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 0.0;
                            for col in 0..2 {
                                let idx = row + col * 4;
                                if let Some((nm, n)) = top.get(idx) {
                                    let (rr, _) = ui.allocate_exact_size(vec2(col_w, 20.0), Sense::hover());
                                    let bar_w = rr.width() * (*n as f32 / max_n as f32);
                                    ui.painter().rect_filled(
                                        Rect::from_min_size(rr.min, vec2(bar_w, rr.height())),
                                        0.0,
                                        shade(ACCENT, 0.28),
                                    );
                                    ui.painter().text(
                                        pos2(rr.min.x + 6.0, rr.center().y),
                                        Align2::LEFT_CENTER,
                                        format!("{}.  {}", idx + 1, nm),
                                        FontId::proportional(12.5),
                                        TEXT,
                                    );
                                    ui.painter().text(
                                        pos2(rr.max.x - 6.0, rr.center().y),
                                        Align2::RIGHT_CENTER,
                                        fmt_int(*n),
                                        FontId::proportional(12.0),
                                        TEXT_DIM,
                                    );
                                } else {
                                    ui.allocate_exact_size(vec2(col_w, 20.0), Sense::hover());
                                }
                                if col == 0 {
                                    ui.add_space(gap);
                                }
                            }
                        });
                    }
                    ui.add_space(6.0);
                    ui.label(
                        egui::RichText::new(
                            "Vérifiez que ces touches correspondent bien à vos touches habituelles (ex. E, A, S… et non Q à la place de A).",
                        )
                        .size(11.0)
                        .color(TEXT_DIM),
                    );
                });
            });
    }

    fn start_migration(&mut self, ctx: egui::Context) {
        let path = self.path.clone();
        let layout = self.choices[self.selected].layout.clone();
        let is_default = same_path(&path, &keystats_db::default_path());
        let (tx, rx) = channel();
        self.state = MigState::Running(rx);

        std::thread::Builder::new()
            .name("db-migrate".into())
            .spawn(move || {
                if is_default {
                    stop_core_if_running();
                }
                let res = keystats_db::open_and_migrate_with_layout(&path, &layout)
                    .map(|(_, rep)| rep)
                    .map_err(|e| e.to_string());
                if res.is_ok() {
                    migrate_ui_settings(&path, &layout);
                    if is_default {
                        start_core_beside_ui();
                    }
                }
                let _ = tx.send(res);
                ctx.request_repaint();
            })
            .expect("thread");
    }
}

fn accent_button(ui: &mut Ui, id: Id, label: &str) -> bool {
    let w = ui.fonts(|f| f.layout_no_wrap(label.to_owned(), FontId::proportional(13.0), TEXT).size().x) + 24.0;
    let (rect, _) = ui.allocate_exact_size(vec2(w, H + 6.0), Sense::hover());
    let r = ui.interact(rect, id, Sense::click());
    let fill = if r.hovered() {
        Color32::from_rgb(0, 108, 138)
    } else {
        Color32::from_rgb(0, 82, 106)
    };
    let stroke = if r.hovered() { ACCENT_HI } else { ACCENT };
    ui.painter().rect_filled(rect, 0.0, fill);
    ui.painter().rect_stroke(rect, 0.0, st(stroke));
    ui.painter().text(
        rect.center(),
        Align2::CENTER_CENTER,
        label,
        FontId::proportional(13.0),
        Color32::WHITE,
    );
    r.clicked()
}

fn fmt_int(n: i64) -> String {
    let s = n.abs().to_string();
    let mut out = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            out.push(' ');
        }
        out.push(c);
    }
    format!("{}{}", if n < 0 { "-" } else { "" }, out.chars().rev().collect::<String>())
}

fn same_path(a: &Path, b: &Path) -> bool {
    let norm = |p: &Path| {
        std::fs::canonicalize(p)
            .unwrap_or_else(|_| p.to_path_buf())
            .to_string_lossy()
            .to_lowercase()
    };
    norm(a) == norm(b)
}

fn is_core_running() -> bool {
    unsafe {
        match OpenMutexW(SYNCHRONIZATION_ACCESS_RIGHTS(0x0010_0000), false, &HSTRING::from(CORE_MUTEX)) {
            Ok(h) => {
                let _ = CloseHandle(h);
                true
            }
            Err(_) => false,
        }
    }
}

/// Si une ancienne instance de `keystats-core` tourne encore, on lui demande de flush et quitter proprement.
fn stop_core_if_running() {
    if !is_core_running() {
        return;
    }
    unsafe {
        if let Ok(h) = CreateEventW(None, false, false, &HSTRING::from(STOP_EVENT)) {
            let _ = SetEvent(h);
            let _ = CloseHandle(h);
        }
    }
    for _ in 0..20 {
        std::thread::sleep(Duration::from_millis(150));
        if !is_core_running() {
            return;
        }
    }
}

/// Relance `keystats-core.exe` placé à côté de `keystats-ui.exe` après migration de la base par défaut.
fn start_core_beside_ui() {
    if is_core_running() {
        return;
    }
    if let Ok(exe) = std::env::current_exe() {
        if let Some(dir) = exe.parent() {
            for name in ["keystats-core.exe", "keystats-collector.exe", "keystats.exe"] {
                let p = dir.join(name);
                if p.exists() {
                    let _ = Command::new(p).current_dir(dir).creation_flags(DETACHED).spawn();
                    return;
                }
            }
        }
    }
}

/// Met à jour `ui-settings.ini` après la migration v5 -> v6 : convertit d'éventuelles touches désactivées
/// (`kb.disabled`) vers leurs nouveaux identifiants v6, et mémorise la disposition si elle n'était pas définie.
fn migrate_ui_settings(db_path: &Path, layout: &MigrationLayout) {
    let settings_path = db_path.with_file_name("ui-settings.ini");
    let mut cfg = settings::load(&settings_path);
    let mut changed = false;

    if let Some(dis) = cfg.get("kb.disabled").cloned() {
        let mut new_ids: Vec<i64> = Vec::new();
        for tok in dis.split(',') {
            if let Ok(id) = tok.trim().parse::<i64>() {
                let mapped = layout.resolve_scan(id).map(|(nid, _)| nid).unwrap_or(id);
                if !new_ids.contains(&mapped) {
                    new_ids.push(mapped);
                }
            }
        }
        new_ids.sort();
        let rendered = new_ids.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(",");
        if rendered != dis {
            cfg.insert("kb.disabled".into(), rendered);
            changed = true;
        }
    }
    if !cfg.contains_key("kb.layout") {
        if let Some(preset) = layout.preset {
            if let Some(idx) = Layout::ALL.iter().position(|l| *l == preset) {
                cfg.insert("kb.layout".into(), idx.to_string());
                changed = true;
            }
        }
    }
    if changed {
        let mut lines: Vec<(String, String)> = cfg.into_iter().collect();
        lines.sort_by(|a, b| a.0.cmp(&b.0));
        settings::save(&settings_path, &settings::render(&lines));
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum WinDetected {
    Preset(Layout),
    Custom,
}

fn hkl_chars(hkl: HKL) -> Vec<(i64, char)> {
    let mut entries = Vec::new();
    unsafe {
        for &sc in &LAYOUT_SCANS {
            let vk = MapVirtualKeyExW(sc as u32, MAPVK_VSC_TO_VK_EX, hkl);
            if vk == 0 {
                continue;
            }
            let mut found = None;
            let mapped = MapVirtualKeyExW(vk, MAPVK_VK_TO_CHAR, hkl) & 0xFFFF;
            if mapped != 0 {
                if let Some(c) = char::from_u32(mapped) {
                    if !c.is_control() && c != ' ' {
                        found = Some(c);
                    }
                }
            }
            if found.is_none() {
                let ks = [0u8; 256];
                let mut buf = [0u16; 8];
                let rc = ToUnicodeEx(vk, sc as u32, &ks, &mut buf, 0x4, hkl);
                if rc != 0 {
                    let n = if rc < 0 { 1 } else { (rc as usize).min(buf.len()) };
                    if let Some(Ok(c)) = char::decode_utf16(buf[..n].iter().copied()).next() {
                        if !c.is_control() && c != ' ' {
                            found = Some(c);
                        }
                    }
                }
            }
            if let Some(c) = found {
                entries.push((sc, c));
            }
        }
    }
    entries
}

fn detect_windows_layouts() -> (Option<WinDetected>, Vec<(bool, MigrationLayout)>) {
    let mut active_det = None;
    let mut customs: Vec<(bool, MigrationLayout)> = Vec::new();
    let mut seen_maps: Vec<Vec<(i64, i64)>> = Vec::new();

    unsafe {
        let active_hkl = GetKeyboardLayout(0);
        let n = GetKeyboardLayoutList(None);
        let mut hkls = vec![HKL::default(); n.max(0) as usize];
        if !hkls.is_empty() {
            let got = GetKeyboardLayoutList(Some(&mut hkls));
            hkls.truncate(got.max(0) as usize);
        }
        if !active_hkl.0.is_null() {
            hkls.retain(|&h| h != active_hkl);
            hkls.insert(0, active_hkl);
        }

        for hkl in hkls {
            if hkl.0.is_null() {
                continue;
            }
            let is_active = hkl == active_hkl;
            let entries = hkl_chars(hkl);
            if entries.len() < 40 {
                continue;
            }
            let sample: String = [0x010_i64, 0x011, 0x012, 0x013, 0x014, 0x015]
                .iter()
                .filter_map(|sc| entries.iter().find(|(s, _)| s == sc).map(|(_, c)| char_label(*c)))
                .collect();
            let iso = entries.iter().any(|(s, c)| *s == 0x056 && *c != '\\');
            let klid = hkl.0 as usize as u64;
            let name = if sample.is_empty() {
                format!("Disposition Windows (0x{:08X})", klid & 0xFFFF_FFFF)
            } else {
                format!("Windows ({sample})")
            };
            let cand = MigrationLayout::from_chars(format!("win-{klid:x}"), name, iso, &entries);

            if let Some(preset) = Layout::ALL.iter().copied().find(|&l| cand.matches_preset(l)) {
                if is_active {
                    active_det = Some(WinDetected::Preset(preset));
                }
                continue;
            }

            let sig: Vec<(i64, i64)> = cand.map.iter().map(|(s, id, _)| (*s, *id)).collect();
            if seen_maps.contains(&sig) {
                continue;
            }
            seen_maps.push(sig);
            if is_active {
                active_det = Some(WinDetected::Custom);
            }
            customs.push((is_active, cand));
        }
    }

    (active_det, customs)
}
