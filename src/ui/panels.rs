//! Paneles: menú, cabecera, navegación, inspector y barra de estado.

use crate::app::App;
use crate::desktop::{open_folder, open_url};
use crate::downloader::JobStatus;
use crate::lang::{set_cur_lang, tr};
use crate::model::Page;
use crate::{meta_auth, store};
use eframe::egui;

impl App {
    pub(crate) fn ui_menu(&mut self, ctx: &egui::Context, lang: &str) {
        // Menú
        egui::TopBottomPanel::top("menu").show(ctx, |ui| {
            egui::menu::bar(ui, |ui| {
                ui.menu_button(tr(lang, "Archivo"), |ui| {
                    if ui.button(tr(lang, "Actualizar biblioteca  F5")).clicked() {
                        self.do_sync();
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "Salir  Alt+F4")).clicked() {
                        std::process::exit(0);
                    }
                });
                ui.menu_button(tr(lang, "Ver"), |ui| {
                    if ui.button(tr(lang, "Tienda  Ctrl+1")).clicked() {
                        self.page = Page::Store;
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "Biblioteca  Ctrl+2")).clicked() {
                        self.page = Page::Lib;
                        ui.close_menu();
                    }
                    if ui.button(tr(lang, "Descargas  Ctrl+3")).clicked() {
                        self.page = Page::Dl;
                        ui.close_menu();
                    }
                });
                ui.menu_button(tr(lang, "Idioma"), |ui| {
                    for code in ["es", "en"] {
                        let name = if code == "es" { "Español" } else { "English" };
                        let label = if self.lang == code {
                            format!("{name} {}", tr(lang, "(actual)"))
                        } else {
                            name.to_string()
                        };
                        if ui.button(label).clicked() {
                            store::set_setting("lang", code);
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
        // Cabecera + command bar
        egui::TopBottomPanel::top("header").show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.heading("QD");
                let label = if meta_auth::is_linked() {
                    if self.account.is_empty() {
                        format!("● {}", tr(lang, "Vinculado"))
                    } else {
                        format!("● {} ({})", tr(lang, "Vinculada"), self.account)
                    }
                } else {
                    format!("○ {}", tr(lang, "Sin vincular"))
                };
                ui.label(label);
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if meta_auth::is_linked() {
                        if ui.button(tr(lang, "Desvincular cuenta Meta")).clicked() {
                            self.do_unlink();
                        }
                    } else {
                        let label = if self.linking {
                            tr(lang, "Vinculando…")
                        } else {
                            tr(lang, "Vincular cuenta Meta")
                        };
                        if ui
                            .add_enabled(!self.linking, egui::Button::new(label))
                            .clicked()
                        {
                            self.do_link();
                        }
                    }
                    let _srv = crate::server::status();
                    // Botón Servidor visor oculto temporalmente (se reactiva más adelante).
                    if false {
                        let srv = _srv;
                        let srv_btn = if srv.running {
                            tr(lang, "Detener")
                        } else {
                            tr(lang, "Iniciar")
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
                            .button(format!("{} {}", tr(lang, "Servidor visor"), srv_btn))
                            .on_hover_text(srv_tip);
                        if srv_resp.clicked() {
                            crate::server::toggle();
                        }
                    }
                    let mut q = std::mem::take(&mut self.query);
                    let r = ui.add(
                        egui::TextEdit::singleline(&mut q)
                            .hint_text(tr(lang, "Buscar en la tienda…  (Ctrl+F)"))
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
                            egui::RichText::new(tr(lang, "Error 500, pulsa aquí para bypass"))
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
                    .button(format!("⟳ {}", tr(lang, "Actualizar")))
                    .on_hover_text(tr(lang, "Sincronizar (F5)"))
                    .clicked()
                {
                    self.do_sync();
                }
                let sel = self.selected_game();
                if ui
                    .add_enabled(
                        sel.is_some(),
                        egui::Button::new(format!("⬇ {}", tr(lang, "Descargar"))),
                    )
                    .on_hover_text(tr(lang, "Descargar el juego seleccionado"))
                    .clicked()
                {
                    if let Some(g) = sel {
                        self.open_download_dialog(g);
                    }
                }
                if ui
                    .button(format!("📂 {}", tr(lang, "Carpeta")))
                    .on_hover_text(tr(lang, "Abrir carpeta de descargas"))
                    .clicked()
                {
                    std::fs::create_dir_all(store::download_dir()).ok();
                    open_folder(&store::download_dir());
                }
                if ui
                    .add_enabled(
                        self.selected.is_some(),
                        egui::Button::new(format!("🗑 {}", tr(lang, "Eliminar"))),
                    )
                    .on_hover_text(tr(lang, "Eliminar de la Biblioteca (Supr)"))
                    .clicked()
                {
                    self.confirm_del = true;
                }
            });
        });
    }

    pub(crate) fn ui_nav(&mut self, ctx: &egui::Context, lang: &str, card: egui::Color32) {
        // Nav lateral
        egui::SidePanel::left("nav")
            .exact_width(196.0)
            .show(ctx, |ui| {
                for (p, label, tip) in [
                    (
                        Page::Lib,
                        format!("📚 {}", tr(lang, "Biblioteca")),
                        tr(lang, "Tus juegos (Ctrl+2)"),
                    ),
                    (
                        Page::Store,
                        format!("🏬 {}", tr(lang, "Tienda")),
                        tr(lang, "Buscar en la Store (Ctrl+1)"),
                    ),
                    (
                        Page::Dl,
                        format!("⬇ {}", tr(lang, "Descargas")),
                        tr(lang, "Descargas en curso (Ctrl+3)"),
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
                            text = format!("⬇ {} ({n})", tr(lang, "Descargas"));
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
                    egui::RichText::new(tr(lang, "CUENTA"))
                        .small()
                        .color(egui::Color32::GRAY),
                );
                ui.label(if self.account.is_empty() {
                    if meta_auth::is_linked() {
                        format!("● {}", tr(lang, "Vinculado"))
                    } else {
                        format!("○ {}", tr(lang, "Sin vincular"))
                    }
                } else {
                    format!("● {}", self.account)
                });
                let n = self.lib_owned;
                ui.label(
                    egui::RichText::new(format!(
                        "{n} {} {} {}",
                        tr(lang, "de"),
                        self.lib_total,
                        tr(lang, "vinculados")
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
                ui.heading(tr(lang, "Detalles"));
                if let Some(g) = self.selected_game() {
                    ui.label(egui::RichText::new(&g.name).strong());
                    egui::Grid::new("insp-grid").num_columns(2).show(ui, |ui| {
                        for (k, v) in [
                            (
                                tr(lang, "Estado"),
                                if g.owned {
                                    tr(lang, "Vinculado a tu cuenta")
                                } else {
                                    tr(lang, "No vinculado")
                                },
                            ),
                            (
                                tr(lang, "Precio"),
                                if g.price.is_empty() {
                                    "?".to_string()
                                } else {
                                    g.price.clone()
                                },
                            ),
                            (
                                tr(lang, "Tamaño"),
                                if g.size.is_empty() {
                                    "?".to_string()
                                } else {
                                    g.size.clone()
                                },
                            ),
                            (
                                tr(lang, "Editor"),
                                if g.publisher.is_empty() {
                                    "?".to_string()
                                } else {
                                    g.publisher.clone()
                                },
                            ),
                            (
                                tr(lang, "Paquete"),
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
                    if ui.button(format!("⬇ {}", tr(lang, "Descargar"))).clicked() {
                        self.open_download_dialog(g);
                    }
                    if ui.button(tr(lang, "Abrir en la Store")).clicked() {
                        open_url(
                            &self
                                .selected_game()
                                .map(|x| x.store_url)
                                .unwrap_or_default(),
                        );
                    }
                } else {
                    ui.label(tr(lang, "Selecciona un juego"));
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
                            tr(lang, "Listo"),
                            self.lib_total,
                            tr(lang, "juegos"),
                            n,
                            tr(lang, "vinculados"),
                            self.ncols,
                            tr(lang, "col")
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
                        ui.label(format!("⬇ {} {}", act.len(), tr(lang, "en curso…")));
                    }
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.available_width() > 280.0 {
                        ui.label(tr(lang, "F5 actualizar · Supr eliminar · F1 ayuda"));
                    }
                });
            });
        });
    }
}
