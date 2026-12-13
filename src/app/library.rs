//! Biblioteca local: fichas, portadas, búsqueda y plataformas.

use crate::app::App;
use crate::model::{game_platform, norm_name, AsyncMsg, Cover};
use crate::{meta_auth, oculusdb, store};
use eframe::egui;

impl App {
    pub(crate) fn refresh_library(&mut self) {
        let all = store::library_all();
        self.lib_total = all.len();
        self.lib_owned = all.iter().filter(|g| g.owned).count();
        // Sin PCVR: ni fichas ni descargas (el gemelo Quest, si existe, sigue).
        self.library = all
            .into_iter()
            .filter(|g| game_platform(g) != "rift")
            .collect();
        // Releer del disco las portadas de fichas nuevas (una vez por cambio).
        self.covers_scan = true;
    }

    pub(crate) fn selected_game(&self) -> Option<store::Game> {
        self.selected
            .as_ref()
            .and_then(|id| self.library.iter().find(|g| &g.id == id).cloned())
    }

    pub(crate) fn ensure_covers(&self) {
        let tx = self.tx.clone();
        let games = store::library_all()
            .into_iter()
            .filter(|g| game_platform(g) != "rift")
            .collect::<Vec<_>>();
        std::thread::spawn(move || {
            for g in games {
                let dest = store::covers_dir().join(format!("{}.jpg", g.id));
                if dest.exists() {
                    continue;
                }
                let mut urls = vec![];
                if !g.art_url.is_empty() {
                    urls.push(g.art_url.clone());
                }
                // QSDB: carátulas predecibles sin límite de Meta.
                urls.push(oculusdb::qsdb_cover(&g.id, "cover_square"));
                urls.push(oculusdb::qsdb_cover(&g.id, "cover_landscape"));
                urls.push(format!("https://oculusdb.rui2015.me/cdn/images/{}", g.id));
                if let Some(img) = g.info.get("image_url").and_then(|v| v.as_str()) {
                    if !img.is_empty() {
                        urls.push(img.to_string());
                    }
                }
                urls.extend(oculusdb::artwork_list(&g.id));
                for u in urls {
                    match oculusdb::download_cover(&u) {
                        Ok(bytes) => {
                            std::fs::create_dir_all(store::covers_dir()).ok();
                            std::fs::write(&dest, &bytes).ok();
                            tx.send(AsyncMsg::Cover(g.id.clone(), bytes)).ok();
                            break;
                        }
                        Err(_) => continue,
                    }
                }
            }
        });
    }

    pub(crate) fn load_cover(&mut self, ctx: &egui::Context, id: &str, bytes: &[u8]) {
        if self.covers.contains_key(id) {
            return;
        }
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
        if q.is_empty() || self.searching {
            return;
        }
        self.searching = true;
        let tx = self.tx.clone();
        let linked = meta_auth::is_linked();
        // Propiedad ya conocida (sync/pedidos). Es la fuente fiable; el plan de
        // descarga responde también para juegos que no están en la cuenta.
        let known: std::collections::HashSet<String> = store::library_all()
            .into_iter()
            .filter(|g| g.owned)
            .map(|g| g.id)
            .collect();
        std::thread::spawn(move || {
            let mut r = oculusdb::search_store(&q, 20).unwrap_or_default();
            // Propiedad resuelta antes de mostrar: las filas ya salen con Comprado.
            for app in &mut r {
                app.owned = known.contains(&app.id);
            }
            if linked {
                if let Ok(token) = meta_auth::profile_token() {
                    let uid = store::get_setting("meta_user_id");
                    if !uid.is_empty() {
                        // Entitlement real por app (verify_entitlement).
                        // Paralelo acotado: 6 comprobaciones a la vez.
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

    /// Expande bundles a títulos y expulsa juegos PCVR (Rift).
    /// Usa OculusDB (terceros, sin límite de Meta) con caché en la ficha.
    pub(crate) fn verify_platforms(&mut self) {
        // Una sola pasada a la vez; si se pide otra, se encadena al terminar.
        if self.verifying {
            self.verify_pending = true;
            return;
        }
        self.verifying = true;
        let tx = self.tx.clone();
        let lang = self.lang.clone();
        std::thread::spawn(move || {
            let mut added = 0u32;
            let removed = 0u32;
            // 1) Bundles → títulos individuales.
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
                        size: String::new(),
                        publisher: String::new(),
                        store_url: format!("https://www.meta.com/experiences/p/{cid}"),
                        owned: true,
                        verified_at: 0,
                        art_url: String::new(),
                        info: serde_json::json!({ "platform": "quest" }),
                    });
                    added += 1;
                }
            }
            // 2) Plataforma y detalles de lo listado (precio, tamaño, paquete, géneros).
            for g in store::library_all() {
                let plat = g
                    .info
                    .get("platform")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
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
                                        touched = true;
                                    }
                                    if !pick.size.is_empty() {
                                        full.size = pick.size;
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
                                        full.info = serde_json::json!({
                                            "genres": pick.genres, "image_url": pick.image_url,
                                            "platform": full.info.get("platform").and_then(|v| v.as_str()).unwrap_or(""),
                                        });
                                    }
                                    if let Some(row) =
                                        store::library_all().into_iter().find(|r| r.id == g.id)
                                    {
                                        full.info["platform"] = serde_json::json!(row
                                            .info
                                            .get("platform")
                                            .and_then(|v| v.as_str())
                                            .unwrap_or(""));
                                    }
                                }
                            }
                            if full.size.is_empty() && !it.size.is_empty() {
                                full.size = it.size.clone();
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
            crate::meta_auth::note(
                "plataforma",
                &format!("verificado: +{added} -{removed} rift"),
            );
            // 3) Cross-buy: gemelo en la otra plataforma (QSDB lo confirma).
            for g in store::library_all() {
                if g.info.get("xbuy").and_then(|v| v.as_str()).is_some() {
                    continue;
                }
                let my_plat = g
                    .info
                    .get("platform")
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                let want = if my_plat == "rift" { "quest" } else { "rift" };
                let norm = norm_name(&g.name);
                let twin = oculusdb::search_store(&g.name, 10).ok().and_then(|list| {
                    list.into_iter()
                        .find(|a| a.platform == want && norm_name(&a.name) == norm)
                });
                let Some(twin) = twin else {
                    store::library_set_info(&g.id, "xbuy", "false");
                    continue;
                };
                // La prueba es la página QSDB del lado Quest.
                let qid = if want == "rift" {
                    g.id.clone()
                } else {
                    twin.id.clone()
                };
                match oculusdb::qsdb_has_crossbuy(&qid) {
                    Some(true) => {
                        store::library_set_info(&g.id, "xbuy", "true");
                        let tnorm = norm_name(&twin.name);
                        let exists = store::library_all().iter().any(|r| {
                            norm_name(&r.name) == tnorm
                                && r.info
                                    .get("platform")
                                    .and_then(|v| v.as_str())
                                    .unwrap_or("")
                                    == want
                        });
                        if !exists {
                            store::library_add(&store::Game {
                                id: twin.id.clone(),
                                name: if twin.name.is_empty() {
                                    g.name.clone()
                                } else {
                                    twin.name.clone()
                                },
                                package: twin.package.clone(),
                                price: String::new(),
                                size: String::new(),
                                publisher: twin.publisher.clone(),
                                store_url: format!(
                                    "https://www.meta.com/experiences/p/{}",
                                    twin.id
                                ),
                                owned: true,
                                verified_at: 0,
                                art_url: String::new(),
                                info: serde_json::json!({ "platform": want, "xbuy": "true" }),
                            });
                            added += 1;
                        }
                    }
                    Some(false) => store::library_set_info(&g.id, "xbuy", "false"),
                    None => {}
                }
                std::thread::sleep(std::time::Duration::from_millis(150));
            }
            crate::meta_auth::note("plataforma", &format!("verificado xbuy: +{added}"));
            // 4) Peso exacto vía plan de Meta para los que siguen sin peso.
            if let Ok(token) = crate::meta_auth::profile_token() {
                let mut nsized = 0u32;
                for g in store::library_all() {
                    if !g.size.is_empty() {
                        continue;
                    }
                    let plat = g
                        .info
                        .get("platform")
                        .and_then(|v| v.as_str())
                        .unwrap_or("");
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
                            store::library_add(&full);
                            nsized += 1;
                        }
                    }
                    std::thread::sleep(std::time::Duration::from_millis(300));
                }
                crate::meta_auth::note("plataforma", &format!("pesos via plan: +{nsized}"));
            }
            let _ = lang;
            tx.send(AsyncMsg::PlatformDone((added, removed))).ok();
        });
    }
}
