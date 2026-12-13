//! Local library: cards, covers, search and platforms.

use crate::app::App;
use crate::model::{game_platform, norm_name, AsyncMsg, Cover};
use crate::{meta_auth, oculusdb, store};
use eframe::egui;

impl App {
    pub(crate) fn refresh_library(&mut self) {
        let all = store::library_all();
        self.lib_total = all.len();
        self.lib_owned = all.iter().filter(|g| g.owned).count();
        // No PCVR: neither cards nor downloads (the Quest twin, if any, stays).
        self.library = all
            .into_iter()
            .filter(|g| game_platform(g) != "rift")
            .collect();
        // Re-read covers for new cards from disk (once per change).
        self.covers_scan = true;
    }

    pub(crate) fn selected_game(&self) -> Option<store::Game> {
        self.selected
            .as_ref()
            .and_then(|id| self.library.iter().find(|g| &g.id == id).cloned())
    }

    /// Fetches missing cover art; `force` re-downloads covers that already
    /// exist so an explicit refresh picks up updated artwork.
    pub(crate) fn ensure_covers(&mut self, force: bool) {
        if !self.tasks.covers.start() {
            // Any request made during a pass runs once more afterwards, so games
            // added by a sync still get a cover; force upgrades that rerun.
            self.tasks.covers.queue();
            if force && !self.covers_forced_pass {
                self.covers_force = true;
            }
            return;
        }
        self.covers_forced_pass = force;
        let tx = self.tx.clone();
        let games = store::library_all()
            .into_iter()
            .filter(|g| game_platform(g) != "rift")
            .collect::<Vec<_>>();
        std::thread::spawn(move || {
            for g in games {
                let dest = store::covers_dir().join(format!("{}.jpg", g.id));
                if !force && dest.exists() {
                    continue;
                }
                let mut urls = vec![];
                // A forced refresh prefers predictable/current sources first:
                // the stored URL may still serve the old artwork.
                if !force && !g.art_url.is_empty() {
                    urls.push(g.art_url.clone());
                }
                // QSDB: predictable covers with no Meta limit.
                urls.push(oculusdb::qsdb_cover(&g.id, "cover_square"));
                urls.push(oculusdb::qsdb_cover(&g.id, "cover_landscape"));
                urls.push(format!("https://oculusdb.rui2015.me/cdn/images/{}", g.id));
                if !g.image_url.is_empty() {
                    urls.push(g.image_url.clone());
                }
                if force && !g.art_url.is_empty() {
                    urls.push(g.art_url.clone());
                }
                let save = |url: &str| match oculusdb::download_cover(url) {
                    Ok(bytes) => {
                        std::fs::create_dir_all(store::covers_dir()).ok();
                        std::fs::write(&dest, &bytes).ok();
                        tx.send(AsyncMsg::Cover(g.id.clone(), bytes)).ok();
                        true
                    }
                    Err(_) => false,
                };
                let mut saved = false;
                for u in urls {
                    if save(&u) {
                        saved = true;
                        break;
                    }
                }
                if !saved {
                    // Extra metadata request only when the predictable URLs fail.
                    for u in oculusdb::artwork_list(&g.id) {
                        if save(&u) {
                            break;
                        }
                    }
                }
            }
            tx.send(AsyncMsg::CoversDone).ok();
        });
    }

    pub(crate) fn load_cover(&mut self, ctx: &egui::Context, id: &str, bytes: &[u8]) {
        // Replaces an existing texture: forced cover refreshes arrive here too.
        let Ok(img) = image::load_from_memory(bytes) else {
            return;
        };
        let rgba = img.to_rgba8();
        let (w, h) = (rgba.width(), rgba.height());
        let color = egui::ColorImage::from_rgba_unmultiplied([w as usize, h as usize], &rgba);
        let tex = ctx.load_texture(format!("cover-{id}"), color, egui::TextureOptions::LINEAR);
        self.covers.insert(
            id.to_string(),
            Cover {
                tex,
                w: w as f32,
                h: h as f32,
            },
        );
    }

    pub(crate) fn do_search(&mut self) {
        let q = self.query.trim().to_string();
        if q.is_empty() || !self.tasks.search.start() {
            return;
        }
        let tx = self.tx.clone();
        let linked = meta_auth::is_linked();
        // Ownership already known (sync/orders). It is the reliable source; the
        // download plan also answers for games not on the account.
        let known: std::collections::HashSet<String> = store::library_all()
            .into_iter()
            .filter(|g| g.owned)
            .map(|g| g.id)
            .collect();
        std::thread::spawn(move || {
            let mut r = oculusdb::search_store(&q, 20).unwrap_or_default();
            // Ownership resolved before showing: rows already appear as Purchased.
            for app in &mut r {
                app.owned = known.contains(&app.id);
            }
            if linked {
                if let Ok(token) = meta_auth::profile_token() {
                    let uid = store::get(store::Setting::MetaUserId);
                    if !uid.is_empty() {
                        // Real per-app entitlement (verify_entitlement).
                        // Bounded parallel: 6 checks at a time.
                        const N: usize = 6;
                        let mut i = 0;
                        while i < r.len() {
                            let end = (i + N).min(r.len());
                            let ids: Vec<String> = r[i..end].iter().map(|a| a.id.clone()).collect();
                            let oks: Vec<bool> = ids
                                .into_iter()
                                .map(|id| {
                                    let token = token.clone();
                                    let uid = uid.clone();
                                    std::thread::spawn(move || {
                                        meta_auth::item_entitlement(&token, &uid, &id)
                                            .unwrap_or(false)
                                    })
                                })
                                .map(|h| h.join().unwrap_or(false))
                                .collect();
                            for (k, ok) in oks.into_iter().enumerate() {
                                r[i + k].owned |= ok;
                            }
                            i = end;
                        }
                    }
                }
            }
            tx.send(AsyncMsg::Search(r)).ok();
        });
    }

    /// Expands bundles into titles and removes PCVR (Rift) games.
    /// Uses OculusDB (third-party, no Meta limit) with caching in the card.
    pub(crate) fn verify_platforms(&mut self) {
        // One pass at a time; if another is requested, chain it when done.
        if !self.tasks.verify.start() {
            self.tasks.verify.queue();
            return;
        }
        let tx = self.tx.clone();
        let lang = self.lang.clone();
        std::thread::spawn(move || {
            let mut added = 0u32;
            let removed = 0u32;
            // 1) Bundles → individual titles.
            for (bid, _bname) in crate::websess::take_bundles() {
                let Some(b) = oculusdb::fetch_item(&bid) else {
                    continue;
                };
                for cid in b.bundle {
                    if store::library_all().iter().any(|g| g.id == cid) {
                        continue;
                    }
                    let Some(it) = oculusdb::fetch_item(&cid) else {
                        continue;
                    };
                    if it.otype != "Application" || it.binary == 2 {
                        continue;
                    }
                    let name = if it.name.is_empty() {
                        cid.clone()
                    } else {
                        it.name.clone()
                    };
                    let norm = norm_name(&name);
                    if store::library_all()
                        .iter()
                        .any(|g| norm_name(&g.name) == norm)
                    {
                        continue;
                    }
                    store::library_add(&store::Game {
                        id: cid.clone(),
                        name,
                        package: String::new(),
                        price: String::new(),
                        price_cents: None,
                        price_currency: String::new(),
                        size: String::new(),
                        size_bytes: None,
                        publisher: String::new(),
                        store_url: format!("https://www.meta.com/experiences/p/{cid}"),
                        platform: "quest".into(),
                        genres: String::new(),
                        image_url: String::new(),
                        art_url: String::new(),
                        xbuy: None,
                        owned: true,
                        verified_at: 0,
                    });
                    added += 1;
                }
            }
            // 2) Platform and details of listed items (price, size, package, genres).
            for g in store::library_all() {
                let plat = g.platform.as_str();
                let needs = plat.is_empty() || g.price.is_empty() || g.package.is_empty();
                if needs {
                    if let Some(it) = oculusdb::fetch_item(&g.id) {
                        if plat.is_empty() {
                            if it.binary == 2 {
                                store::library_set_platform(&g.id, "rift");
                            } else if it.otype == "Application" {
                                store::library_set_platform(&g.id, "quest");
                            }
                        }
                        if g.price.is_empty() || g.package.is_empty() || g.size.is_empty() {
                            let mut full = g.clone();
                            let mut touched = false;
                            if let Ok(list) = oculusdb::search_store(&g.name, 10) {
                                if let Some(pick) = list.into_iter().find(|r| r.id == g.id) {
                                    if !pick.price.is_empty() {
                                        full.price = pick.price;
                                        full.price_cents = pick.price_cents;
                                        full.price_currency = pick.price_currency;
                                        touched = true;
                                    }
                                    if !pick.size.is_empty() {
                                        full.size = pick.size;
                                        full.size_bytes = pick.size_bytes;
                                        touched = true;
                                    }
                                    if !pick.package.is_empty() {
                                        full.package = pick.package;
                                        touched = true;
                                    }
                                    if !pick.publisher.is_empty() {
                                        full.publisher = pick.publisher;
                                        touched = true;
                                    }
                                    if !pick.store_url.is_empty() {
                                        full.store_url = pick.store_url;
                                        touched = true;
                                    }
                                    full.art_url = if full.art_url.is_empty() {
                                        pick.image_url.clone()
                                    } else {
                                        full.art_url.clone()
                                    };
                                    if !pick.genres.is_empty() {
                                        full.genres = pick.genres;
                                        touched = true;
                                    }
                                    if !pick.image_url.is_empty() {
                                        full.image_url = pick.image_url;
                                        touched = true;
                                    }
                                }
                            }
                            if full.size.is_empty() && !it.size.is_empty() {
                                full.size = it.size.clone();
                                full.size_bytes = it.size_bytes;
                                touched = true;
                            }
                            if touched {
                                store::library_add(&full);
                            }
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(150));
                }
            }
            crate::meta_auth::note("platform", &format!("verified: +{added} -{removed} rift"));
            // 3) Cross-buy: twin on the other platform (QSDB confirms it).
            for g in store::library_all() {
                if g.xbuy.is_some() {
                    continue;
                }
                let want = if g.platform == "rift" {
                    "quest"
                } else {
                    "rift"
                };
                let norm = norm_name(&g.name);
                let twin = oculusdb::search_store(&g.name, 10).ok().and_then(|list| {
                    list.into_iter()
                        .find(|a| a.platform == want && norm_name(&a.name) == norm)
                });
                let Some(twin) = twin else {
                    store::library_set_xbuy(&g.id, Some(false));
                    continue;
                };
                // The proof is the QSDB page on the Quest side.
                let qid = if want == "rift" {
                    g.id.clone()
                } else {
                    twin.id.clone()
                };
                match oculusdb::qsdb_has_crossbuy(&qid) {
                    Some(true) => {
                        store::library_set_xbuy(&g.id, Some(true));
                        let tnorm = norm_name(&twin.name);
                        let exists = store::library_all()
                            .iter()
                            .any(|r| norm_name(&r.name) == tnorm && r.platform == want);
                        if !exists {
                            store::library_add(&store::Game {
                                id: twin.id.clone(),
                                name: if twin.name.is_empty() {
                                    g.name.clone()
                                } else {
                                    twin.name.clone()
                                },
                                package: twin.package.clone(),
                                price: twin.price.clone(),
                                price_cents: twin.price_cents,
                                price_currency: twin.price_currency.clone(),
                                size: twin.size.clone(),
                                size_bytes: twin.size_bytes,
                                publisher: twin.publisher.clone(),
                                store_url: format!(
                                    "https://www.meta.com/experiences/p/{}",
                                    twin.id
                                ),
                                platform: want.into(),
                                genres: String::new(),
                                image_url: String::new(),
                                art_url: String::new(),
                                xbuy: Some(true),
                                owned: true,
                                verified_at: 0,
                            });
                            added += 1;
                        }
                    }
                    Some(false) => store::library_set_xbuy(&g.id, Some(false)),
                    None => {}
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            crate::meta_auth::note("platform", &format!("verified xbuy: +{added}"));
            // 4) Exact size via Meta plan for those still without one.
            if let Ok(token) = crate::meta_auth::profile_token() {
                let mut nsized = 0u32;
                for g in store::library_all() {
                    if !g.size.is_empty() {
                        continue;
                    }
                    let plat = g.platform.as_str();
                    if plat == "rift" {
                        continue;
                    }
                    if let Ok(plan) = crate::meta_auth::plan(&token, &g.id) {
                        let total: u64 = plan
                            .files
                            .iter()
                            .chain(plan.optional.iter())
                            .map(|f| f.size)
                            .sum();
                        if total > 0 {
                            let mut full = g.clone();
                            full.size = crate::mb(total);
                            full.size_bytes = Some(total);
                            store::library_add(&full);
                            nsized += 1;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(300));
                }
                crate::meta_auth::note("platform", &format!("sizes via plan: +{nsized}"));
            }
            let _ = lang;
            tx.send(AsyncMsg::PlatformDone((added, removed))).ok();
        });
    }
}
