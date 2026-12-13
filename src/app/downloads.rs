//! Downloads: plan dialog and job startup.

use crate::app::App;
use crate::error::{QdError, QdResult};
use crate::lang::tr;
use crate::model::{apk_name, game_folder, mb, to_store_app, AsyncMsg};
use crate::{meta_auth, oculusdb, store};

impl App {
    pub(crate) fn open_download_dialog(&mut self, app: store::Game) {
        if !self.tasks.plan.start() {
            self.status = tr(&self.lang, "A download is being prepared, wait…");
            return;
        }
        let tx = self.tx.clone();
        let id = app.id.clone();
        std::thread::spawn(move || {
            let r = (|| -> QdResult<meta_auth::Plan> {
                let token = meta_auth::profile_token()?;
                // Without entitlement, the CDN returns 404 and the failure looked silent.
                let uid = store::get(store::Setting::MetaUserId);
                if !uid.is_empty() {
                    if let Some(false) = meta_auth::item_entitlement(&token, &uid, &id) {
                        return Err(QdError::NotEntitled);
                    }
                }
                meta_auth::plan(&token, &id)
            })();
            tx.send(AsyncMsg::Plan(id, r)).ok();
        });
        // stores the app for when the plan arrives (without opening the detail card)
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
                    tx.send(AsyncMsg::RiftStatus(tr(&lang_c, "Connecting to Meta…")))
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
                            tr(&lang2, "Downloading Rift…"),
                            mb(done),
                            mb(total)
                        )))
                        .ok();
                    })?;
                    tx.send(AsyncMsg::RiftStatus(tr(&lang_c, "Rift downloaded.")))
                        .ok();
                    tx.send(AsyncMsg::RiftDone(())).ok();
                    return Ok(());
                }
                let delivery = meta_auth::delivery_token(&token)?;
                // Official names: folder by title, APK and data by package.
                // Rift (ZIP without APK): everything at the root.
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
}
