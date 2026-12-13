//! Modal dialogs: deletion, import and download.

use crate::app::App;
use crate::lang::{lang_kind, tr};
use crate::model::{mb, AsyncMsg};
use crate::{meta_auth, oculusdb, store};
use eframe::egui;

impl App {
    pub(crate) fn ui_modals(&mut self, ctx: &egui::Context, lang: &str) {
        // Modals
        if self.confirm_del_all {
            let n = self.lib_total;
            egui::Window::new(tr(lang, "Clear library"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(
                        tr(lang, "Clear the library ({n} cards)?").replace("{n}", &n.to_string()),
                    );
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "Clear library")).clicked() {
                            store::library_clear();
                            self.selected = None;
                            self.refresh_library();
                            self.confirm_del_all = false;
                        }
                        if ui.button(tr(lang, "Cancel")).clicked() {
                            self.confirm_del_all = false;
                        }
                    });
                });
        }
        if self.confirm_del {
            let id = self.selected.clone().unwrap_or_default();
            let name = self
                .library
                .iter()
                .find(|g| g.id == id)
                .map(|g| g.name.clone())
                .unwrap_or_default();
            egui::Window::new(tr(lang, "Delete"))
                .collapsible(false)
                .resizable(false)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(tr(lang, "Remove «{n}» from the library?").replace("{n}", &name));
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "Delete")).clicked() {
                            store::library_remove(&id);
                            self.selected = None;
                            self.refresh_library();
                            self.confirm_del = false;
                        }
                        if ui.button(tr(lang, "Cancel")).clicked() {
                            self.confirm_del = false;
                        }
                    });
                });
        }
        if self.import_open {
            egui::Window::new(tr(lang, "Import my games"))
                .collapsible(false)
                .resizable(true)
                .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                .show(ctx, |ui| {
                    ui.label(tr(lang, "Paste your games (one per line):"));
                    ui.text_edit_multiline(&mut self.import_text);
                    ui.horizontal(|ui| {
                        if ui.button(tr(lang, "Import")).clicked() {
                            let names: Vec<String> = self
                                .import_text
                                .lines()
                                .map(|l| l.trim().to_string())
                                .filter(|l| !l.is_empty())
                                .collect();
                            self.import_open = false;
                            let tx = self.tx.clone();
                            std::thread::spawn(move || {
                                for name in names {
                                    if let Ok(list) = oculusdb::search_store(&name, 5) {
                                        let pick = list
                                            .iter()
                                            .find(|r| r.name.to_lowercase() == name.to_lowercase())
                                            .or_else(|| list.first());
                                        if let Some(p) = pick {
                                            let g = store::Game {
                                                id: p.id.clone(),
                                                name: p.name.clone(),
                                                package: p.package.clone(),
                                                price: p.price.clone(),
                                                price_cents: p.price_cents,
                                                price_currency: p.price_currency.clone(),
                                                size: p.size.clone(),
                                                size_bytes: p.size_bytes,
                                                publisher: p.publisher.clone(),
                                                store_url: p.store_url.clone(),
                                                platform: p.platform.clone(),
                                                genres: p.genres.clone(),
                                                image_url: p.image_url.clone(),
                                                art_url: String::new(),
                                                xbuy: None,
                                                owned: false,
                                                verified_at: 0,
                                            };
                                            store::library_add(&g);
                                        }
                                    }
                                }
                                tx.send(AsyncMsg::Search(vec![])).ok();
                            });
                        }
                        if ui.button(tr(lang, "Cancel")).clicked() {
                            self.import_open = false;
                        }
                    });
                });
        }
        if self.plan_dlg.is_some() {
            let mut go: Option<Vec<meta_auth::PlanFile>> = None;
            let mut close = false;
            if let Some(d) = self.plan_dlg.as_mut() {
                let title = format!("{} {}", tr(lang, "Download"), d.app.name);
                egui::Window::new(title)
                    .collapsible(false)
                    .resizable(false)
                    .min_width(620.0)
                    .max_width(620.0)
                    .anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0])
                    .show(ctx, |ui| {
                        let base_total: u64 = d.base.iter().map(|f| f.size).sum();
                        let apk = d
                            .base
                            .iter()
                            .find(|f| f.name.ends_with(".apk"))
                            .map(|f| f.name.clone())
                            .unwrap_or_else(|| "base.apk".into());
                        let n_data = d.base.len().saturating_sub(1);
                        ui.label(egui::RichText::new(tr(lang, "Base content")).strong());
                        ui.label(format!(
                            "{} + {} {} — {} ({})",
                            apk,
                            n_data,
                            tr(lang, "data files"),
                            mb(base_total),
                            tr(lang, "always included")
                        ));
                        ui.add_space(4.0);
                        egui::ScrollArea::vertical()
                            .max_height(380.0)
                            .show(ui, |ui| {
                                if d.langs.is_empty() {
                                    ui.label(tr(lang, "No optional data."));
                                } else {
                                    ui.add_space(4.0);
                                    ui.label(
                                        egui::RichText::new(tr(lang, "Languages (optional)"))
                                            .strong(),
                                    );
                                    egui::Grid::new("langrows")
                                        .num_columns(3)
                                        .striped(true)
                                        .spacing([8.0, 2.0])
                                        .show(ui, |ui| {
                                            for (sel, pack, files) in d.langs.iter_mut() {
                                                let total: u64 = files.iter().map(|f| f.size).sum();
                                                let mut kinds: Vec<String> = files
                                                    .iter()
                                                    .map(|f| tr(lang, lang_kind(&f.name)))
                                                    .collect();
                                                kinds.sort();
                                                kinds.dedup();
                                                let title = format!(
                                                    "{} — {} ({} {})",
                                                    tr(lang, pack),
                                                    kinds.join(" + "),
                                                    files.len(),
                                                    tr(lang, "files")
                                                );
                                                let tip = if files.len() <= 12 {
                                                    files
                                                        .iter()
                                                        .map(|f| f.name.clone())
                                                        .collect::<Vec<_>>()
                                                        .join("\n")
                                                } else {
                                                    format!(
                                                        "{}…\n(+{} {})",
                                                        files
                                                            .iter()
                                                            .take(12)
                                                            .map(|f| f.name.clone())
                                                            .collect::<Vec<_>>()
                                                            .join("\n"),
                                                        files.len() - 12,
                                                        tr(lang, "more")
                                                    )
                                                };
                                                ui.checkbox(sel, "");
                                                ui.add_sized(
                                                    egui::vec2(360.0, 0.0),
                                                    egui::Label::new(egui::RichText::new(title))
                                                        .truncate(),
                                                )
                                                .on_hover_text(tip);
                                                ui.with_layout(
                                                    egui::Layout::right_to_left(
                                                        egui::Align::Center,
                                                    ),
                                                    |ui| {
                                                        ui.label(mb(total));
                                                    },
                                                );
                                                ui.end_row();
                                            }
                                        });
                                }
                            });
                        let sel_total: u64 = d
                            .langs
                            .iter()
                            .filter(|(s, _, _)| *s)
                            .flat_map(|(_, _, fs)| fs)
                            .map(|f| f.size)
                            .sum();
                        ui.add_space(6.0);
                        ui.horizontal(|ui| {
                            ui.label(format!(
                                "{}: {}",
                                tr(lang, "Total"),
                                mb(base_total + sel_total)
                            ));
                            ui.with_layout(
                                egui::Layout::right_to_left(egui::Align::Center),
                                |ui| {
                                    if ui.button(tr(lang, "Cancel")).clicked() {
                                        close = true;
                                    }
                                    if ui.button(tr(lang, "Download")).clicked() {
                                        go = Some(
                                            d.langs
                                                .iter()
                                                .filter(|(s, _, _)| *s)
                                                .flat_map(|(_, _, fs)| fs.clone())
                                                .collect(),
                                        );
                                        close = true;
                                    }
                                },
                            );
                        });
                    });
            }
            if let Some(sel) = go {
                let app = self.plan_dlg.as_ref().map(|d| d.app.clone());
                self.plan_dlg = None;
                if let Some(app) = app {
                    self.start_download(&app, sel);
                }
            } else if close {
                self.plan_dlg = None;
            }
        }
    }
}
