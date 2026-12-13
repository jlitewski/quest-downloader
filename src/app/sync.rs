//! Sync with Meta: library, orders, linking.

use crate::app::App;
use crate::error::QdResult;
use crate::lang::tr;
use crate::model::{norm_name, AsyncMsg, SyncPage};
use crate::{meta_auth, store};

impl App {
    /// Explicit refresh (F5 / Refresh button): re-fetch cover art, then sync.
    pub(crate) fn do_refresh(&mut self) {
        self.ensure_covers(true);
        self.do_sync();
    }

    pub(crate) fn do_sync(&mut self) {
        if !meta_auth::is_linked() || !self.tasks.sync.start() {
            return;
        }
        self.bypass_500 = false;
        self.pre_sync_owned = store::library_all().iter().filter(|g| g.owned).count();
        self.status = tr(&self.lang, "Syncing library…");
        let tx = self.tx.clone();
        let pid = std::process::id();
        crate::meta_auth::note("sync", &format!("thread pid={pid}"));
        std::thread::spawn(move || {
            let out = (|| -> QdResult<SyncPage> {
                let token = meta_auth::profile_token()?;
                let (alias, uid, games) = meta_auth::fetch_library(&token)?;
                Ok(SyncPage { alias, uid, games })
            })();
            match &out {
                Ok(page) => {
                    crate::meta_auth::note("sync", &format!("sending {} games", page.games.len()))
                }
                Err(e) => crate::meta_auth::note("sync", &format!("error: {e}")),
            }
            tx.send(AsyncMsg::Sync(out)).ok();
        });
    }

    pub(crate) fn do_import_orders(&mut self) {
        if !self.tasks.sync.start() {
            return;
        }
        self.status = tr(&self.lang, "Importing orders… stay in the window");
        crate::meta_auth::note("orders", "importing");
        let tx = self.tx.clone();
        let ptx = self.tx.clone();
        std::thread::spawn(move || {
            let prog = move |v: Vec<(String, String, String)>| {
                let games: Vec<meta_auth::LibGame> = v
                    .into_iter()
                    .map(|(id, name, cover)| meta_auth::LibGame {
                        id,
                        name,
                        package: String::new(),
                        publisher: String::new(),
                        genres: String::new(),
                        cover,
                    })
                    .collect();
                ptx.send(AsyncMsg::ImportProgress(games)).ok();
            };
            let r = crate::websess::login_interactive(&prog).map(|v| {
                v.into_iter()
                    .map(|(id, name, cover)| meta_auth::LibGame {
                        id,
                        name,
                        package: String::new(),
                        publisher: String::new(),
                        genres: String::new(),
                        cover,
                    })
                    .collect()
            });
            tx.send(AsyncMsg::ImportOrders(r)).ok();
        });
    }

    /// Insert with dedupe by name. Returns how many are new.
    pub(crate) fn insert_import_games(games: &[meta_auth::LibGame]) -> usize {
        let mut known: std::collections::HashSet<String> = store::library_all()
            .iter()
            .map(|g| norm_name(&g.name))
            .collect();
        let mut fresh = Vec::new();
        let mut ids = Vec::with_capacity(games.len());
        for g in games {
            let name = if g.name.is_empty() {
                "?".into()
            } else {
                g.name.clone()
            };
            ids.push(g.id.clone());
            if !known.insert(norm_name(&name)) {
                continue;
            }
            fresh.push(store::Game {
                id: g.id.clone(),
                name,
                package: g.package.clone(),
                price: String::new(),
                price_cents: None,
                price_currency: String::new(),
                size: String::new(),
                size_bytes: None,
                publisher: g.publisher.clone(),
                store_url: format!("https://www.meta.com/experiences/p/{}", g.id),
                owned: true,
                verified_at: 0,
                art_url: g.cover.clone(),
                platform: String::new(),
                genres: g.genres.clone(),
                image_url: String::new(),
                xbuy: None,
            });
        }
        let n = fresh.len();
        store::library_add_batch(&fresh);
        store::library_set_owned_batch(&ids, true);
        n
    }

    pub(crate) fn apply_import_orders(&mut self, games: Vec<meta_auth::LibGame>) {
        // Insert without deleting: does not touch existing entries (a sync with 500 empties nothing).
        // No duplicates by name (expanded bundles, editions).
        Self::insert_import_games(&games);
        self.refresh_library();
        self.ensure_covers(false);
        self.verify_platforms();
    }

    pub(crate) fn apply_sync(&mut self, page: SyncPage) {
        let SyncPage { alias, uid, games } = page;
        if !alias.is_empty() {
            store::set(store::Setting::MetaName, &alias);
            self.account = alias;
        }
        if !uid.is_empty() {
            store::set(store::Setting::MetaUserId, &uid);
        }
        self.bypass_500 = false;
        let mut fresh = Vec::with_capacity(games.len());
        let mut ids = Vec::with_capacity(games.len());
        for g in &games {
            ids.push(g.id.clone());
            fresh.push(store::Game {
                id: g.id.clone(),
                name: if g.name.is_empty() {
                    "?".into()
                } else {
                    g.name.clone()
                },
                package: g.package.clone(),
                price: String::new(),
                price_cents: None,
                price_currency: String::new(),
                size: String::new(),
                size_bytes: None,
                publisher: g.publisher.clone(),
                store_url: format!("https://www.meta.com/experiences/p/{}", g.id),
                owned: false,
                verified_at: 0,
                art_url: String::new(),
                platform: String::new(),
                genres: g.genres.clone(),
                image_url: String::new(),
                xbuy: None,
            });
        }
        store::library_add_batch(&fresh);
        store::library_set_owned_batch(&ids, true);
        // No auto-uncheck: the sync is partial (first page) and
        // it would uncheck games from the bypass. It only adds and confirms.
        //
        // Enrichment (price/size/package) runs in the background:
        // doing one HTTP request per game here froze the UI until
        // the whole catalog finished.
        self.status.clear();
        self.refresh_library();
        self.ensure_covers(false);
        self.verify_platforms();
    }

    pub(crate) fn do_unlink(&mut self) {
        meta_auth::forget();
        self.bypass_500 = false;
        store::set(store::Setting::MetaName, "");
        self.account.clear();
    }

    pub(crate) fn do_link(&mut self) {
        if meta_auth::is_linked() {
            self.do_unlink();
            return;
        }
        if !self.tasks.link.start() {
            return;
        }
        self.status = tr(&self.lang, "Linking… finish in the browser");
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            tx.send(AsyncMsg::Linked(meta_auth::sign_in())).ok();
        });
    }
}
