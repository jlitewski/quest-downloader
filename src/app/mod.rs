//! Application state and actions.

mod downloads;
mod events;
mod library;
mod sync;
mod tasks;

use crate::desktop::{load_icon, load_ui_icon, setup_fonts};
use crate::downloader::DownloadManager;
use crate::lang::{eff_lang, set_cur_lang};
use crate::model::{AsyncMsg, Cover, Page, PlanDlg};
use crate::{oculusdb, store};
use eframe::egui;
use std::collections::HashMap;
use std::sync::{mpsc, Arc};

pub(crate) struct App {
    pub(crate) page: Page,
    pub(crate) dm: Arc<DownloadManager>,
    pub(crate) library: Vec<store::Game>,
    pub(crate) covers: HashMap<String, Cover>,
    pub(crate) filter: String,
    pub(crate) selected: Option<String>,
    pub(crate) query: String,
    pub(crate) results: Vec<oculusdb::StoreApp>,
    pub(crate) tasks: tasks::Tasks,
    pub(crate) covers_scan: bool,
    /// A forced cover refresh was requested while another pass was running.
    pub(crate) covers_force: bool,
    /// The running cover pass re-downloads existing files.
    pub(crate) covers_forced_pass: bool,
    pub(crate) lib_total: usize,
    pub(crate) lib_owned: usize,
    pub(crate) last_refresh: std::time::Instant,
    pub(crate) dl_reported: std::collections::HashSet<String>,
    pub(crate) bypass_500: bool,
    pub(crate) pre_sync_owned: usize,
    pub(crate) plat_checked: bool,
    pub(crate) status: String,
    pub(crate) rx: mpsc::Receiver<AsyncMsg>,
    pub(crate) tx: mpsc::Sender<AsyncMsg>,
    pub(crate) plan_dlg: Option<PlanDlg>,
    pub(crate) plan_app: Option<store::Game>,
    pub(crate) import_open: bool,
    pub(crate) import_text: String,
    pub(crate) confirm_del: bool,
    pub(crate) confirm_del_all: bool,
    pub(crate) game_jobs: HashMap<String, Vec<String>>,
    pub(crate) account: String,
    pub(crate) dl_tex: Option<egui::TextureHandle>,
    pub(crate) web_tex: Option<egui::TextureHandle>,
    pub(crate) hits: Vec<(String, egui::Rect, egui::Rect, egui::Rect)>,
    pub(crate) press_down: bool,
    pub(crate) press_id: Option<String>,
    pub(crate) ncols: usize,
    pub(crate) lang: String,
}

impl App {
    pub(crate) fn new(cc: &eframe::CreationContext) -> Self {
        store::migrate_dirs();
        setup_fonts(&cc.egui_ctx);
        let (tx, rx) = mpsc::channel();
        // Restores download history; mark it reported so old failures do not
        // reappear in the status bar at every launch.
        let dm = Arc::new(DownloadManager::new());
        let mut dl_reported = std::collections::HashSet::new();
        for job in dm.snapshot() {
            dl_reported.insert(job.id);
        }
        let mut app = Self {
            page: Page::Lib,
            dm,
            library: Vec::new(),
            covers: HashMap::new(),
            filter: String::new(),
            selected: None,
            query: String::new(),
            results: vec![],
            tasks: tasks::Tasks::default(),
            covers_scan: true,
            covers_force: false,
            covers_forced_pass: false,
            lib_total: 0,
            lib_owned: 0,
            last_refresh: std::time::Instant::now(),
            dl_reported,
            bypass_500: false,
            pre_sync_owned: 0,
            plat_checked: false,
            status: String::new(),
            rx,
            tx,
            plan_dlg: None,
            plan_app: None,
            import_open: false,
            import_text: String::new(),
            confirm_del: false,
            confirm_del_all: false,
            game_jobs: HashMap::new(),
            account: store::get(store::Setting::MetaName),
            dl_tex: load_ui_icon(
                &cc.egui_ctx,
                include_bytes!("../../icons/dl.png"),
                0.0,
                "icon-dl",
            ),
            web_tex: load_ui_icon(
                &cc.egui_ctx,
                include_bytes!("../../icons/web.png"),
                0.0,
                "icon-web",
            ),
            hits: Vec::new(),
            press_down: false,
            press_id: None,
            ncols: 4,
            lang: eff_lang(),
        };
        set_cur_lang(&app.lang);
        app.refresh_library();
        app.ensure_covers(false);
        app
    }
}

pub(crate) fn run() -> eframe::Result<()> {
    let options = eframe::NativeOptions {
        viewport: egui::ViewportBuilder::default()
            .with_inner_size([1100.0, 700.0])
            .with_min_inner_size([760.0, 540.0])
            .with_title("Quest Downloader - QD")
            // Linux/Wayland: associates the window with qd.desktop (icon/taskbar).
            .with_app_id("qd")
            .with_icon(load_icon()),
        ..Default::default()
    };
    eframe::run_native("QD", options, Box::new(|cc| Ok(Box::new(App::new(cc)))))
}
