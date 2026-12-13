//! Pages: library, store and downloads.

use super::{card_hit_rects, cover_uv};
use crate::app::App;
use crate::desktop::{open_folder, open_url};
use crate::downloader::{DownloadManager, JobStatus};
use crate::lang::tr;
use crate::model::{game_platform, has_apk, mb, Page};
use crate::store;
use eframe::egui;

impl App {
    pub(crate) fn ui_library(
        &mut self,
        ui: &mut egui::Ui,
        txt: egui::Color32,
        card: egui::Color32,
        border: egui::Color32,
        accent: egui::Color32,
    ) {
        let lang = self.lang.clone();
        ui.horizontal(|ui| {
            ui.label("🔍");
            ui.add(
                egui::TextEdit::singleline(&mut self.filter)
                    .hint_text(tr(&lang, "Search library…"))
                    .desired_width(220.0),
            );
            if ui.button(tr(&lang, "Refresh library")).clicked() {
                self.do_refresh();
            }
            if ui.button(tr(&lang, "Delete card")).clicked() {
                self.confirm_del = true;
            }
            if ui.button(tr(&lang, "Clear library")).clicked() {
                self.confirm_del_all = true;
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                let n = self.lib_owned;
                ui.label(format!(
                    "{n} {} {} {}",
                    tr(&lang, "of"),
                    self.lib_total,
                    tr(&lang, "linked")
                ));
            });
        });
        let q = self.filter.to_lowercase();
        let mut libs: Vec<store::Game> = self
            .library
            .iter()
            .filter(|g| g.name.to_lowercase().contains(&q) && game_platform(g) != "rift")
            .cloned()
            .collect();
        libs.sort_by_key(|a| a.name.to_lowercase());
        self.hits.clear();
        // Dynamic columns (2-5): at full size 5 fit
        let ncols = ((ui.available_width() / 160.0).round() as usize).clamp(2, 5);
        self.ncols = ncols;
        let cw = ((ui.available_width() - 48.0) / ncols as f32)
            .floor()
            .clamp(60.0, 280.0);
        let tw = (cw - 80.0).max(60.0);
        egui::ScrollArea::vertical().show(ui, |ui| {
            ui.vertical_centered(|ui| {
                egui::Grid::new("lib-grid")
                    .num_columns(ncols)
                    .spacing([8.0, 8.0])
                    .show(ui, |ui| {
                        for (i, g) in libs.iter().enumerate() {
                            let is_sel = self.selected.as_ref() == Some(&g.id);
                            let dl_tex = self.dl_tex.clone();
                            let web_tex = self.web_tex.clone();
                            let apk_done = has_apk(g);
                            let frac = self.card_frac(&g.id);
                            let frame = egui::Frame::new()
                                .fill(card)
                                .corner_radius(10u8)
                                .stroke(egui::Stroke::new(
                                    2.0_f32,
                                    if is_sel { accent } else { border },
                                ))
                                .inner_margin(0.0);
                            let fr = frame.show(ui, |ui| {
                                ui.set_min_size(egui::vec2(cw, cw));
                                ui.set_max_size(egui::vec2(cw, cw));
                                // Full-bleed 240x240 cover (center crop, no distortion).
                                // The card is the image: title, status and icons are overlaid.
                                let r = if let Some(c) = self.covers.get(&g.id) {
                                    ui.add(
                                        egui::Image::new(&c.tex)
                                            .uv(cover_uv(c.w, c.h))
                                            .corner_radius(10u8)
                                            .fit_to_exact_size(egui::vec2(cw, cw)),
                                    )
                                    .rect
                                } else {
                                    let (rr, _) = ui.allocate_exact_size(
                                        egui::vec2(cw, cw),
                                        egui::Sense::hover(),
                                    );
                                    ui.painter().rect_filled(
                                        rr,
                                        10.0,
                                        egui::Color32::from_rgb(0x1e, 0x1e, 0x1e),
                                    );
                                    let mut ph =
                                        ui.new_child(egui::UiBuilder::new().max_rect(rr).layout(
                                            egui::Layout::centered_and_justified(
                                                egui::Direction::TopDown,
                                            ),
                                        ));
                                    ph.label(egui::RichText::new("🎮").size(44.0));
                                    rr
                                };
                                let (st, st_col) = if g.owned {
                                    (
                                        tr(&lang, "Linked"),
                                        egui::Color32::from_rgb(0x7f, 0xd6, 0x7f),
                                    )
                                } else if g.verified_at > 0 {
                                    (
                                        tr(&lang, "Not linked"),
                                        egui::Color32::from_rgb(0xc9, 0x6a, 0x5a),
                                    )
                                } else {
                                    (tr(&lang, "Unchecked"), egui::Color32::GRAY)
                                };
                                let st_txt = format!(
                                    "{st}{}{}",
                                    if apk_done {
                                        format!(" · {}", tr(&lang, "Downloaded"))
                                    } else {
                                        String::new()
                                    },
                                    if g.size.is_empty() {
                                        String::new()
                                    } else {
                                        format!(" · {}", g.size)
                                    },
                                );
                                // PCVR label at the top right.
                                if g.platform == "rift" {
                                    let gal = ui.painter().layout_no_wrap(
                                        "PCVR".to_string(),
                                        egui::FontId::proportional(13.0),
                                        egui::Color32::WHITE,
                                    );
                                    let bg = egui::Rect::from_min_size(
                                        egui::pos2(
                                            r.max.x - 8.0 - gal.size().x - 12.0,
                                            r.min.y + 8.0,
                                        ),
                                        egui::vec2(gal.size().x + 12.0, gal.size().y + 6.0),
                                    );
                                    ui.painter().rect_filled(
                                        bg,
                                        5.0,
                                        egui::Color32::from_rgb(0x1f, 0x9d, 0x4d),
                                    );
                                    ui.painter().galley(
                                        egui::pos2(bg.min.x + 6.0, bg.min.y + 3.0),
                                        gal,
                                        egui::Color32::WHITE,
                                    );
                                }
                                // Bottom bar over the image: title + status | icons
                                let bar_h = 52.0;
                                let bar = egui::Rect::from_min_size(
                                    egui::pos2(r.min.x, r.max.y - bar_h),
                                    egui::vec2(r.width(), bar_h),
                                );
                                ui.painter().rect_filled(
                                    bar,
                                    egui::CornerRadius {
                                        nw: 0,
                                        ne: 0,
                                        sw: 10,
                                        se: 10,
                                    },
                                    egui::Color32::from_black_alpha(165),
                                );
                                let mut bar_ui = ui.new_child(
                                    egui::UiBuilder::new()
                                        .max_rect(bar.shrink(6.0))
                                        .layout(egui::Layout::left_to_right(egui::Align::Min)),
                                );
                                bar_ui.vertical(|ui| {
                                    ui.set_min_size(egui::vec2(tw, 0.0));
                                    ui.set_max_size(egui::vec2(tw, 40.0));
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(&g.name)
                                                .strong()
                                                .size(13.0)
                                                .color(egui::Color32::WHITE),
                                        )
                                        .truncate()
                                        .selectable(false),
                                    );
                                    ui.add(
                                        egui::Label::new(
                                            egui::RichText::new(st_txt).small().color(st_col),
                                        )
                                        .selectable(false),
                                    );
                                });
                                // Icons: drawing only (the click is resolved by hand in update)
                                let uv_full = egui::Rect::from_min_max(
                                    egui::pos2(0.0, 0.0),
                                    egui::pos2(1.0, 1.0),
                                );
                                let (web_ir, dl_ir) = card_hit_rects(r);
                                for (tex, ir) in
                                    [(web_tex.as_ref(), web_ir), (dl_tex.as_ref(), dl_ir)]
                                {
                                    if let Some(t) = tex {
                                        ui.painter().circle_filled(
                                            ir.center(),
                                            ir.height() / 2.0,
                                            egui::Color32::from_black_alpha(110),
                                        );
                                        ui.painter().image(
                                            t.id(),
                                            ir.shrink(5.0),
                                            uv_full,
                                            egui::Color32::WHITE,
                                        );
                                    }
                                }
                                // Progress: thin line at the bottom of the card
                                if let Some(f) = frac {
                                    let pw = r.width() * f.clamp(0.0, 1.0);
                                    ui.painter().rect_filled(
                                        egui::Rect::from_min_size(
                                            egui::pos2(r.min.x, r.max.y - 4.0),
                                            egui::vec2(pw, 4.0),
                                        ),
                                        4u8,
                                        accent,
                                    );
                                }
                                (web_ir, dl_ir)
                            });
                            let resp = fr.response;
                            self.hits
                                .push((g.id.clone(), resp.rect, fr.inner.0, fr.inner.1));
                            let _ = txt;
                            if i % ncols == ncols - 1 {
                                ui.end_row();
                            }
                        }
                    });
            });
        });
    }

    pub(crate) fn card_frac(&self, app_id: &str) -> Option<f32> {
        let jids = self.game_jobs.get(app_id)?;
        let snap = self.dm.snapshot();
        let jobs: Vec<_> = snap.iter().filter(|j| jids.contains(&j.id)).collect();
        if jobs.is_empty() {
            return None;
        }
        let tot: u64 = jobs.iter().map(|j| j.total).sum();
        if tot == 0 {
            return Some(0.0);
        }
        let done: u64 = jobs.iter().map(|j| j.done).sum();
        Some((done as f32 / tot as f32).clamp(0.0, 1.0))
    }

    pub(crate) fn ui_store(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang.clone();
        ui.horizontal(|ui| {
            let r = ui.add(
                egui::TextEdit::singleline(&mut self.query)
                    .hint_text(tr(&lang, "Search Meta Quest Store games…"))
                    .desired_width(400.0),
            );
            if ui.button(tr(&lang, "Search")).clicked()
                || (r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)))
            {
                self.do_search();
            }
            if self.tasks.search.is_busy() {
                ui.spinner();
            }
        });
        let results = std::mem::take(&mut self.results);
        let mut action: Option<(usize, bool)> = None; // (idx, download?)
        let owned: std::collections::HashSet<&str> = self
            .library
            .iter()
            .filter(|g| g.owned)
            .map(|g| g.id.as_str())
            .collect();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for (i, app) in results.iter().enumerate() {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.horizontal(|ui| {
                            ui.label(egui::RichText::new(&app.name).strong());
                            let (plat, col) = match app.platform.as_str() {
                                "rift" => ("Rift PC", egui::Color32::from_rgb(255, 170, 60)),
                                "quest" => ("Meta Quest", egui::Color32::from_rgb(120, 220, 120)),
                                _ => ("", egui::Color32::GRAY),
                            };
                            if !plat.is_empty() {
                                ui.label(egui::RichText::new(plat).small().color(col).strong());
                            }
                        });
                        if app.owned || owned.contains(app.id.as_str()) {
                            ui.label(
                                egui::RichText::new(tr(&lang, "Purchased"))
                                    .small()
                                    .color(egui::Color32::from_rgb(120, 220, 120))
                                    .strong(),
                            );
                        } else {
                            ui.label(
                                egui::RichText::new(format!(
                                    "{} · {} · {}",
                                    app.price, app.size, app.publisher
                                ))
                                .small(),
                            );
                        }
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr(&lang, "Open in Store")).clicked() {
                            open_url(&app.store_url);
                        }
                        let is_owned = app.owned || owned.contains(app.id.as_str());
                        if ui
                            .add_enabled(is_owned, egui::Button::new(tr(&lang, "Download")))
                            .on_disabled_hover_text(tr(
                                &lang,
                                "Add it to your Meta account (Open in Store) to download it.",
                            ))
                            .clicked()
                        {
                            action = Some((i, true));
                        }
                        if ui
                            .button(tr(&lang, "Add to library"))
                            .on_hover_text(tr(
                                &lang,
                                "Only saved in QD. To download, the game must be in your Meta account.",
                            ))
                            .clicked()
                        {
                            action = Some((i, false));
                        }
                    });
                });
                ui.separator();
            }
        });
        if let Some((i, dl)) = action {
            if let Some(app) = results.into_iter().nth(i) {
                let g = store::Game {
                    id: app.id.clone(),
                    name: app.name.clone(),
                    package: app.package.clone(),
                    price: app.price.clone(),
                    price_cents: app.price_cents,
                    price_currency: app.price_currency.clone(),
                    size: app.size.clone(),
                    size_bytes: app.size_bytes,
                    publisher: app.publisher.clone(),
                    store_url: app.store_url.clone(),
                    platform: app.platform.clone(),
                    genres: app.genres.clone(),
                    image_url: app.image_url.clone(),
                    art_url: String::new(),
                    xbuy: None,
                    owned: false,
                    verified_at: 0,
                };
                store::library_add(&g);
                self.refresh_library();
                self.ensure_covers(false);
                if dl {
                    self.page = Page::Dl;
                    self.open_download_dialog(g);
                } else {
                    self.page = Page::Lib;
                }
            }
        } else {
            self.results = results;
        }
    }

    pub(crate) fn ui_downloads(&mut self, ui: &mut egui::Ui) {
        let lang = self.lang.clone();
        ui.horizontal(|ui| {
            if ui.button(tr(&lang, "Open folder")).clicked() {
                std::fs::create_dir_all(store::download_dir()).ok();
                open_folder(&store::download_dir());
            }
        });
        let snap = self.dm.snapshot();
        egui::ScrollArea::vertical().show(ui, |ui| {
            for j in &snap {
                ui.horizontal(|ui| {
                    ui.vertical(|ui| {
                        ui.label(egui::RichText::new(&j.name).strong());
                        let frac = if j.total > 0 {
                            j.done as f32 / j.total as f32
                        } else {
                            0.0
                        };
                        ui.add(
                            egui::ProgressBar::new(frac.clamp(0.0, 1.0))
                                .desired_width(420.0)
                                .text(format!(
                                    "{:.1}% · {} / {}",
                                    frac * 100.0,
                                    mb(j.done),
                                    mb(j.total)
                                )),
                        );
                        ui.label(
                            egui::RichText::new(if j.status == JobStatus::Error {
                                format!("{}: {}", j.status.label(), j.error)
                            } else {
                                j.status.label().to_string()
                            })
                            .small(),
                        );
                        ui.label(
                            egui::RichText::new(j.dest.display().to_string())
                                .small()
                                .color(egui::Color32::GRAY),
                        );
                    });
                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.button(tr(&lang, "Cancel")).clicked() {
                            self.dm.cancel(&j.id);
                        }
                        match j.status {
                            JobStatus::Downloading | JobStatus::Queued => {
                                if ui.button(tr(&lang, "Pause")).clicked() {
                                    self.dm.pause(&j.id);
                                }
                            }
                            JobStatus::Paused | JobStatus::Error if j.resumable => {
                                if ui.button(tr(&lang, "Resume")).clicked() {
                                    self.dl_reported.remove(&j.id);
                                    DownloadManager::resume_with(&self.dm, &j.id);
                                }
                            }
                            JobStatus::Paused => {
                                ui.label(
                                    egui::RichText::new(tr(&lang, "Link expired"))
                                        .small()
                                        .color(egui::Color32::GRAY),
                                );
                            }
                            _ => {}
                        }
                    });
                });
                ui.separator();
            }
            if snap.is_empty() {
                ui.label(tr(&lang, "No downloads yet. Download from a game card."));
            }
        });
    }
}
