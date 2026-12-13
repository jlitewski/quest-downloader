//! Sincronización con Meta: biblioteca, pedidos, vinculación.

use crate::app::App;
use crate::lang::tr;
use crate::model::{norm_name, AsyncMsg};
use crate::{meta_auth, store};

impl App {
    pub(crate) fn do_sync(&mut self) {
        if !meta_auth::is_linked() || self.syncing {
            return;
        }
        self.syncing = true;
        self.bypass_500 = false;
        self.pre_sync_owned = store::library_all().iter().filter(|g| g.owned).count();
        self.status = tr(&self.lang, "Sincronizando biblioteca…");
        let tx = self.tx.clone();
        let pid = std::process::id();
        crate::meta_auth::note("sync", &format!("hilo pid={pid}"));
        std::thread::spawn(move || {
            let out = (|| -> Result<(String, String, Vec<meta_auth::LibGame>), String> {
                let token = meta_auth::profile_token()?;
                meta_auth::fetch_library(&token)
            })();
            match out {
                Ok((alias, uid, games)) => {
                    crate::meta_auth::note("sync", "enviando ok");
                    tx.send(AsyncMsg::Sync(alias, uid, games)).ok();
                }
                Err(e) => {
                    crate::meta_auth::note("sync", "enviando err");
                    tx.send(AsyncMsg::Sync(String::new(), format!("ERR:{e}"), vec![]))
                        .ok();
                }
            }
        });
    }

    pub(crate) fn do_import_orders(&mut self) {
        if self.syncing {
            return;
        }
        self.syncing = true;
        self.status = tr(&self.lang, "Importando pedidos… sigue en la ventana");
        crate::meta_auth::note("pedidos", "importando");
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

    /// Alta con antiduplicado por nombre. Devuelve cuántos entran nuevos.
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
                size: String::new(),
                publisher: g.publisher.clone(),
                store_url: format!("https://www.meta.com/experiences/p/{}", g.id),
                owned: true,
                verified_at: 0,
                art_url: g.cover.clone(),
                info: serde_json::json!({ "genres": g.genres, "platform": "" }),
            });
        }
        let n = fresh.len();
        store::library_add_batch(&fresh);
        store::library_set_owned_batch(&ids, true);
        n
    }

    pub(crate) fn apply_import_orders(&mut self, games: Vec<meta_auth::LibGame>) {
        // Alta sin borrar: no toca lo que ya hay (el sync con 500 no vacía nada).
        // Sin repetidos por nombre (bundles expandidos, ediciones).
        Self::insert_import_games(&games);
        self.syncing = false;
        self.refresh_library();
        self.ensure_covers();
        self.verify_platforms();
    }

    pub(crate) fn apply_sync(
        &mut self,
        alias: String,
        uid: String,
        games: Vec<meta_auth::LibGame>,
    ) {
        if uid.starts_with("ERR:") {
            self.syncing = false;
            // Ante el 500 no se reintenta solo: botón parpadeante de bypass.
            if uid.contains("500") {
                crate::meta_auth::note("biblioteca", "500 en sync; mostrando bypass");
                self.bypass_500 = true;
                self.status = tr(&self.lang, "Error 500, pulsa aquí para bypass");
            }
            return;
        }
        if !alias.is_empty() {
            store::set_setting("meta_name", &alias);
            self.account = alias;
        }
        if !uid.is_empty() {
            store::set_setting("meta_user_id", &uid);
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
                size: String::new(),
                publisher: g.publisher.clone(),
                store_url: format!("https://www.meta.com/experiences/p/{}", g.id),
                owned: false,
                verified_at: 0,
                art_url: String::new(),
                info: serde_json::json!({ "genres": g.genres }),
            });
        }
        store::library_add_batch(&fresh);
        store::library_set_owned_batch(&ids, true);
        // Sin auto-desmarque: el sync es parcial (primera página) y
        // desmarcaría juegos del bypass. Solo suma y confirma.
        //
        // El enriquecimiento (precio/tamaño/paquete) va en segundo plano:
        // hacer aquí una petición HTTP por juego congelaba la UI hasta que
        // terminaba todo el catálogo.
        self.syncing = false;
        self.status.clear();
        self.refresh_library();
        self.ensure_covers();
        self.verify_platforms();
    }

    pub(crate) fn do_unlink(&mut self) {
        meta_auth::forget();
        self.bypass_500 = false;
        store::set_setting("meta_name", "");
        self.account.clear();
    }

    pub(crate) fn do_link(&mut self) {
        if self.linking {
            return;
        }
        if meta_auth::is_linked() {
            self.do_unlink();
            return;
        }
        self.linking = true;
        self.status = tr(&self.lang, "Vinculando… completa el navegador");
        let tx = self.tx.clone();
        std::thread::spawn(move || {
            tx.send(AsyncMsg::Linked(meta_auth::sign_in())).ok();
        });
    }
}
