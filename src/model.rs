//! Tipos de estado compartidos y utilidades de nombres/rutas.

use crate::{meta_auth, oculusdb, store};
use eframe::egui;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Page {
    Lib,
    Store,
    Dl,
}

pub(crate) struct Cover {
    pub(crate) tex: egui::TextureHandle,
    pub(crate) w: f32,
    pub(crate) h: f32,
}

pub(crate) struct PlanDlg {
    pub(crate) app: store::Game,
    pub(crate) base: Vec<meta_auth::PlanFile>,
    pub(crate) langs: Vec<(bool, String, Vec<meta_auth::PlanFile>)>,
}

pub(crate) enum AsyncMsg {
    Search(Vec<oculusdb::StoreApp>),
    Sync(String, String, Vec<meta_auth::LibGame>),
    Plan(String, Result<meta_auth::Plan, String>),
    Cover(String, Vec<u8>),
    Linked(Result<String, String>),
    ImportOrders(Result<Vec<meta_auth::LibGame>, String>),
    ImportProgress(Vec<meta_auth::LibGame>),
    RiftStatus(String),
    RiftDone(()),
    PlatformDone((u32, u32)),
}

pub(crate) fn game_platform(g: &store::Game) -> String {
    g.info
        .get("platform")
        .and_then(|v| v.as_str())
        .unwrap_or("")
        .to_string()
}

pub(crate) fn norm_name(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
}

pub(crate) fn game_folder(name: &str) -> std::path::PathBuf {
    let safe: String = name
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    let safe = safe.trim();
    let safe = if safe.is_empty() { "juego" } else { safe };
    store::download_dir().join(safe)
}

/// Nombre oficial del APK (paquete + .apk).
pub(crate) fn apk_name(package: &str) -> String {
    let p: String = package
        .chars()
        .filter(|c| !matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*'))
        .collect();
    let p = p.trim();
    if p.is_empty() {
        "base.apk".into()
    } else {
        format!("{p}.apk")
    }
}

/// ¿APK ya descargado? (layouts nuevo y antiguos; Rift: ZIP).
pub(crate) fn has_apk(g: &store::Game) -> bool {
    for dir in [game_folder(&g.name), game_folder(&g.package)] {
        if dir.join(apk_name(&g.package)).exists() || dir.join("base.apk").exists() {
            return true;
        }
        if let Ok(rd) = std::fs::read_dir(&dir) {
            if rd.flatten().map(|x| x.path()).any(|p| {
                p.extension()
                    .and_then(|x| x.to_str())
                    .map(|e| e.to_lowercase())
                    == Some("zip".into())
                    && p.is_file()
            }) {
                return true;
            }
        }
    }
    false
}

/// Carpeta con contenido (nueva por título u otras anteriores).
pub(crate) fn game_dir(g: &store::Game) -> std::path::PathBuf {
    for dir in [game_folder(&g.name), game_folder(&g.package)] {
        if dir.exists() {
            return dir;
        }
    }
    game_folder(&g.name)
}

pub(crate) fn to_store_app(g: &store::Game) -> oculusdb::StoreApp {
    oculusdb::StoreApp {
        id: g.id.clone(),
        name: g.name.clone(),
        package: g.package.clone(),
        price: g.price.clone(),
        size: g.size.clone(),
        publisher: g.publisher.clone(),
        genres: g
            .info
            .get("genres")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        store_url: g.store_url.clone(),
        image_url: g
            .info
            .get("image_url")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        platform: g
            .info
            .get("platform")
            .and_then(|v| v.as_str())
            .unwrap_or("")
            .to_string(),
        owned: false,
    }
}

pub(crate) fn mb(bytes: u64) -> String {
    if bytes == 0 {
        "?".into()
    } else if bytes >= 1073741824 {
        format!("{:.2} GB", bytes as f64 / 1073741824.0)
    } else {
        format!("{:.1} MB", bytes as f64 / 1048576.0)
    }
}
