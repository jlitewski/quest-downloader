//! Bucle de actualización de egui y atajos globales.

use super::Palette;
use crate::app::App;
use crate::desktop::{open_folder, open_url};
use crate::model::{game_dir, has_apk, Page};
use crate::store;
use eframe::egui;

impl eframe::App for App {
    fn update(&mut self, ctx: &egui::Context, _frame: &mut eframe::Frame) {
        self.poll(ctx);
        if !self.plat_checked {
            self.plat_checked = true;
            self.verify_platforms();
        }
        if self.syncing {
            // Progreso en vivo durante sync/import.
            ctx.request_repaint();
        }
        let lang = self.lang.clone();
        self.handle_hits(ctx);
        let palette = Palette::dark();
        self.handle_shortcuts(ctx);

        self.ui_menu(ctx, &lang);
        self.ui_header(ctx, &lang);
        self.ui_nav(ctx, &lang, palette.card);
        self.ui_inspector(ctx, &lang);
        self.ui_status(ctx, &lang);

        egui::CentralPanel::default().show(ctx, |ui| match self.page {
            Page::Lib => {
                self.ui_library(ui, palette.txt, palette.card, palette.border, palette.accent)
            }
            Page::Store => self.ui_store(ui),
            Page::Dl => self.ui_downloads(ui),
        });

        self.ui_modals(ctx, &lang);
    }
}

impl App {
    pub(crate) fn handle_hits(&mut self, ctx: &egui::Context) {
        let (down, hpos) =
            ctx.input(|i| (i.pointer.primary_down(), i.pointer.hover_pos()));
        if self.page == Page::Lib {
            if down && !self.press_down {
                self.press_id = hpos.and_then(|p| {
                    self.hits
                        .iter()
                        .rfind(|(_, c, _, _)| c.contains(p))
                        .map(|(id, _, _, _)| id.clone())
                });
            }
            if !down && self.press_down {
                if let (Some(pid), Some(p)) = (self.press_id.clone(), hpos) {
                    if let Some((id, c, w, d)) = self
                        .hits
                        .iter()
                        .find(|(id, _, _, _)| id == &pid)
                        .cloned()
                    {
                        if w.contains(p) {
                            if let Some(g) =
                                self.library.iter().find(|x| x.id == id).cloned()
                            {
                                open_url(&g.store_url);
                            }
                        } else if d.contains(p) {
                            if let Some(g) =
                                self.library.iter().find(|x| x.id == id).cloned()
                            {
                                if has_apk(&g) {
                                    open_folder(&game_dir(&g));
                                } else {
                                    self.open_download_dialog(g);
                                }
                            }
                        } else if c.contains(p) {
                            self.selected = Some(id.clone());
                        }
                    }
                }
                self.press_id = None;
            }
            self.press_down = down;
            if let Some(p) = hpos {
                if self
                    .hits
                    .iter()
                    .any(|(_, _, w, d)| w.contains(p) || d.contains(p))
                {
                    ctx.set_cursor_icon(egui::CursorIcon::PointingHand);
                }
            }
        } else {
            self.press_down = down;
            self.press_id = None;
        }
    }

    pub(crate) fn handle_shortcuts(&mut self, ctx: &egui::Context) {
        // Atajos globales
        if ctx.input(|i| i.key_pressed(egui::Key::F5)) {
            self.do_sync();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::F1)) {
            // reservado: ayuda
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Num1)) {
            self.page = Page::Store;
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Num2)) {
            self.page = Page::Lib;
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::Num3)) {
            self.page = Page::Dl;
        }
        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::L)) {
            self.do_link();
        }
        if ctx.input(|i| i.key_pressed(egui::Key::Delete) && !ctx.wants_keyboard_input()) {
            if let Some(id) = self.selected.clone() {
                store::library_remove(&id);
                self.selected = None;
                self.refresh_library();
            }
        }

        if ctx.input(|i| i.modifiers.ctrl && i.key_pressed(egui::Key::F)) {
            // foco a búsqueda global: la cabecera ya la muestra
        }
    }
}
