//! Diagnostic probes invoked with `--probe-*`.

use crate::error::QdResult;

pub(crate) fn handle() -> bool {
    if std::env::args().any(|a| a == "--probe-browser") {
        match crate::browser::detect() {
            crate::browser::DefaultBrowser::Chromium(exe) => println!("PROBE Chromium {exe}"),
            crate::browser::DefaultBrowser::Firefox(exe) => println!("PROBE Firefox {exe}"),
            crate::browser::DefaultBrowser::Other => println!("PROBE Other"),
        }
        println!("PROBE base {}", crate::store::portable_base().display());
        println!("PROBE data {}", crate::store::app_dir().display());
        println!("PROBE cache {}", crate::store::covers_dir().display());
        println!("PROBE state {}", crate::store::state_root().display());
        println!("PROBE downloads {}", crate::store::download_dir().display());
        return true;
    }
    if std::env::args().any(|a| a == "--probe-keyring") {
        println!("PROBE keyring {}", crate::meta_auth::keyring_probe());
        return true;
    }
    if std::env::args().any(|a| a == "--probe-db") {
        println!(
            "PROBE db path={}",
            crate::store::app_dir().join("data.db").display()
        );
        match crate::store::db_info() {
            Ok(i) => println!(
                "PROBE db version={} games={} downloads={} settings={}",
                i.version, i.games, i.downloads, i.settings
            ),
            Err(e) => println!("PROBE db ERR {e}"),
        }
        return true;
    }
    if std::env::args().any(|a| a == "--probe-server") {
        let s = crate::server::toggle();
        println!(
            "PROBE srv running={} {}:{} token={} err={}",
            s.running,
            s.ip,
            crate::server::PORT,
            s.token,
            s.error
        );
        std::thread::sleep(std::time::Duration::from_secs(90));
        return true;
    }
    if let Some(a) = std::env::args().find(|x| x.starts_with("--probe-rift=")) {
        let appid = a["--probe-rift=".len()..].to_string();
        let token = match crate::meta_auth::profile_token() {
            Ok(t) => t,
            Err(e) => {
                println!("PROBE rift ERR token: {e}");
                return true;
            }
        };
        let plan = match crate::meta_auth::plan(&token, &appid) {
            Ok(p) => p,
            Err(e) => {
                println!("PROBE rift ERR plan: {e}");
                return true;
            }
        };
        let bid = plan.files.first().map(|f| f.id.clone()).unwrap_or_default();
        println!("PROBE rift {rift} bid={bid}", rift = plan.rift);
        let cookie = match crate::websess::rift_session() {
            Ok(c) => c,
            Err(e) => {
                println!("PROBE rift ERR session: {e}");
                return true;
            }
        };
        println!("PROBE rift cookies_len={}", cookie.len());
        // Does the CDN authorize the web session? First with QD, then with the browser.
        let mani =
            format!("https://securecdn.oculus.com/binaries/download/?id={bid}&get_manifest=1");
        let http = match reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(45))
            .build()
        {
            Ok(h) => h,
            Err(e) => {
                println!("PROBE rift ERR http: {e}");
                return true;
            }
        };
        match http.get(&mani).header("Cookie", &cookie).send() {
            Ok(r) => {
                let st = r.status().as_u16();
                let b = r.bytes().map(|x| x.to_vec()).unwrap_or_default();
                println!(
                    "PROBE rift QD-direct: HTTP {st} len={} head={:?}",
                    b.len(),
                    String::from_utf8_lossy(&b[..b.len().min(60)]).to_string()
                );
            }
            Err(e) => println!("PROBE rift QD-direct: ERR {e}"),
        }
        // And with the browser itself (same TLS + session cookies).
        let port = {
            let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap().port()
        };
        let profile = crate::websess::web_profile();
        let exe = match crate::browser::detect() {
            crate::browser::DefaultBrowser::Chromium(exe) => exe,
            _ => {
                println!("PROBE rift browser: no chromium");
                return true;
            }
        };
        match crate::browser::launch_chromium_headless(
            &exe,
            port,
            &profile,
            "https://www.meta.com/my/orders/?order_type=digital_products&timeFilter=ALL_TIME",
        ) {
            Ok(mut child) => {
                match crate::websess::browser_get_status(port, &mani, 60) {
                    Ok(s) => println!("PROBE rift browser: {s}"),
                    Err(e) => println!("PROBE rift browser: ERR {e}"),
                }
                let _ = child.kill();
                let _ = child.wait();
            }
            Err(e) => println!("PROBE rift browser: ERR launch: {e}"),
        }
        return true;
    }
    if std::env::args().any(|a| a == "--probe-cookies") {
        let port = {
            let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap().port()
        };
        let profile = crate::websess::web_profile();
        let exe = match crate::browser::detect() {
            crate::browser::DefaultBrowser::Chromium(exe) => exe,
            _ => {
                println!("PROBE cookies ERR no chromium");
                return true;
            }
        };
        let mut child = match crate::browser::launch_chromium_headless(
            &exe,
            port,
            &profile,
            "https://www.meta.com/my/orders/?order_type=digital_products&timeFilter=ALL_TIME",
        ) {
            Ok(c) => c,
            Err(e) => {
                println!("PROBE cookies ERR launch: {e}");
                return true;
            }
        };
        match crate::websess::cookie_names(port) {
            Ok(n) => println!("PROBE cookies={n:?}"),
            Err(e) => println!("PROBE cookies ERR {e}"),
        }
        let _ = child.kill();
        let _ = child.wait();
        return true;
    }
    if let Some(a) = std::env::args().find(|x| x.starts_with("--probe-q=")) {
        let p = a
            .split_once('=')
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        let (doc, vars) = p.split_once(',').unwrap_or(("", ""));
        match (|| -> QdResult<()> {
            let token = crate::meta_auth::profile_token()?;
            let v = crate::meta_auth::query(&token, doc, vars, "probe")?;
            let s = serde_json::to_string(&v).unwrap_or_default();
            println!("PROBE q len={}", s.len());
            println!("{}", s.chars().take(3000).collect::<String>());
            Ok(())
        })() {
            Ok(()) => {}
            Err(e) => println!("PROBE q ERR {e}"),
        }
        return true;
    }
    if let Some(a) = std::env::args().find(|x| x.starts_with("--probe-plan2=")) {
        let app = a
            .split_once('=')
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        match (|| -> QdResult<()> {
            let token = crate::meta_auth::profile_token()?;
            let vars = serde_json::json!({ "itemId": app, "hmdType": "EUREKA" }).to_string();
            let item = crate::meta_auth::query(&token, "6549406941839522", &vars, "listing")?
                .get("data")
                .and_then(|d| d.get("item"))
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let bin = item
                .get("latest_supported_binary")
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            let keys: Vec<String> = bin
                .as_object()
                .map(|o| o.keys().cloned().collect())
                .unwrap_or_default();
            println!("PROBE bin keys={keys:?}");
            let sid = bin.get("id").and_then(|v| v.as_str()).unwrap_or("");
            let vars = serde_json::json!({ "binaryID": sid }).to_string();
            let detail = crate::meta_auth::query(&token, "4734929166632773", &vars, "detail")?
                .get("data")
                .and_then(|d| d.get("node"))
                .cloned()
                .unwrap_or(serde_json::Value::Null);
            for k in ["obb_binary", "asset_files"] {
                println!(
                    "PROBE {k}={}",
                    detail
                        .get(k)
                        .map(|v| {
                            let s = serde_json::to_string(v).unwrap_or_default();
                            s.chars().take(600).collect::<String>()
                        })
                        .unwrap_or_default()
                );
            }
            if let Some(assets) = detail
                .get("asset_files")
                .and_then(|v| v.get("nodes"))
                .and_then(|v| v.as_array())
            {
                println!("PROBE assets_n={}", assets.len());
                for a in assets.iter().take(40) {
                    println!(
                        "  A {} req={} iap={} size={}",
                        a.get("file_name").and_then(|x| x.as_str()).unwrap_or("?"),
                        a.get("is_required")
                            .and_then(|x| x.as_bool())
                            .unwrap_or(true),
                        a.get("iap_item").is_some(),
                        a.get("size").and_then(|x| x.as_u64()).unwrap_or(0)
                    );
                }
            }
            Ok(())
        })() {
            Ok(()) => {}
            Err(e) => println!("PROBE plan2 ERR {e}"),
        }
        return true;
    }
    if let Some(a) = std::env::args().find(|x| x.starts_with("--probe-ent=")) {
        let app = a
            .split_once('=')
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        match crate::meta_auth::profile_token() {
            Ok(token) => {
                let uid = crate::store::get(crate::store::Setting::MetaUserId);
                println!(
                    "PROBE ent {app} uid_len={} => {:?}",
                    uid.len(),
                    crate::meta_auth::item_entitlement(&token, &uid, &app)
                );
            }
            Err(e) => println!("PROBE ent ERR token: {e}"),
        }
        return true;
    }
    if let Some(a) = std::env::args().find(|x| x.starts_with("--probe-plan=")) {
        let app = a
            .split_once('=')
            .map(|(_, v)| v.to_string())
            .unwrap_or_default();
        match (|| -> QdResult<()> {
            let token = crate::meta_auth::profile_token()?;
            let p = crate::meta_auth::plan(&token, &app)?;
            println!(
                "PROBE plan {} v{} files={}",
                p.name,
                p.version,
                p.files.len()
            );
            let delivery = crate::meta_auth::delivery_token(&token)?;
            let http = reqwest::blocking::Client::builder()
                .timeout(std::time::Duration::from_secs(25))
                .build()?;
            for f in &p.files {
                let url = crate::meta_auth::file_url(f, &delivery).unwrap_or_default();
                println!(
                    "  FILE {} size={} url={}",
                    f.name,
                    f.size,
                    url.chars().take(120).collect::<String>()
                );
                // Scope check: does the profile or the delivery token work?
                let base = url
                    .split_once('?')
                    .map(|(b, _)| b)
                    .unwrap_or("")
                    .to_string();
                let idq = url
                    .split_once("id=")
                    .map(|(_, q)| q.split('&').next().unwrap_or(""))
                    .unwrap_or("");
                let u_prof = format!("{base}?id={idq}&access_token={token}");
                let c_dl = http
                    .get(&url)
                    .header("Range", "bytes=0-1023")
                    .send()
                    .map(|r| r.status().as_u16())
                    .unwrap_or(0);
                let c_prof = http
                    .get(&u_prof)
                    .header("Range", "bytes=0-1023")
                    .send()
                    .map(|r| r.status().as_u16())
                    .unwrap_or(0);
                println!("  DLCHECK delivery={c_dl} profile={c_prof}");
                // Rift manifest (PCVR protocol).
                let u_mdl = format!("{base}?id={idq}&access_token={delivery}&get_manifest=1");
                let u_mpr = format!("{base}?id={idq}&access_token={token}&get_manifest=1");
                let m_dl = http
                    .get(&u_mdl)
                    .send()
                    .map(|r| {
                        (
                            r.status().as_u16(),
                            r.bytes().ok().map(|b| b.len()).unwrap_or(0),
                        )
                    })
                    .unwrap_or((0, 0));
                let m_pr = http
                    .get(&u_mpr)
                    .send()
                    .map(|r| {
                        (
                            r.status().as_u16(),
                            r.bytes().ok().map(|b| b.len()).unwrap_or(0),
                        )
                    })
                    .unwrap_or((0, 0));
                println!(
                    "  MANIFEST delivery={}:{} profile={}:{}",
                    m_dl.0, m_dl.1, m_pr.0, m_pr.1
                );
            }
            println!("PROBE optional={}", p.optional.len());
            for f in &p.optional {
                println!("  OPT {} size={} iap={}", f.name, f.size, f.iap);
            }
            Ok(())
        })() {
            Ok(()) => {}
            Err(e) => println!("PROBE plan ERR {e}"),
        }
        return true;
    }
    if std::env::args().any(|a| a == "--probe-lib") {
        let out = (|| -> QdResult<(String, String, Vec<crate::meta_auth::LibGame>)> {
            let token = crate::meta_auth::profile_token()?;
            crate::meta_auth::fetch_library(&token)
        })();
        match out {
            Ok((alias, uid, games)) => {
                println!("PROBE lib alias={alias} uid={uid} n={}", games.len());
                for g in games.iter().take(12) {
                    println!("  {} {}", g.id, g.name);
                }
            }
            Err(e) => println!("PROBE lib ERR {e}"),
        }
        return true;
    }
    if std::env::args().any(|a| a == "--probe-page") {
        let out = (|| -> QdResult<serde_json::Value> {
            let token = crate::meta_auth::profile_token()?;
            crate::meta_auth::query(&token, "4850747515044496", r#"{"first":200}"#, "page")
        })();
        match out {
            Ok(v) => {
                let d = v.get("data").cloned().unwrap_or(serde_json::Value::Null);
                let viewer = d.get("viewer").cloned().unwrap_or(serde_json::Value::Null);
                let ae = viewer
                    .get("active_entitlements")
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let keys: Vec<String> = ae
                    .as_object()
                    .map(|o| o.keys().cloned().collect())
                    .unwrap_or_default();
                println!("PROBE page keys={keys:?}");
                if let Some(pi) = ae.get("pageInfo") {
                    println!("PROBE pageInfo={pi}");
                }
                let n = ae
                    .get("nodes")
                    .and_then(|x| x.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                let e = ae
                    .get("edges")
                    .and_then(|x| x.as_array())
                    .map(|a| a.len())
                    .unwrap_or(0);
                println!("PROBE nodes={n} edges={e}");
            }
            Err(e) => println!("PROBE page ERR {e}"),
        }
        return true;
    }
    if std::env::args().any(|a| a == "--probe-orders") {
        // Opens a temporary Chromium and captures its traffic for 5 min.
        // The user logs in manually and opens the orders page.
        let port = {
            let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap().port()
        };
        let profile = std::env::temp_dir().join(format!("qd-probe-{}", std::process::id()));
        std::fs::create_dir_all(&profile).ok();
        let Ok(exe) = crate::meta_auth::edge_path() else {
            println!("PROBE orders: no Chrome, Chromium or Edge");
            return true;
        };
        let mut child = crate::browser::launch_chromium(
            &exe,
            port,
            &profile,
            "https://www.meta.com/my/orders/?order_type=digital_products&timeFilter=ALL_TIME",
        )
        .unwrap();
        println!("PROBE orders: sign in in the window and open your orders. Capturing for 5 min…");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        let http = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(3))
            .build()
            .unwrap();
        let mut ws_url = String::new();
        while ws_url.is_empty() && std::time::Instant::now() < deadline {
            if let Ok(r) = http
                .get(format!("http://127.0.0.1:{port}/json/list"))
                .send()
            {
                if let Ok(tabs) = r.json::<serde_json::Value>() {
                    if let Some(arr) = tabs.as_array() {
                        for t in arr {
                            if t.get("type").and_then(|x| x.as_str()) == Some("page") {
                                if let Some(u) =
                                    t.get("webSocketDebuggerUrl").and_then(|x| x.as_str())
                                {
                                    // ws://host:port/devtools/page/XYZ → path
                                    if let Some(p) = u.split(&format!(":{port}")).nth(1) {
                                        ws_url = p.to_string();
                                        break;
                                    }
                                }
                            }
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        if ws_url.is_empty() {
            println!("PROBE orders no tab");
        } else if let Ok(mut ws) = crate::browser::Ws::connect("127.0.0.1", port, &ws_url) {
            ws.stream
                .set_read_timeout(Some(std::time::Duration::from_secs(1)))
                .ok();
            ws.send_text(r#"{"id":1,"method":"Network.enable","params":{}}"#)
                .ok();
            let mut seen = std::collections::HashSet::new();
            loop {
                if std::time::Instant::now() > deadline || seen.len() >= 40 {
                    break;
                }
                let t = match ws.recv_text() {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else {
                    continue;
                };
                if v.get("method").and_then(|x| x.as_str()) != Some("Network.requestWillBeSent") {
                    continue;
                }
                let req = v
                    .get("params")
                    .and_then(|p| p.get("request"))
                    .cloned()
                    .unwrap_or(serde_json::Value::Null);
                let url = req.get("url").and_then(|x| x.as_str()).unwrap_or("");
                if !(url.contains("meta.com")
                    || url.contains("oculus.com")
                    || url.contains("facebook.com"))
                {
                    continue;
                }
                if url.ends_with(".js")
                    || url.ends_with(".css")
                    || url.contains("rsrc.php")
                    || url.contains("/ajax/bz")
                {
                    continue;
                }
                if !seen.insert(url.to_string()) {
                    continue;
                }
                let method = req.get("method").and_then(|x| x.as_str()).unwrap_or("");
                let post = req.get("postData").and_then(|x| x.as_str()).unwrap_or("");
                let post: String = post.chars().take(400).collect();
                println!("PROBE net {method} {}", &url[..url.len().min(220)]);
                if !post.is_empty() {
                    println!("PROBE post {post}");
                }
                if seen.len() >= 40 {
                    break;
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        std::fs::remove_dir_all(&profile).ok();
        println!("PROBE orders end");
        return true;
    }
    if std::env::args().any(|a| a == "--probe-orders2") {
        // Like probe-orders but also saves the response bodies (local).
        let port = {
            let s = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
            s.local_addr().unwrap().port()
        };
        let profile = std::env::temp_dir().join(format!("qd-probe2-{}", std::process::id()));
        std::fs::create_dir_all(&profile).ok();
        let Ok(exe) = crate::meta_auth::edge_path() else {
            println!("PROBE orders: no Chrome, Chromium or Edge");
            return true;
        };
        let mut child = crate::browser::launch_chromium(
            &exe,
            port,
            &profile,
            "https://www.meta.com/my/orders/?order_type=digital_products&timeFilter=ALL_TIME",
        )
        .unwrap();
        println!("PROBE orders2: sign in, open orders, wait 5 min…");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(300);
        let http = reqwest::blocking::Client::builder()
            .timeout(std::time::Duration::from_secs(3))
            .build()
            .unwrap();
        let mut ws_url = String::new();
        let mut ws_title = String::new();
        while ws_url.is_empty() && std::time::Instant::now() < deadline {
            if let Ok(r) = http
                .get(format!("http://127.0.0.1:{port}/json/list"))
                .send()
            {
                if let Ok(tabs) = r.json::<serde_json::Value>() {
                    if let Some(arr) = tabs.as_array() {
                        let mut best: Option<&serde_json::Value> = None;
                        for t in arr {
                            if t.get("type").and_then(|x| x.as_str()) != Some("page") {
                                continue;
                            }
                            let u = t.get("url").and_then(|x| x.as_str()).unwrap_or("");
                            if u.contains("orders")
                                || u.contains("meta.com/my")
                                || u.contains("oculus.com")
                            {
                                best = Some(t);
                                break;
                            }
                            best = Some(t);
                        }
                        if let Some(t) = best {
                            ws_title = t
                                .get("url")
                                .and_then(|x| x.as_str())
                                .unwrap_or("")
                                .to_string();
                            if let Some(u) = t.get("webSocketDebuggerUrl").and_then(|x| x.as_str())
                            {
                                if let Some(p) = u.split(&format!(":{port}")).nth(1) {
                                    ws_url = p.to_string();
                                }
                            }
                        }
                    }
                }
            }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
        println!("PROBE tab: {ws_title}");
        let outdir = std::env::temp_dir().join(format!("qd-orders-{}", std::process::id()));
        std::fs::create_dir_all(&outdir).ok();
        println!("PROBE saving to {}", outdir.display());
        if let Ok(mut ws) = crate::browser::Ws::connect("127.0.0.1", port, &ws_url) {
            ws.stream
                .set_read_timeout(Some(std::time::Duration::from_secs(1)))
                .ok();
            ws.send_text(r#"{"id":1,"method":"Network.enable","params":{}}"#)
                .ok();
            let mut id2url: std::collections::HashMap<String, String> =
                std::collections::HashMap::new();
            let mut get_id = 1000u32;
            let mut saved = 0u32;
            loop {
                if std::time::Instant::now() > deadline || saved >= 30 {
                    break;
                }
                let t = match ws.recv_text() {
                    Ok(t) => t,
                    Err(_) => continue,
                };
                let Ok(v) = serde_json::from_str::<serde_json::Value>(&t) else {
                    continue;
                };
                let method = v.get("method").and_then(|x| x.as_str()).unwrap_or("");
                let params = v.get("params").cloned().unwrap_or(serde_json::Value::Null);
                if method == "Network.requestWillBeSent" {
                    let rid = params
                        .get("requestId")
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    let url = params
                        .get("request")
                        .and_then(|r| r.get("url"))
                        .and_then(|x| x.as_str())
                        .unwrap_or("")
                        .to_string();
                    if (url.contains("meta.com/a/fl")
                        || url.contains("meta.com/api/graphql")
                        || url.contains("oculus.com"))
                        && !url.contains("rsrc.php")
                    {
                        id2url.insert(rid.clone(), url.clone());
                        // For the orders query: save the request body.
                        if url.contains("DollyAccountOrderHistory") || url.contains("api/graphql") {
                            let post = params
                                .get("request")
                                .and_then(|r| r.get("postData"))
                                .and_then(|x| x.as_str())
                                .unwrap_or("");
                            let post: String = post.chars().take(6000).collect();
                            if !post.is_empty() {
                                let n = saved + 1000;
                                let path = outdir.join(format!("req-{n}.txt"));
                                std::fs::write(&path, format!("{url}\n\n{post}")).ok();
                                println!("PROBE request {} ({} bytes)", path.display(), post.len());
                            }
                        }
                    }
                } else if method == "Network.loadingFinished" {
                    let rid = params
                        .get("requestId")
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    if let Some(url) = id2url.remove(rid) {
                        get_id += 1;
                        let gid = get_id;
                        ws.send_text(&format!(r#"{{"id":{gid},"method":"Network.getResponseBody","params":{{"requestId":"{rid}"}}}}"#)).ok();
                        let _ = url;
                    }
                } else if v.get("id").is_some() {
                    // Response to getResponseBody (or others).
                    if let Some(res) = v.get("result") {
                        if let Some(body) = res.get("body").and_then(|x| x.as_str()) {
                            saved += 1;
                            let path = outdir.join(format!("resp-{saved}.txt"));
                            std::fs::write(&path, body).ok();
                            println!("PROBE saved {} ({} bytes)", path.display(), body.len());
                        }
                    }
                }
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        std::fs::remove_dir_all(&profile).ok();
        println!("PROBE orders2 end");
        return true;
    }
    if std::env::args().any(|a| a == "--probe-sync") {
        let out = (|| -> QdResult<(String, String, Vec<crate::meta_auth::LibGame>)> {
            let token = crate::meta_auth::profile_token()?;
            crate::meta_auth::fetch_library(&token)
        })();
        match out {
            Ok((alias, uid, games)) => {
                println!(
                    "PROBE sync ok alias_len={} uid_len={} games={}",
                    alias.len(),
                    uid.len(),
                    games.len()
                );
                for g in games.iter().take(8) {
                    println!("PROBE game {} {}", g.id, g.name);
                }
            }
            Err(e) => println!("PROBE sync ERR {e}"),
        }
        return true;
    }
    false
}
