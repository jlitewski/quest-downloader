//! Panels: menu, header, navigation, inspector and status bar.

use crate::app::App;
use crate::desktop::{open_folder, open_url};
use crate::downloader::JobStatus;
use crate::lang::{set_cur_lang, tr};
use crate::model::Page;
use crate::{meta_auth, store};
use eframe::egui;

impl App {
    pub(crate) fn ui_menu(&mut self, ctx: &egui::Context, lang: &str) {
        // Menu
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button(tr(lang, "File"), |ui| {
                    if ui.button(tr(lang, "Refresh library  F5")).clicked() {
                        self.do_refresh();
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "Exit  Alt+F4")).clicked() {
                        std::process::exit(0);
                    }
                });
                ui.menu_button(tr(lang, "View"), |ui| {
                    if ui.button(tr(lang, "Store  Ctrl+1")).clicked() {
                        self.page = Page::Store;
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "Library  Ctrl+2")).clicked() {
                        self.page = Page::Lib;
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "Downloads  Ctrl+3")).clicked() {
                        self.page = Page::Dl;
                        ui.close_menu();
                    }
                });
                ui.menu_button(tr(lang, "Language"), |ui| {
                    for code in ["es", "en"] {
                        let name = if code == "es" { "Español" } else { "English" };
                        let label = if self.lang == code {
                            format!("{name} {}", tr(lang, "(current)"))
                        } else {
                            name.to_string()
                        };
                        if ui.button(label).clicked() {
                            store::set(store::Setting::Lang, code);
                            self.lang = code.to_string();
                            set_cur_lang(code);
                            ui.close_menu();
                        }
                    }
                });
            });
        });
    }

    pub(crate) fn ui_header(&mut self, ctx: &egui::Context, lang: &str) {
        // Header + command bar
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("QD");
                let label = if meta_auth::is_linked() {
                    if self.account.is_empty() {
                        format!("● {}", tr(lang, "Linked"))
                    } else {
                        format!("● {} ({})", tr(lang, "Linked"), self.account)
                    }
                } else {
                    format!("○ {}", tr(lang, "Not linked"))
                };
                ui.label(label);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if meta_auth::is_linked() {
                        if ui.button(tr(lang, "Unlink Meta account")).clicked() {
                            self.do_unlink();
                        }
                    } else {
                        let label = if self.tasks.link.is_busy() {
                            tr(lang, "Linking…")
                        } else {
                            tr(lang, "Link Meta account")
                        };
                        if ui
                            .add_enabled(!self.tasks.link.is_busy(), egui::Button::new(label))
                            .clicked()
                        {
                            self.do_link();
                        }
                    }
                    let _srv = crate::server::status();
                    // Server viewer button temporarily hidden (to be re-enabled later).
                    if false {
                        let srv = _srv;
                        let srv_btn = if srv.running {
                            tr(lang, "Stop")
                        } else {
                            tr(lang, "Start")
                        };
                        let srv_tip = if srv.running {
                            format!(
                                "http://{}:{}  token {}",
                                srv.ip,
                                crate::server::PORT,
                                srv.token
                            )
                        } else {
                            srv.error.clone()
                        };
                        let srv_resp = ui
                            .button(format!("{} {}", tr(lang, "Headset server"), srv_btn))
                            .on_hover_text(srv_tip);
                        if srv_resp.clicked() {
                            crate::server::toggle();
                        }
                    }
                    let mut q = std::mem::take(&mut self.query);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut q)
                            .hint_text(tr(lang, "Search the store…  (Ctrl+F)"))
                            .desired_width(220.0),
                    );
                    self.query = q;
                    if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        self.page = Page::Store;
                        self.do_search();
                    }
                    if self.bypass_500 {
                        let on = ((ui.ctx().input(|i| i.time) * 2.0) as u64).is_multiple_of(2);
                        let label =
                            egui::RichText::new(tr(lang, "Error 500, click here to bypass"))
                                .strong()
                                .color(egui::Color32::WHITE);
                        let btn = egui::Button::new(label).fill(if on {
                            egui::Color32::RED
                        } else {
                            egui::Color32::DARK_RED
                        });
                        if ui.add(btn).clicked() {
                            self.bypass_500 = false;
                            self.do_import_orders();
                        }
                        ui.ctx().request_repaint();
                    }
                });
            });
            ui.horizontal(|ui| {
                if ui
                    .button(format!("⟳ {}", tr(lang, "Refresh")))
                    .on_hover_text(tr(lang, "Sync (F5)"))
                    .clicked()
                {
                    self.do_refresh();
                }
                let sel = self.selected_game();
                if ui
                    .add_enabled(
                        sel.is_some(),
                        egui::Button::new(format!("⬇ {}", tr(lang, "Download"))),
                    )
                    .on_hover_text(tr(lang, "Download the selected game"))
                    .clicked()
                {
                    if let Some(g) = sel {
                        self.open_download_dialog(g);
                    }
                }
                if ui
                    .button(format!("📂 {}", tr(lang, "Folder")))
                    .on_hover_text(tr(lang, "Open downloads folder"))
                    .clicked()
                {
                    std::fs::create_dir_all(store::download_dir()).ok();
                    open_folder(&store::download_dir());
                }
                if ui
                    .add_enabled(
                        self.selected.is_some(),
                        egui::Button::new(format!("🗑 {}", tr(lang, "Delete"))),
                    )
                    .on_hover_text(tr(lang, "Delete from library (Del)"))
                    .clicked()
                {
                    self.confirm_del = true;
                }
            });
        });
    }

    pub(crate) fn ui_nav(&mut self, ctx: &egui::Context, lang: &str, card: egui::Color32) {
        // Side nav
        egui::SidePanel::left("nav")
            .exact_width(196.0)
            .show(ctx, |ui| {
                for (p, label, tip) in [
                    (
                        Page::Lib,
                        format!("📚 {}", tr(lang, "Library")),
                        tr(lang, "Your games (Ctrl+2)"),
                    ),
                    (
                        Page::Store,
                        format!("🏬 {}", tr(lang, "Store")),
                        tr(lang, "Search the Store (Ctrl+1)"),
                    ),
                    (
                        Page::Dl,
                        format!("⬇ {}", tr(lang, "Downloads")),
                        tr(lang, "Downloads in progress (Ctrl+3)"),
                    ),
                ] {
                    let mut text = label.to_string();
                    if p == Page::Dl {
                        let n = self
                            .dm
                            .snapshot()
                            .iter()
                            .filter(|j| {
                                matches!(
                                    j.status,
                                    JobStatus::Queued | JobStatus::Downloading | JobStatus::Paused
                                )
                            })
                            .count();
                        if n > 0 {
                            text = format!("⬇ {} ({n})", tr(lang, "Downloads"));
                        }
                    }
                    let mut btn = egui::Button::new(text).min_size(egui::vec2(180.0, 34.0));
                    if self.page == p {
                        btn = btn.fill(card);
                    }
                    if ui.add(btn).on_hover_text(tip).clicked() {
                        self.page = p;
                    }
                }
                ui.add_space(12.0);
                ui.label(
                    egui::RichText::new(tr(lang, "ACCOUNT"))
                        .small()
                        .color(egui::Color32::GRAY),
                );
                ui.label(if self.account.is_empty() {
                    if meta_auth::is_linked() {
                        format!("● {}", tr(lang, "Linked"))
                    } else {
                        format!("○ {}", tr(lang, "Not linked"))
                    }
                } else {
                    format!("● {}", self.account)
                });
                let n = self.lib_owned;
                ui.label(
                    egui::RichText::new(format!(
                        "{n} {} {} {}",
                        tr(lang, "of"),
                        self.lib_total,
                        tr(lang, "linked")
                    ))
                    .small(),
                );
            });
    }

    pub(crate) fn ui_inspector(&mut self, ctx: &egui::Context, lang: &str) {
        // Inspector
        egui::SidePanel::right("insp")
            .exact_width(248.0)
            .show(ctx, |ui| {
                ui.heading(tr(lang, "Details"));
                if let Some(g) = self.selected_game() {
                    ui.label(egui::RichText::new(&g.name).strong());
                    egui::Grid::new("insp-grid").num_columns(2).show(ui, |ui| {
                        for (k, v) in [
                            (
                                tr(lang, "Status"),
                                if g.owned {
                                    tr(lang, "Linked to your account")
                                } else {
                                    tr(lang, "Not linked")
                                },
                            ),
                            (
                                tr(lang, "Price"),
                                if g.price.is_empty() {
                                    "?".to_string()
                                } else {
                                    g.price.clone()
                                },
                            ),
                            (
                                tr(lang, "Size"),
                                if g.size.is_empty() {
                                    "?".to_string()
                                } else {
                                    g.size.clone()
                                },
                            ),
                            (
                                tr(lang, "Publisher"),
                                if g.publisher.is_empty() {
                                    "?".to_string()
                                } else {
                                    g.publisher.clone()
                                },
                            ),
                            (
                                tr(lang, "Package"),
                                if g.package.is_empty() {
                                    "?".to_string()
                                } else {
                                    g.package.clone()
                                },
                            ),
                        ] {
                            ui.label(k);
                            ui.label(v);
                            ui.end_row();
                        }
                    });
                    if ui.button(format!("⬇ {}", tr(lang, "Download"))).clicked() {
                        self.open_download_dialog(g);
                    }
                    if ui.button(tr(lang, "Open in Store")).clicked() {
                        open_url(
                            &self
                                .selected_game()
                                .map(|x| x.store_url)
                                .unwrap_or_default(),
                        );
                    }
                } else {
                    ui.label(tr(lang, "Select a game"));
                }
            });
    }

    pub(crate) fn ui_status(&mut self, ctx: &egui::Context, lang: &str) {
        // Status bar
        egui::TopBottomPanel::bottom("status").show(ctx, |ui| {
            ui.horizontal(|ui| {
                let snap = self.dm.snapshot();
                let act: Vec<_> = snap
                    .iter()
                    .filter(|j| {
                        matches!(
                            j.status,
                            JobStatus::Queued | JobStatus::Downloading | JobStatus::Paused
                        )
                    })
                    .collect();
                if act.is_empty() {
                    if !self.status.is_empty() {
                        ui.label(egui::RichText::new(&self.status).strong());
                    } else {
                        let n = self.lib_owned;
                        ui.label(format!(
                            "{} · {} {} ({} {}) · {} {}",
                            tr(lang, "Ready"),
                            self.lib_total,
                            tr(lang, "games"),
                            n,
                            tr(lang, "linked"),
                            self.ncols,
                            tr(lang, "cols")
                        ));
                    }
                } else {
                    let done: u64 = act.iter().map(|j| j.done).sum();
                    let tot: u64 = act.iter().map(|j| j.total).sum();
                    if tot > 0 {
                        ui.label(format!(
                            "⬇ {} · {:.0} %",
                            act[0].name,
                            done as f64 / tot as f64 * 100.0
                        ));
                    } else {
                        ui.label(format!("⬇ {} {}", act.len(), tr(lang, "in progress…")));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.available_width() > 280.0 {
                        ui.label(tr(lang, "F5 refresh · Del delete · F1 help"));
                    }
                });
            });
        });
    }
}
