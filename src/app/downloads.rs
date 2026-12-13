//! Descargas: diálogo de plan, arranque de trabajos y eventos.

use crate::app::App;
use crate::downloader::JobStatus;
use crate::error::{QdError, QdResult};
use crate::lang::{is_lang_file, lang_detect, tr};
use crate::model::{apk_name, game_folder, mb, to_store_app, AsyncMsg, PlanDlg};
use crate::{meta_auth, oculusdb, store};
use eframe::egui;
use std::collections::HashMap;

impl App {
    pub(crate) fn open_download_dialog(&mut self, app: store::Game) {
        if self.plan_pending {
            self.status = tr(&self.lang, "Ya hay una descarga preparándose, espera…");
            return;
        }
        self.plan_pending = true;
        let tx = self.tx.clone();
        let id = app.id.clone();
        std::thread::spawn(move || {
            let r = (|| -> QdResult<meta_auth::Plan> {
                let token = meta_auth::profile_token()?;
                // Sin entitlement, el CDN devuelve 404 y el fallo parecía mudo.
                let uid = store::get_setting("meta_user_id");
                if !uid.is_empty() {
                    if let Some(false) = meta_auth::item_entitlement(&token, &uid, &id) {
                        return Err(QdError::NotEntitled);
                    }
                }
                meta_auth::plan(&token, &id)
            })();
            tx.send(AsyncMsg::Plan(id, r)).ok();
        });
        // guarda la app para cuando llegue el plan (sin abrir la ficha detalle)
        self.plan_app = Some(app);
    }

    pub(crate) fn start_download(&mut self, app: &store::Game, extra: Vec<meta_auth::PlanFile>) {
        let tx = self.tx.clone();
        let dm = self.dm.clone();
        let app_c = app.clone();
        let lang_c = self.lang.clone();
        std::thread::spawn(move || {
            let r = (|| -> QdResult<()> {
                let token = meta_auth::profile_token()?;
                let plan = meta_auth::plan(&token, &app_c.id)?;
                if plan.rift {
                    tx.send(AsyncMsg::RiftStatus(tr(&lang_c, "Conectando con Meta…")))
                        .ok();
                    let bid = plan.files.first().map(|f| f.id.clone()).unwrap_or_default();
                    let folder = game_folder(&app_c.name);
                    std::fs::create_dir_all(&folder).ok();
                    let cookie = crate::websess::rift_session()?;
                    let tx2 = tx.clone();
                    let lang2 = lang_c.clone();
                    crate::rift::download_rift(&folder, &bid, &cookie, &|done, total| {
                        tx2.send(AsyncMsg::RiftStatus(format!(
                            "{} {} / {}",
                            tr(&lang2, "Descargando Rift…"),
                            mb(done),
                            mb(total)
                        )))
                        .ok();
                    })?;
                    tx.send(AsyncMsg::RiftStatus(tr(&lang_c, "Rift descargado.")))
                        .ok();
                    tx.send(AsyncMsg::RiftDone(())).ok();
                    return Ok(());
                }
                let delivery = meta_auth::delivery_token(&token)?;
                // Nombres oficiales: carpeta por título, APK y datos por paquete.
                // Rift (ZIP sin APK): todo a la raíz.
                let folder = game_folder(&app_c.name);
                let apk = apk_name(&plan.package);
                let pkg = plan.package.trim().to_string();
                let obb = if pkg.is_empty() { "obb".into() } else { pkg };
                let mut files = plan.files;
                files.extend(extra);
                let apk_plan = files.iter().any(|f| f.name == "base.apk");
                std::fs::create_dir_all(&folder).ok();
                if apk_plan {
                    std::fs::create_dir_all(folder.join(&obb)).ok();
                }
                oculusdb::save_json(
                    &folder.join(format!("{}.json", app_c.id)),
                    &to_store_app(&app_c),
                );
                for f in &files {
                    let mut name = std::path::Path::new(&f.name)
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("")
                        .to_string();
                    if name.is_empty() || name == "." || name == ".." {
                        continue;
                    }
                    if name == "base.apk" {
                        name = apk.clone();
                    }
                    let url = meta_auth::file_url(f, &delivery)?;
                    let dest = if !apk_plan || name.to_lowercase().ends_with(".apk") {
                        folder.join(&name)
                    } else {
                        folder.join(&obb).join(&name)
                    };
                    let jid = dm.add(&dm, format!("{} · {name}", plan.name), url, dest);
                    tx.send(AsyncMsg::JobAdded {
                        app: app_c.id.clone(),
                        job: jid,
                    })
                    .ok();
                }
                Ok(())
            })();
            if let Err(e) = r {
                tx.send(AsyncMsg::DownloadFailed(e)).ok();
            }
        });
    }

    pub(crate) fn poll(&mut self, ctx: &egui::Context) {
        let lang = self.lang.clone();
        while let Ok(msg) = self.rx.try_recv() {
            match msg {
                AsyncMsg::Search(r) => {
                    // Sin Rift en la Tienda: solo Quest/descargables.
                    self.results = r.into_iter().filter(|a| a.platform != "rift").collect();
                    self.searching = false;
                }
                AsyncMsg::Sync(r) => match r {
                    Ok(page) => {
                        let n = page.games.len();
                        self.apply_sync(page);
                        // Sync parcial (primera página): completa solo vía pedidos.
                        if n > 0 {
                            let pre = self.pre_sync_owned;
                            if n < pre || (pre == 0 && n >= 9) {
                                if crate::browser::orders_supported() {
                                    crate::meta_auth::note(
                                        "sync",
                                        &format!("parcial {n}/{pre}: encadenando pedidos"),
                                    );
                                    self.status = tr(&lang, "Sync parcial, completando vía web…");
                                    self.do_import_orders();
                                } else {
                                    crate::meta_auth::note(
                                        "sync",
                                        &format!("parcial {n}/{pre}: sin navegador compatible"),
                                    );
                                    self.status = tr(
                                        &lang,
                                        "Biblioteca parcial: no se encontró un navegador compatible para importar pedidos.",
                                    );
                                }
                            }
                        }
                    }
                    Err(e) => {
                        self.syncing = false;
                        crate::meta_auth::note(
                            "sync",
                            &format!(
                                "fallo: {}",
                                e.to_string().chars().take(160).collect::<String>()
                            ),
                        );
                        // Ante el 500 no se reintenta solo: botón parpadeante de bypass.
                        if e.is_http_500() {
                            crate::meta_auth::note("biblioteca", "500 en sync; mostrando bypass");
                            self.bypass_500 = true;
                            self.status = tr(&lang, "Error 500, pulsa aquí para bypass");
                        } else {
                            self.status = format!(
                                "{}: {}",
                                tr(&lang, "Error sincronizando"),
                                e.to_string().chars().take(160).collect::<String>()
                            );
                        }
                    }
                },
                AsyncMsg::ImportProgress(games) => {
                    Self::insert_import_games(&games);
                    self.refresh_library();
                    self.status = format!(
                        "{} {}",
                        tr(&lang, "Importando pedidos…"),
                        self.library.len()
                    );
                }
                AsyncMsg::ImportOrders(r) => match r {
                    Ok(games) => {
                        if games.is_empty() {
                            self.syncing = false;
                            self.status = tr(&lang, "Sin juegos capturados");
                            crate::meta_auth::note("pedidos", "captura vacía al importar");
                        } else {
                            self.status.clear();
                            self.apply_import_orders(games)
                        }
                    }
                    Err(e) => {
                        self.syncing = false;
                        self.status = format!(
                            "{}: {}",
                            tr(&lang, "Error importando"),
                            e.to_string().chars().take(120).collect::<String>()
                        );
                        crate::meta_auth::note(
                            "pedidos",
                            &format!(
                                "fallo: {}",
                                e.to_string().chars().take(160).collect::<String>()
                            ),
                        );
                    }
                },
                AsyncMsg::RiftStatus(s) => {
                    self.status = s;
                }
                AsyncMsg::RiftDone(()) => {
                    self.refresh_library();
                }
                AsyncMsg::PlatformDone((added, removed)) => {
                    self.verifying = false;
                    self.refresh_library();
                    self.ensure_covers();
                    if added + removed > 0 {
                        let mut msg = format!("{} +{added}", tr(&lang, "Verificado:"));
                        if removed > 0 {
                            msg.push_str(&format!(" -{removed} Rift"));
                        }
                        self.status = msg;
                    }
                    if self.verify_pending {
                        self.verify_pending = false;
                        self.verify_platforms();
                    }
                }
                AsyncMsg::Plan(id, r) => {
                    self.plan_pending = false;
                    match r {
                        Ok(p) => {
                            // Rellena el paquete en biblioteca si falta (importados de pedidos).
                            if !p.package.is_empty() {
                                if let Some(pa) = self.plan_app.clone() {
                                    if let Some(mut row) =
                                        store::library_all().into_iter().find(|x| x.id == pa.id)
                                    {
                                        if row.package.is_empty() {
                                            row.package = p.package.clone();
                                            store::library_add(&row);
                                            self.refresh_library();
                                        }
                                    }
                                }
                            }
                            // Base única: requeridos + opcionales no-idioma.
                            // Cada idioma: un paquete global (textos + audio).
                            // Se omiten los archivos de idioma ya incluidos en la base.
                            let mut base = p.files;
                            // Nombres opcionales al log (diagnóstico de packs).
                            crate::meta_auth::note(
                                "plan",
                                &format!(
                                    "opcionales: {}",
                                    p.optional
                                        .iter()
                                        .map(|f| f.name.clone())
                                        .collect::<Vec<_>>()
                                        .join(", ")
                                        .chars()
                                        .take(500)
                                        .collect::<String>()
                                ),
                            );
                            for f in p.optional.iter().filter(|f| !is_lang_file(&f.name)) {
                                base.push(f.clone());
                            }
                            // Solo se omiten opcionales con el mismo nombre que la base.
                            // (El dedupe por idioma+tipo+tamaño escondía packs distintos
                            // con igual tamaño, p. ej. audios por idioma.)
                            let mut base_names: std::collections::HashSet<String> =
                                std::collections::HashSet::new();
                            for f in &base {
                                base_names.insert(f.name.clone());
                            }
                            let mut order: Vec<String> = vec![];
                            let mut map: HashMap<String, Vec<meta_auth::PlanFile>> = HashMap::new();
                            for f in p.optional.into_iter().filter(|f| is_lang_file(&f.name)) {
                                let Some(key) = lang_detect(&f.name) else {
                                    // Localización compartida: parte de la base.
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
                            if let Some(app) = self.plan_app.clone().filter(|a| a.id == id) {
                                let _ = app;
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
                        Err(e) => {
                            self.plan_dlg = None;
                            self.status =
                                format!("{}: {}", tr(&lang, "Error preparando la descarga"), e);
                            crate::meta_auth::note(
                                "plan",
                                &format!(
                                    "error: {}",
                                    e.to_string().chars().take(160).collect::<String>()
                                ),
                            );
                        }
                    }
                    let _ = id;
                }
                AsyncMsg::Cover(id, bytes) => self.load_cover(ctx, &id, &bytes),
                AsyncMsg::JobAdded { app, job } => {
                    self.game_jobs.entry(app).or_default().push(job);
                }
                AsyncMsg::DownloadFailed(e) => {
                    // Error de plan/token/URL al preparar la descarga:
                    // se queda visible en la barra de estado.
                    self.plan_dlg = None;
                    self.status = format!(
                        "{}: {}",
                        tr(&lang, "Error al descargar"),
                        e.to_string().chars().take(160).collect::<String>()
                    );
                    crate::meta_auth::note(
                        "descarga",
                        &format!(
                            "error al preparar: {}",
                            e.to_string().chars().take(160).collect::<String>()
                        ),
                    );
                }
                AsyncMsg::Linked(r) => match r {
                    Ok(alias) => {
                        self.linking = false;
                        if !alias.is_empty() {
                            store::set_setting("meta_name", &alias);
                            self.account = alias;
                        }
                        self.do_sync();
                    }
                    Err(e) => {
                        self.linking = false;
                        self.status = format!(
                            "{}: {}",
                            tr(&lang, "Error al vincular"),
                            e.to_string().chars().take(120).collect::<String>()
                        );
                    }
                },
            }
        }
        // Refresco periódico mientras hay trabajo de fondo: los datos que
        // llegan (precio, tamaño, plataforma) se ven sin consultar la BD en
        // cada frame.
        if (self.syncing || self.verifying)
            && self.last_refresh.elapsed() >= std::time::Duration::from_millis(700)
        {
            self.last_refresh = std::time::Instant::now();
            self.refresh_library();
        }
        // Portadas ya en disco: solo al cambiar la biblioteca, no cada frame.
        if self.covers_scan {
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
        // Descargas activas + aviso del primer fallo de cada trabajo: el
        // detalle completo queda en la página de Descargas.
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
                    tr(&lang, "Error al descargar"),
                    j.name,
                    j.error
                );
            }
        }
        if active || self.searching || self.syncing || self.linking || self.verifying {
            ctx.request_repaint();
        }
    }
}
