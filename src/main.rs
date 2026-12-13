//! QD (Quest Downloader) — Meta Quest game manager (Rust + egui).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod browser;
mod desktop;
mod downloader;
mod error;
mod lang;
mod lock;
mod meta_auth;
mod model;
mod oculusdb;
mod probes;
mod rift;
mod server;
mod store;
mod ui;
mod units;
mod websess;

// Paths used by the existing modules (`crate::tr`, `crate::cur_lang`, ...).
pub(crate) use lang::{cur_lang, tr};
pub(crate) use model::mb;

fn main() -> eframe::Result<()> {
    if probes::handle() {
        return Ok(());
    }
    app::run()
}
