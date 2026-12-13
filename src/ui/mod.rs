//! Interfaz: ventana principal, paneles y páginas.

mod dialogs;
mod pages;
mod panels;
mod update;

use eframe::egui;

#[derive(Clone, Copy)]
pub(crate) struct Palette {
    pub(crate) card: egui::Color32,
    pub(crate) border: egui::Color32,
    pub(crate) txt: egui::Color32,
    pub(crate) accent: egui::Color32,
}

impl Palette {
    pub(crate) fn dark() -> Self {
        Self {
            card: egui::Color32::from_rgb(0x2d, 0x2d, 0x2d),
            border: egui::Color32::from_rgb(0x3a, 0x3a, 0x3a),
            txt: egui::Color32::from_rgb(0xec, 0xec, 0xec),
            accent: egui::Color32::from_rgb(0x00, 0x82, 0xFB),
        }
    }
}

fn card_hit_rects(card: egui::Rect) -> (egui::Rect, egui::Rect) {
    let isz = 30.0;
    let iy = card.max.y - 52.0 + 26.0 - isz / 2.0;
    let web = egui::Rect::from_min_size(
        egui::pos2(card.max.x - 8.0 - isz, iy),
        egui::vec2(isz, isz),
    );
    let dl = egui::Rect::from_min_size(
        egui::pos2(card.max.x - 8.0 - isz - 10.0 - isz, iy),
        egui::vec2(isz, isz),
    );
    (web, dl)
}

fn cover_uv(w: f32, h: f32) -> egui::Rect {
    let full = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(1.0, 1.0));
    if w <= 0.0 || h <= 0.0 {
        return full;
    }
    let a = w / h;
    if (a - 1.0).abs() < 0.02 {
        return full;
    }
    if a > 1.0 {
        let cw = 1.0 / a;
        let x0 = (1.0 - cw) / 2.0;
        egui::Rect::from_min_max(egui::pos2(x0, 0.0), egui::pos2(x0 + cw, 1.0))
    } else {
        let y0 = (1.0 - a) / 2.0;
        egui::Rect::from_min_max(egui::pos2(0.0, y0), egui::pos2(1.0, y0 + a))
    }
}
