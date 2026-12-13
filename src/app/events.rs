//! Async event pump: worker messages become UI state.
//!
//! Every handler finishes its task slot before reacting, so chained work
//! (sync → orders → verification) can start from a clean state.

use crate::app::App;
use crate::downloader::JobStatus;
use crate::error::{QdError, QdResult};
use crate::lang::{is_lang_file, lang_detect, tr};
use crate::model::{AsyncMsg, PlanDlg, SyncPage};
use crate::{meta_auth, store};
use eframe::egui;
use std::collections::HashMap;

/// Truncates diagnostics so status bar and log lines stay bounded.
fn short(s: &str, max: usize) -> String {
    s.chars().take(max).collect()
}

impl App {
    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        while let Ok(msg) = self.rx.try_recv() {
            self.handle_msg(ctx, msg);
        }
        self.periodic_refresh();
        self.scan_covers(ctx);
        let active = self.notice_download_failures();
        if active || self.tasks.any_busy() {
            ctx.request_repaint();
        }
    }

    fn handle_msg(&mut self, ctx: &egui::Context, msg: AsyncMsg) {
        match msg {
            AsyncMsg::Search(r) => {
                self.tasks.search.finish("search");
                // No Rift in the Store: only Quest/downloadables.
                self.results = r.into_iter().filter(|a| a.platform != "rift").collect();
            }
            AsyncMsg::Sync(r) => {
                self.tasks.sync.finish("sync");
                match r {
                    Ok(page) => self.on_sync(page),
                    Err(e) => self.on_sync_error(e),
                }
            }
            AsyncMsg::ImportProgress(games) => {
                Self::insert_import_games(&games);
                self.refresh_library();
                self.status = format!(
                    "{} {}",
                    tr(&self.lang, "Importing orders…"),
                    self.library.len()
                );
            }
            AsyncMsg::ImportOrders(r) => {
                self.tasks.sync.finish("orders");
                match r {
                    Ok(games) => self.on_import_orders(games),
                    Err(e) => self.on_import_error(e),
                }
            }
            AsyncMsg::RiftStatus(s) => self.status = s,
            AsyncMsg::RiftDone(()) => self.refresh_library(),
            AsyncMsg::PlatformDone((added, removed)) => self.on_platform_done(added, removed),
            AsyncMsg::CoversDone => {
                let rerun = self.tasks.covers.finish("covers");
                self.covers_forced_pass = false;
                if rerun {
                    let force = std::mem::take(&mut self.covers_force);
                    self.ensure_covers(force);
                }
            }
            AsyncMsg::Plan(id, r) => {
                self.tasks.plan.finish("plan");
                self.on_plan(id, r);
            }
            AsyncMsg::Cover(id, bytes) => {
                self.load_cover(ctx, &id, &bytes);
                ctx.request_repaint();
            }
            AsyncMsg::JobAdded { app, job } => {
                self.game_jobs.entry(app).or_default().push(job);
            }
            AsyncMsg::DownloadFailed(e) => self.on_download_failed(e),
            AsyncMsg::Linked(r) => {
                self.tasks.link.finish("link");
                self.on_linked(r);
            }
        }
    }

    fn on_sync(&mut self, page: SyncPage) {
        let n = page.games.len();
        self.apply_sync(page);
        // Partial sync (first page): completes only via orders.
        if n == 0 {
            return;
        }
        let pre = self.pre_sync_owned;
        if n >= pre && !(pre == 0 && n >= 9) {
            return;
        }
        if crate::browser::orders_supported() {
            meta_auth::note("sync", &format!("partial {n}/{pre}: chaining orders"));
            self.status = tr(&self.lang, "Partial sync, completing via web…");
            self.do_import_orders();
        } else {
            meta_auth::note("sync", &format!("partial {n}/{pre}: no compatible browser"));
            self.status = tr(
                &self.lang,
                "Partial library: no compatible browser found for importing purchase history.",
            );
        }
    }

    fn on_sync_error(&mut self, e: QdError) {
        let text = e.to_string();
        meta_auth::note("sync", &format!("failure: {}", short(&text, 160)));
        // On 500 it does not retry by itself: blinking bypass button.
        if e.is_http_500() {
            meta_auth::note("library", "500 on sync; showing bypass");
            self.bypass_500 = true;
            self.status = tr(&self.lang, "Error 500, click here to bypass");
        } else {
            self.status = format!("{}: {}", tr(&self.lang, "Sync error"), short(&text, 160));
        }
    }

    fn on_import_orders(&mut self, games: Vec<meta_auth::LibGame>) {
        if games.is_empty() {
            self.status = tr(&self.lang, "No games captured");
            meta_auth::note("orders", "empty capture while importing");
        } else {
            self.status.clear();
            self.apply_import_orders(games);
        }
    }

    fn on_import_error(&mut self, e: QdError) {
        let text = e.to_string();
        self.status = format!("{}: {}", tr(&self.lang, "Import error"), short(&text, 120));
        meta_auth::note("orders", &format!("failure: {}", short(&text, 160)));
    }

    fn on_platform_done(&mut self, added: u32, removed: u32) {
        let rerun = self.tasks.verify.finish("verify");
        self.refresh_library();
        self.ensure_covers(false);
        if added + removed > 0 {
            let mut msg = format!("{} +{added}", tr(&self.lang, "Verified:"));
            if removed > 0 {
                msg.push_str(&format!(" -{removed} Rift"));
            }
            self.status = msg;
        }
        if rerun {
            self.verify_platforms();
        }
    }

    fn on_plan(&mut self, id: String, r: QdResult<meta_auth::Plan>) {
        match r {
            Ok(p) => self.show_plan(id, p),
            Err(e) => {
                let text = e.to_string();
                self.plan_dlg = None;
                self.status = format!(
                    "{}: {}",
                    tr(&self.lang, "Error preparing the download"),
                    text
                );
                meta_auth::note("plan", &format!("error: {}", short(&text, 160)));
            }
        }
    }

    fn show_plan(&mut self, id: String, p: meta_auth::Plan) {
        // Fills in the package in the library if missing (imported from orders).
        if !p.package.is_empty() {
            if let Some(pa) = self.plan_app.clone() {
                if let Some(mut row) = store::library_all().into_iter().find(|x| x.id == pa.id) {
                    if row.package.is_empty() {
                        row.package = p.package.clone();
                        store::library_add(&row);
                        self.refresh_library();
                    }
                }
            }
        }
        // Single base: required + non-language optional files.
        // Each language: one global package (texts + audio).
        // Language files already included in the base are skipped.
        let mut base = p.files;
        // Optional file names to the log (pack diagnostics).
        meta_auth::note(
            "plan",
            &format!(
                "optional: {}",
                short(
                    &p.optional
                        .iter()
                        .map(|f| f.name.clone())
                        .collect::<Vec<_>>()
                        .join(", "),
                    500,
                )
            ),
        );
        for f in p.optional.iter().filter(|f| !is_lang_file(&f.name)) {
            base.push(f.clone());
        }
        // Only optional files with the same name as the base are skipped.
        // (Dedupe by language+type+size hid different packs
        // with the same size, e.g. per-language audio.)
        let mut base_names: std::collections::HashSet<String> = std::collections::HashSet::new();
        for f in &base {
            base_names.insert(f.name.clone());
        }
        let mut order: Vec<String> = vec![];
        let mut map: HashMap<String, Vec<meta_auth::PlanFile>> = HashMap::new();
        for f in p.optional.into_iter().filter(|f| is_lang_file(&f.name)) {
            let Some(key) = lang_detect(&f.name) else {
                // Shared localization: part of the base.
                base.push(f);
                continue;
            };
            if base_names.contains(&f.name) {
                continue;
            }
            if !map.contains_key(&key) {
                order.push(key.clone());
            }
            map.entry(key).or_default().push(f);
        }
        let mut langs: Vec<(bool, String, Vec<meta_auth::PlanFile>)> = order
            .into_iter()
            .filter_map(|k| map.remove(&k).map(|v| (false, k, v)))
            .collect();
        langs.sort_by_key(|x| x.1.to_lowercase());
        let langs = langs;
        if self.plan_app.as_ref().is_some_and(|a| a.id == id) {
            self.plan_dlg = Some(PlanDlg {
                app: self
                    .library
                    .iter()
                    .find(|g| g.id == id)
                    .cloned()
                    .unwrap_or_else(|| self.plan_app.clone().unwrap()),
                base,
                langs,
            });
        }
        self.plan_app = None;
    }

    fn on_download_failed(&mut self, e: QdError) {
        // Plan/token/URL error while preparing the download:
        // it stays visible in the status bar.
        let text = e.to_string();
        self.plan_dlg = None;
        self.status = format!(
            "{}: {}",
            tr(&self.lang, "Download error"),
            short(&text, 160)
        );
        meta_auth::note(
            "download",
            &format!("error preparing: {}", short(&text, 160)),
        );
    }

    fn on_linked(&mut self, r: QdResult<String>) {
        match r {
            Ok(alias) => {
                if !alias.is_empty() {
                    store::set(store::Setting::MetaName, &alias);
                    self.account = alias;
                }
                self.do_sync();
            }
            Err(e) => {
                self.status = format!(
                    "{}: {}",
                    tr(&self.lang, "Link error"),
                    short(&e.to_string(), 120)
                );
            }
        }
    }

    fn periodic_refresh(&mut self) {
        // Incoming data (price, size, platform) is visible without querying
        // the DB on every frame.
        if (self.tasks.sync.is_busy() || self.tasks.verify.is_busy())
            && self.last_refresh.elapsed() >= std::time::Duration::from_millis(700)
        {
            self.last_refresh = std::time::Instant::now();
            self.refresh_library();
        }
    }

    fn scan_covers(&mut self, ctx: &egui::Context) {
        // Covers already on disk: only when the library changes, not every frame.
        if !self.covers_scan {
            return;
        }
        self.covers_scan = false;
        let pending: Vec<(String, Vec<u8>)> = self
            .library
            .iter()
            .filter(|g| !self.covers.contains_key(&g.id))
            .filter_map(|g| {
                let p = store::covers_dir().join(format!("{}.jpg", g.id));
                std::fs::read(&p).ok().map(|b| (g.id.clone(), b))
            })
            .collect();
        for (id, bytes) in pending {
            self.load_cover(ctx, &id, &bytes);
        }
    }

    /// Reports the first failure of each job; full detail stays on the
    /// Downloads page. Returns whether any download is still active.
    fn notice_download_failures(&mut self) -> bool {
        let snap = self.dm.snapshot();
        let mut active = false;
        for j in &snap {
            if matches!(
                j.status,
                JobStatus::Queued | JobStatus::Downloading | JobStatus::Paused
            ) {
                active = true;
            }
            if j.status == JobStatus::Error && self.dl_reported.insert(j.id.clone()) {
                self.status = format!(
                    "{}: {} ({})",
                    tr(&self.lang, "Download error"),
                    j.name,
                    j.error
                );
            }
        }
        active
    }
}
