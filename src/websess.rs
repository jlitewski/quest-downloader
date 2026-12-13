//! Meta web session (meta.com) for the order history.
//!
//! The `active_entitlements` query (graph.oculus.com) returns 500 on
//! some accounts. Alternative: capture of the orders page with the
//! temporary browser (autoscroll), without saved sessions.

use std::time::{Duration, Instant};

use crate::browser::{Bidi, ChromiumEngine, Engine, NetworkBatch, NetworkBody, NetworkStats};
use crate::error::{QdError, QdResult};
use crate::lock::lock;

#[cfg(windows)]
use windows::Win32::Foundation::*;
#[cfg(windows)]
use windows::Win32::UI::WindowsAndMessaging::*;

const ORDERS_URL: &str =
    "https://www.meta.com/my/orders/?order_type=digital_products&timeFilter=ALL_TIME";

/// Persistent profile of the temporary browser: Meta recognizes the device and
/// does not ask for a code on every attempt. Lives in `data/` (not uploaded to GitHub).
pub fn web_profile() -> std::path::PathBuf {
    crate::store::app_dir().join("web-profile")
}

/// Order import uses CDP (Chromium) or BiDi (Firefox). Only if neither
/// is present is a warning shown; the message clarifies that linking does not fail.
fn needs_supported_browser() -> QdError {
    QdError::unsupported(crate::tr(
        &crate::cur_lang(),
        "No compatible browser found for importing purchase history (Chrome, Chromium, Edge or Firefox); your account link is unaffected.",
    ))
}

fn needs_chromium_rift() -> QdError {
    QdError::unsupported(crate::tr(
        &crate::cur_lang(),
        "Rift downloads need Chrome, Chromium or Edge. Firefox is not supported for this step.",
    ))
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use crate::browser::Bidi;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    fn pct(s: &str) -> String {
        let mut out = String::new();
        for b in s.bytes() {
            if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                out.push(b as char);
            } else {
                out.push_str(&format!("%{b:02X}"));
            }
        }
        out
    }

    /// `emit` must send only new entries: resending the full list
    /// on every notification did O(n²) work in the UI.
    #[test]
    fn emit_sends_only_new_games() {
        use std::cell::RefCell;
        let out = vec![
            ("1".to_string(), "A".to_string(), String::new()),
            ("2".to_string(), "B".to_string(), String::new()),
        ];
        let got = RefCell::new(Vec::new());
        let mut sent = 0usize;
        let sink = |v: Vec<(String, String, String)>| got.borrow_mut().push(v);
        emit(&out[..1], &mut sent, &sink);
        emit(&out, &mut sent, &sink);
        emit(&out, &mut sent, &sink);
        let got = got.into_inner();
        assert_eq!(got.len(), 2, "only two notifications with updates");
        assert_eq!(got[0].len(), 1);
        assert_eq!(got[1].len(), 1);
        assert_eq!(got[1][0].0, "2");
        assert_eq!(sent, 2);
    }

    /// The Firefox/BiDi path must be able to evaluate JS and extract orders from the DOM.
    ///
    /// `cargo test firefox_bidi_extracts_orders -- --ignored --test-threads=1`
    #[test]
    #[ignore = "opens Firefox headless"]
    fn firefox_bidi_extracts_orders() {
        let Some(exe) = crate::browser::firefox_path() else {
            eprintln!("Firefox not available; test skipped");
            return;
        };
        let profile = std::env::temp_dir().join(format!("qd-ff-orders-{}", std::process::id()));
        std::fs::create_dir_all(&profile).unwrap();
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let html = r#"<pre>{"status":"COMPLETED","app_store_item":{"__typename":"XSHOCApplication","id":"12345","display_name":"Test Game","icon_image":{"uri":"https://example.com/c.jpg"}}}</pre>"#;
        let url = format!("data:text/html,{}", pct(html));
        let mut child =
            crate::browser::launch_firefox_url(&exe, port, &profile, &url, true).unwrap();
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut bidi = Bidi::connect(port, deadline).expect("BiDi");
        let _ = bidi.navigate(&url);

        let mut out = vec![];
        let mut wait = Instant::now();
        loop {
            let mut eval = |expr: &str| bidi.eval_string(expr);
            dom_extract_with(&mut eval, &mut out);
            if !out.is_empty() || wait.elapsed() > Duration::from_secs(8) {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
            wait = Instant::now();
        }
        assert_eq!(bidi.eval("40+2").ok(), Some(serde_json::json!(42)));

        let _ = child.kill();
        let _ = child.wait();
        std::fs::remove_dir_all(&profile).ok();
        assert!(
            out.iter()
                .any(|(id, name, _)| id == "12345" && name == "Test Game"),
            "orders extracted: {out:?}"
        );
    }

    /// One order = only complete games; refunds and DLCs are discarded.
    #[test]
    fn parse_orders_keeps_only_completed_apps() {
        let body = r#"{"data":{"node":{"orders_rmas_and_subscriptions":{"edges":[
            {"node":{"status":"COMPLETED","app_store_item":{"__typename":"XSHOCApplication","id":"1","display_name":"Game","icon_image":{"uri":"u"}}}},
            {"node":{"status":"REFUNDED","app_store_item":{"__typename":"XSHOCApplication","id":"2","display_name":"Refunded"}}},
            {"node":{"status":"COMPLETED","app_store_item":{"__typename":"DLC","id":"3","display_name":"DLC"}}}
        ]}}}}"#;
        let mut out = vec![];
        parse_orders(body, &mut out);
        assert_eq!(
            out,
            vec![("1".to_string(), "Game".to_string(), "u".to_string())]
        );
    }

    const ORDER_HTML: &str = r#"<html><body><p>Order #</p><pre>{"status":"COMPLETED","app_store_item":{"__typename":"XSHOCApplication","id":"12345","display_name":"Test Game","icon_image":{"uri":"https://example.com/c.jpg"}}}</pre></body></html>"#;
    const ORDER_JSON: &str = r#"{"data":{"node":{"orders_rmas_and_subscriptions":{"edges":[{"node":{"status":"COMPLETED","app_store_item":{"__typename":"XSHOCApplication","id":"54321","display_name":"CDP Game","icon_image":{"uri":"https://example.com/d.jpg"}}}}]}}}}"#;

    /// Minimal local server: orders HTML and an `api/graphql` response.
    fn serve_orders() -> (u16, std::sync::Arc<std::sync::atomic::AtomicBool>) {
        let listener = TcpListener::bind("127.0.0.1:0").expect("port");
        let port = listener.local_addr().expect("addr").port();
        listener.set_nonblocking(true).ok();
        let stop = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let stop_th = stop.clone();
        std::thread::spawn(move || {
            use std::io::{Read, Write};
            while !stop_th.load(std::sync::atomic::Ordering::Relaxed) {
                match listener.accept() {
                    Ok((mut s, _)) => {
                        s.set_read_timeout(Some(Duration::from_millis(300))).ok();
                        let mut buf = [0u8; 2048];
                        let n = s.read(&mut buf).unwrap_or(0);
                        let req = String::from_utf8_lossy(&buf[..n]);
                        let (body, ct) = if req.starts_with("GET /api/graphql") {
                            (ORDER_JSON, "application/json")
                        } else {
                            (ORDER_HTML, "text/html")
                        };
                        let resp = format!(
                            "HTTP/1.1 200 OK\r\nContent-Type: {ct}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                            body.len()
                        );
                        s.write_all(resp.as_bytes()).ok();
                    }
                    Err(_) => std::thread::sleep(Duration::from_millis(20)),
                }
            }
        });
        (port, stop)
    }

    /// Chromium/CDP: eval, embedded DOM and network capture (`api/graphql`).
    ///
    /// `cargo test chromium_cdp_extracts_orders -- --ignored --test-threads=1`
    #[test]
    #[ignore = "launches Chromium headless"]
    fn chromium_cdp_extracts_orders() {
        let Some(exe) = crate::browser::chromium_path() else {
            eprintln!("Chromium not installed; test skipped");
            return;
        };
        let (web_port, stop) = serve_orders();
        let profile = std::env::temp_dir().join(format!("qd-cdp-orders-{}", std::process::id()));
        std::fs::create_dir_all(&profile).unwrap();
        let debug_port = {
            let l = TcpListener::bind("127.0.0.1:0").unwrap();
            l.local_addr().unwrap().port()
        };
        let url = format!("http://127.0.0.1:{web_port}/meta.com/my/orders");
        let mut child = crate::browser::launch_chromium_headless(&exe, debug_port, &profile, &url)
            .expect("launch Chromium");
        let deadline = Instant::now() + Duration::from_secs(20);
        let mut engine = ChromiumEngine::connect(debug_port, deadline).expect("CDP");
        let _ = engine.navigate(&url);

        let mut out = vec![];
        let started = Instant::now();
        loop {
            dom_extract(&mut engine, &mut out);
            if !out.is_empty() || started.elapsed() > Duration::from_secs(8) {
                break;
            }
            std::thread::sleep(Duration::from_millis(300));
        }
        assert_eq!(engine.eval("40+2").ok(), Some(serde_json::json!(42)));

        engine.network_enable().expect("Network.enable");
        let api = format!("http://127.0.0.1:{web_port}/api/graphql");
        engine.navigate(&api).expect("navigate API");
        let batch = engine.network_pump(5);
        let mut net = vec![];
        for NetworkBody { body, .. } in batch.bodies {
            parse_orders(&body, &mut net);
        }

        let _ = child.kill();
        let _ = child.wait();
        stop.store(true, std::sync::atomic::Ordering::Relaxed);
        std::fs::remove_dir_all(&profile).ok();
        assert!(
            out.iter()
                .any(|(id, name, _)| id == "12345" && name == "Test Game"),
            "DOM: {out:?}"
        );
        assert!(
            net.iter()
                .any(|(id, name, _)| id == "54321" && name == "CDP Game"),
            "network: {net:?}"
        );
    }

    struct FakeEngine {
        navigated: Vec<String>,
    }

    impl Engine for FakeEngine {
        fn navigate(&mut self, url: &str) -> QdResult<()> {
            self.navigated.push(url.to_string());
            Ok(())
        }

        fn eval(&mut self, expression: &str) -> QdResult<serde_json::Value> {
            if expression.contains("document.body.innerText") {
                return Ok(serde_json::Value::String("Order #".into()));
            }
            if expression.contains("document.documentElement.innerHTML") {
                return Ok(serde_json::Value::String(
                    r#"[["COMPLETED","XSHOCApplication","12345","Test Game","https://example.com/c.jpg"]]"#
                        .into(),
                ));
            }
            Ok(serde_json::Value::Null)
        }
    }

    /// The unified capture works without a real browser: fake engine + DOM.
    #[test]
    fn capture_orders_extracts_dom_orders() {
        let mut engine = FakeEngine { navigated: vec![] };
        let got = std::cell::RefCell::new(Vec::new());
        let sink = |v: Vec<(String, String, String)>| got.borrow_mut().extend(v);
        let opts = CaptureOptions {
            scroll_iters: 1,
            scroll_steps: 1,
            scroll_sleep: Duration::ZERO,
            network_pump: Duration::ZERO,
            quiet_limit: 1,
        };

        let out = capture_orders(
            &mut engine,
            0,
            &sink,
            Instant::now() + Duration::from_secs(5),
            &opts,
        )
        .expect("capture");

        assert_eq!(
            out,
            vec![(
                "12345".to_string(),
                "Test Game".to_string(),
                "https://example.com/c.jpg".to_string()
            )]
        );
        assert_eq!(engine.navigated, vec![ORDERS_URL.to_string()]);
        assert_eq!(got.into_inner().len(), 1, "a single progress notification");
    }
}

fn pct_decode(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let b = s.as_bytes();
    let mut i = 0;
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hexv(b[i + 1]), hexv(b[i + 2])) {
                out.push((h * 16 + l) as char);
                i += 3;
                continue;
            }
        }
        if b[i] == b'+' {
            out.push(' ');
        } else {
            out.push(b[i] as char);
        }
        i += 1;
    }
    out
}

fn hexv(c: u8) -> Option<u8> {
    match c {
        b'0'..=b'9' => Some(c - b'0'),
        b'a'..=b'f' => Some(c - b'a' + 10),
        b'A'..=b'F' => Some(c - b'A' + 10),
        _ => None,
    }
}

fn pct_encode(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Worker with a pristine fetch (the page's fetch is intercepted by Meta).
/// No double quotes or backslashes: injected inside quotes without escaping.
const WORKER_CODE: &str = "onmessage=async e=>{try{const r=await fetch('https://www.meta.com/api/graphql/',{method:'POST',headers:{'Content-Type':'application/x-www-form-urlencoded'},credentials:'include',body:e.data});postMessage('HTTP'+r.status+' '+(await r.text()))}catch(x){postMessage('JSERR:'+x)}}";
const RUN_JS: &str = "(async()=>{try{const w=new Worker(URL.createObjectURL(new Blob([window.__qd_code],{type:'text/javascript'})));const t=await new Promise((res,rej)=>{w.onmessage=m=>res(m.data);w.onerror=x=>rej(x);w.postMessage(window.__qd_b)});w.terminate();return String(t).slice(0,2000000)}catch(e){return 'JSERR:'+e}})()";

/// Paginates the orders query with fetch in the page itself (its session already
/// works): complete in seconds, without relying on scroll.
fn fetch_pages(engine: &mut dyn Engine, post: &str, out: &mut Vec<(String, String, String)>) {
    let mut pairs: Vec<(String, String)> = vec![];
    for kv in post.split('&') {
        if let Some((k, v)) = kv.split_once('=') {
            pairs.push((pct_decode(k), pct_decode(v)));
        }
    }
    let vi = match pairs.iter().position(|(k, _)| k == "variables") {
        Some(i) => i,
        None => {
            crate::meta_auth::note("orders", "fetch: no variables in the query");
            return;
        }
    };
    let mut vars: serde_json::Value = match serde_json::from_str(&pairs[vi].1) {
        Ok(v) => v,
        Err(_) => {
            crate::meta_auth::note("orders", "fetch: broken variables (postData truncated?)");
            return;
        }
    };
    if let Some(o) = vars.as_object_mut() {
        o.insert("first".into(), serde_json::json!(20));
    }
    let mut cursor: Option<String> = None;
    let mut seen_c = std::collections::HashSet::new();
    if let Some(o) = vars.as_object_mut() {
        let keys: Vec<String> = o.keys().cloned().collect();
        crate::meta_auth::note("orders", &format!("fetch vars: {}", keys.join(",")));
    }
    for page in 0..60 {
        if !seen_c.insert(cursor.clone()) {
            crate::meta_auth::note("orders", &format!("fetch page {page}: repeated cursor"));
            break;
        }
        if let Some(o) = vars.as_object_mut() {
            o.insert(
                "cursor".into(),
                cursor
                    .clone()
                    .map(serde_json::Value::String)
                    .unwrap_or(serde_json::Value::Null),
            );
        }
        let body = pairs
            .iter()
            .map(|(k, v)| {
                let val = if k == "variables" {
                    serde_json::to_string(&vars).unwrap_or_default()
                } else {
                    v.clone()
                };
                format!("{}={}", pct_encode(k), pct_encode(&val))
            })
            .collect::<Vec<_>>()
            .join("&");
        // The body is already encoded: no quotes or backslashes, safe injection.
        if page == 0 {
            engine.eval_string(&["window.__qd_code=\"", WORKER_CODE, "\""].concat());
        }
        engine.eval_string(&["window.__qd_b=\"", &body, "\""].concat());
        let text = engine.eval_async(RUN_JS);
        if text.is_empty() {
            crate::meta_auth::note("orders", &format!("fetch page {page}: empty"));
            break;
        }
        if text.starts_with("JSERR") {
            crate::meta_auth::note(
                "orders",
                &format!(
                    "fetch page {page}: {}",
                    text.chars().take(160).collect::<String>()
                ),
            );
            break;
        }
        let body = match text.find('{') {
            Some(i) => &text[i..],
            None => {
                crate::meta_auth::note("orders", &format!("fetch page {page}: no JSON"));
                break;
            }
        };
        let before = out.len();
        parse_orders(body, out);
        let v: serde_json::Value = serde_json::from_str(body).unwrap_or(serde_json::Value::Null);
        let ecount = v
            .pointer("/data/node/orders_rmas_and_subscriptions/edges")
            .and_then(|e| e.as_array())
            .map(|e| e.len())
            .unwrap_or(0);
        if page == 0 {
            let p = crate::store::app_dir().join("orders-fetch0.json");
            if let Some(pp) = p.parent() {
                std::fs::create_dir_all(pp).ok();
            }
            std::fs::write(&p, body).ok();
        }
        crate::meta_auth::note(
            "orders",
            &format!("fetch page {page}: {} games ({ecount} edges)", out.len()),
        );
        let edges = v
            .pointer("/data/node/orders_rmas_and_subscriptions/edges")
            .and_then(|e| e.as_array());
        let mut next: Option<String> = None;
        if let Some(edges) = edges {
            if edges.is_empty() {
                break;
            }
            next = edges
                .last()
                .and_then(|e| e.get("cursor"))
                .and_then(|x| x.as_str())
                .map(|s| s.to_string());
        }
        if out.len() == before {
            crate::meta_auth::note("orders", &format!("fetch page {page}: no new items"));
        }
        match next {
            Some(c) => cursor = Some(c),
            None => break,
        }
        if out.len() >= 2000 {
            break;
        }
    }
}

/// Small window in the corner (no focus): it must remain visible on screen,
/// otherwise the system suspends pagination.
#[cfg(windows)]
fn hide_pid(pid: u32) {
    struct Ctx {
        pid: u32,
        hwnd: isize,
    }
    unsafe extern "system" fn cb(hwnd: HWND, lp: LPARAM) -> BOOL {
        let ctx = &mut *(lp.0 as *mut Ctx);
        let mut wpid = 0u32;
        GetWindowThreadProcessId(hwnd, Some(&mut wpid));
        let no_owner = GetWindow(hwnd, GW_OWNER)
            .map(|h| h == HWND(std::ptr::null_mut()))
            .unwrap_or(true);
        if wpid == ctx.pid && IsWindowVisible(hwnd).as_bool() && no_owner {
            ctx.hwnd = hwnd.0 as isize;
            return BOOL(0);
        }
        BOOL(1)
    }
    let mut ctx = Ctx { pid, hwnd: 0 };
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
        if ctx.hwnd != 0 {
            let (x, y) = unsafe {
                let cx = GetSystemMetrics(SM_CXSCREEN);
                let cy = GetSystemMetrics(SM_CYSCREEN);
                (cx - 400, cy - 320)
            };
            let _ = SetWindowPos(
                HWND(ctx.hwnd as *mut _),
                HWND(std::ptr::null_mut()),
                x,
                y,
                360,
                240,
                SWP_NOZORDER | SWP_NOACTIVATE,
            );
        }
    }
}

#[cfg(not(windows))]
fn hide_pid(_pid: u32) {}

/// Bundles seen in orders (to expand into individual titles).
static BUNDLES: std::sync::OnceLock<std::sync::Mutex<Vec<(String, String)>>> =
    std::sync::OnceLock::new();

fn save_bundle(id: &str, name: &str) {
    let mut b = lock(BUNDLES.get_or_init(|| std::sync::Mutex::new(Vec::new())));
    if !b.iter().any(|(i, _)| i == id) {
        b.push((id.to_string(), name.to_string()));
    }
}

pub fn take_bundles() -> Vec<(String, String)> {
    let mut out: Vec<(String, String)> =
        lock(BUNDLES.get_or_init(|| std::sync::Mutex::new(Vec::new())))
            .drain(..)
            .collect();
    // Persisted from a previous capture.
    let f = crate::store::app_dir().join("bundles.json");
    if let Ok(raw) = std::fs::read(&f) {
        if let Ok(v) = serde_json::from_slice::<serde_json::Value>(&raw) {
            if let Some(a) = v.as_array() {
                for x in a {
                    if let (Some(id), Some(name)) = (
                        x.get("id").and_then(|n| n.as_str()),
                        x.get("name").and_then(|n| n.as_str()),
                    ) {
                        if !out.iter().any(|(i, _)| i == id) {
                            out.push((id.to_string(), name.to_string()));
                        }
                    }
                }
            }
        }
        std::fs::remove_file(&f).ok();
    }
    out
}

fn save_bundles_file(items: &[(String, String)]) {
    if items.is_empty() {
        return;
    }
    let v: Vec<serde_json::Value> = items
        .iter()
        .map(|(id, name)| serde_json::json!({"id": id, "name": name}))
        .collect();
    if let Some(p) = crate::store::app_dir().parent() {
        std::fs::create_dir_all(p).ok();
    }
    std::fs::write(
        crate::store::app_dir().join("bundles.json"),
        serde_json::to_string(&v).unwrap_or_default(),
    )
    .ok();
}

/// One order = node with `app_store_item` + `status`.
/// Only complete games (`XSHOCApplication`), no canceled ones or DLCs.
/// Bundles are saved separately to expand them.
fn parse_orders(body: &str, out: &mut Vec<(String, String, String)>) {
    if !body.contains("app_store_item") {
        return;
    }
    let v: serde_json::Value = match serde_json::from_str(body) {
        Ok(v) => v,
        Err(_) => return,
    };
    let mut stack = vec![v];
    while let Some(cur) = stack.pop() {
        match cur {
            serde_json::Value::Object(m) => {
                if let (Some(item), Some(status)) = (
                    m.get("app_store_item"),
                    m.get("status").and_then(|x| x.as_str()),
                ) {
                    let skip = matches!(status, "CANCELED" | "REFUNDED" | "REVERSED" | "FAILED");
                    let ty = item
                        .get("__typename")
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    let id = item.get("id").and_then(|x| x.as_str()).unwrap_or("");
                    let name = item
                        .get("display_name")
                        .and_then(|x| x.as_str())
                        .unwrap_or("");
                    if id.is_empty() || skip {
                        // (keep scanning children)
                    } else if ty.contains("Bundle") || ty.contains("Pack") {
                        save_bundle(id, name);
                    } else if ty == "XSHOCApplication" {
                        let cover = item
                            .get("icon_image")
                            .and_then(|x| x.get("uri"))
                            .and_then(|x| x.as_str())
                            .unwrap_or("");
                        if !id.is_empty() && !out.iter().any(|(i, _, _)| i == id) {
                            out.push((id.to_string(), name.to_string(), cover.to_string()));
                        }
                    }
                }
                for (_, val) in m {
                    stack.push(val);
                }
            }
            serde_json::Value::Array(a) => {
                for val in a {
                    stack.push(val);
                }
            }
            _ => {}
        }
    }
}

/// Extracts orders embedded in the HTML (Meta renders them without requesting them over the network).
const DOM_JS: &str = r#"(()=>{const h=document.documentElement.innerHTML;const out=[];const re=/"status":"([A-Z_]+)"[\s\S]{0,3000}?"app_store_item":\{"__typename":"([^"]+)","id":"(\d+)","display_name":"((?:[^"\\]|\\.)*)"(?:[\s\S]{0,1500}?"uri":"((?:[^"\\]|\\.)*)")?/g;let m;let g=0;while((m=re.exec(h))&&g++<3000){out.push([m[1],m[2],m[3],m[4],m[5]||""]);}return JSON.stringify(out);})()"#;

fn dom_extract_with(eval: &mut dyn FnMut(&str) -> String, out: &mut Vec<(String, String, String)>) {
    let t = eval(DOM_JS);
    if t.is_empty() {
        return;
    }
    let arr: Vec<Vec<String>> = serde_json::from_str(&t).unwrap_or_default();
    let mut n = 0u32;
    for r in arr {
        if r.len() < 4 {
            continue;
        }
        let (status, ty, id, name) = (&r[0], &r[1], &r[2], &r[3]);
        let cover = r.get(4).cloned().unwrap_or_default();
        if id.is_empty() {
            continue;
        }
        if matches!(
            status.as_str(),
            "CANCELED" | "REFUNDED" | "REVERSED" | "FAILED"
        ) {
            continue;
        }
        if ty.contains("Bundle") || ty.contains("Pack") {
            save_bundle(id, name);
            continue;
        }
        if ty != "XSHOCApplication" {
            continue;
        }
        if !out.iter().any(|(i, _, _)| i == id) {
            out.push((id.clone(), name.clone(), cover));
            n += 1;
        }
    }
    if n > 0 {
        crate::meta_auth::note("orders", &format!("{} games", out.len()));
    }
}

fn dom_extract(engine: &mut dyn Engine, out: &mut Vec<(String, String, String)>) {
    let mut e = |expr: &str| engine.eval_string(expr);
    dom_extract_with(&mut e, out);
}

/// Emits progress if there are updates (the UI keeps painting the Library).
/// Only new entries are sent: reinserting the whole list on every notification
/// cost O(n²) and froze the UI on large libraries.
fn emit(
    out: &[(String, String, String)],
    sent: &mut usize,
    progress: &dyn Fn(Vec<(String, String, String)>),
) {
    if out.len() > *sent {
        let fresh = out[*sent..].to_vec();
        *sent = out.len();
        progress(fresh);
    }
}

/// Waits for login on orders, hides the window and captures (id, name, cover).
/// Capture options (allows speeding up tests without sleeping).
struct CaptureOptions {
    scroll_iters: usize,
    scroll_steps: usize,
    scroll_sleep: Duration,
    network_pump: Duration,
    quiet_limit: u32,
}

impl Default for CaptureOptions {
    fn default() -> Self {
        Self {
            scroll_iters: 150,
            scroll_steps: 5,
            scroll_sleep: Duration::from_millis(700),
            network_pump: Duration::from_secs(4),
            quiet_limit: 5,
        }
    }
}

/// Is the orders page already visible (login done)?
fn wait_ready(engine: &mut dyn Engine, deadline: Instant) -> bool {
    loop {
        if Instant::now() > deadline {
            return false;
        }
        let t = match engine.eval("document.body.innerText.slice(0,2000)") {
            Ok(v) => v.as_str().unwrap_or("").to_string(),
            // A socket timeout does not invalidate the login: it is retried.
            Err(e) if e.is_timeout() => {
                std::thread::sleep(Duration::from_secs(3));
                continue;
            }
            // A real error (closed window, lost session) is not retried.
            Err(_) => return false,
        };
        if t.contains("Order #")
            || t.contains("Purchased")
            || t.contains("N.º de pedido")
            || t.contains("Comprado")
        {
            return true;
        }
        // Without depending on the language: if the DOM already contains orders, it is ready.
        let dom = engine.eval_string(DOM_JS);
        if dom.starts_with('[') && dom != "[]" {
            return true;
        }
        std::thread::sleep(Duration::from_secs(3));
    }
}

/// Parses the captured bodies and saves diagnostic samples.
fn apply_network(batch: NetworkBatch, out: &mut Vec<(String, String, String)>, dbg_n: &mut u32) {
    for NetworkBody { url, body } in batch.bodies {
        let tail: String = url
            .chars()
            .rev()
            .take(80)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        crate::meta_auth::note("orders", &format!("body len={} {tail}", body.len()));
        if *dbg_n < 4 {
            let p = crate::store::app_dir().join(format!("orders-dbg-{dbg_n}.txt"));
            if let Some(pp) = p.parent() {
                std::fs::create_dir_all(pp).ok();
            }
            std::fs::write(&p, format!("URL: {url}\n\n{body}")).ok();
            *dbg_n += 1;
        }
        if body.len() > 500 {
            // Sample to tune the DLC filter (once per startup).
            let sample = crate::store::app_dir().join("orders-sample.json");
            if !sample.exists() && body.contains("app_store_item") {
                if let Some(p) = sample.parent() {
                    std::fs::create_dir_all(p).ok();
                }
                std::fs::write(&sample, &body).ok();
            }
            let before = out.len();
            parse_orders(&body, out);
            if out.len() != before {
                crate::meta_auth::note("orders", &format!("{} games", out.len()));
            }
        }
    }
}

/// Order capture: a single implementation for CDP (Chromium) and BiDi.
fn capture_orders(
    engine: &mut dyn Engine,
    pid: u32,
    progress: &dyn Fn(Vec<(String, String, String)>),
    deadline: Instant,
    opts: &CaptureOptions,
) -> QdResult<Vec<(String, String, String)>> {
    // Network capture must be active before navigating so the first
    // page is not lost (in BiDi it is a no-op).
    engine.network_enable()?;
    engine.navigate(ORDERS_URL)?;
    if !wait_ready(engine, deadline) {
        return Err(QdError::NoLogin);
    }
    crate::meta_auth::note("orders", "list visible, capturing");
    if pid != 0 {
        hide_pid(pid);
    }
    let mut out: Vec<(String, String, String)> = vec![];
    let mut sent = 0usize;
    let mut stats = NetworkStats::default();
    let mut dbg_n = 0u32;
    // First the DOM: the first page comes embedded in the HTML.
    dom_extract(engine, &mut out);
    emit(&out, &mut sent, progress);
    // The fresh load already brings the first page: collect it.
    let batch = engine.network_pump(10);
    stats.add(batch.stats);
    apply_network(batch, &mut out, &mut dbg_n);
    emit(&out, &mut sent, progress);
    let mut quiet = 0u32;
    for i in 0..opts.scroll_iters {
        if Instant::now() > deadline {
            break;
        }
        let before = out.len();
        // Stepped scroll (like a human): triggers pagination better.
        for k in 1..=opts.scroll_steps {
            engine.eval_string(&format!(
                "window.scrollTo(0, document.body.scrollHeight*{k}/{})",
                opts.scroll_steps
            ));
            std::thread::sleep(opts.scroll_sleep);
        }
        let batch = engine.network_pump(opts.network_pump.as_secs());
        stats.add(batch.stats);
        apply_network(batch, &mut out, &mut dbg_n);
        // The DOM grows with the scroll (in case the network gives no bodies).
        if i % 3 == 2 {
            dom_extract(engine, &mut out);
        }
        emit(&out, &mut sent, progress);
        if out.len() == before {
            quiet += 1;
        } else {
            quiet = 0;
        }
        if quiet >= opts.quiet_limit {
            break;
        }
    }
    // Finish with in-page fetch: brings EVERYTHING missing, without scroll.
    if let Some(post) = engine.take_order_query() {
        crate::meta_auth::note(
            "orders",
            &format!("paginating by fetch ({} sent)", post.len()),
        );
        fetch_pages(engine, &post, &mut out);
        emit(&out, &mut sent, progress);
    }
    // Final pass over the DOM for whatever remained rendered.
    dom_extract(engine, &mut out);
    emit(&out, &mut sent, progress);
    crate::meta_auth::note(
        "orders",
        &format!(
            "summary req={} finished={} bodies={} games={}",
            stats.requests,
            stats.finished,
            stats.bodies,
            out.len()
        ),
    );
    // Saves bundles to expand them even if QD is closed.
    save_bundles_file(&take_bundles());
    Ok(out)
}

/// Checks in headless mode whether the session already lists orders (no window).
fn headless_listed(port: u16) -> bool {
    let deadline = Instant::now() + Duration::from_secs(12);
    let Ok(mut engine) = ChromiumEngine::connect(port, deadline) else {
        return false;
    };
    if engine.navigate(ORDERS_URL).is_err() {
        return false;
    }
    wait_ready(&mut engine, Instant::now() + Duration::from_secs(12))
}

/// Full Cookie header (with values) for the browser session.
pub fn browser_cookies(port: u16) -> QdResult<String> {
    let mut engine = ChromiumEngine::connect(port, Instant::now() + Duration::from_secs(25))?;
    engine.cookies()
}

/// Waits for the orders list (after login) without capturing anything.
fn wait_orders(port: u16, secs: u64) -> QdResult<()> {
    let mut engine = ChromiumEngine::connect(port, Instant::now() + Duration::from_secs(60))?;
    engine.network_enable()?;
    engine.navigate(ORDERS_URL)?;
    let deadline = Instant::now() + Duration::from_secs(secs);
    if wait_ready(&mut engine, deadline) {
        Ok(())
    } else {
        Err(QdError::NoLogin)
    }
}

fn now_secs() -> u64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// Web session for Rift: headless if it works, visible with login if not.
/// Returns a Cookie header ready to use from Rust.
pub fn rift_session() -> QdResult<String> {
    let port = {
        let s = std::net::TcpListener::bind("127.0.0.1:0")?;
        s.local_addr()?.port()
    };
    let profile = web_profile();
    std::fs::create_dir_all(&profile).ok();
    let exe = match crate::browser::detect() {
        crate::browser::DefaultBrowser::Chromium(exe) => exe,
        _ => return Err(needs_chromium_rift()),
    };
    // Always invisible first (12 s); if not, visible window.
    crate::meta_auth::note("rift", "session: invisible attempt");
    if let Ok(mut headless) =
        crate::browser::launch_chromium_headless(&exe, port, &profile, ORDERS_URL)
    {
        if headless_listed(port) {
            let r = browser_cookies(port);
            let _ = headless.kill();
            let _ = headless.wait();
            if r.is_ok() {
                crate::meta_auth::note("rift", "cookies ok (headless)");
                crate::store::set_u64(crate::store::Setting::WebCookiesAt, now_secs());
            } else {
                crate::meta_auth::note("rift", "no cookies (headless)");
            }
            return r;
        }
        crate::meta_auth::note("rift", "no session: visible window");
        let _ = headless.kill();
        let _ = headless.wait();
        std::thread::sleep(Duration::from_secs(2));
    }
    let mut child =
        crate::browser::launch_chromium(&exe, port, &profile, ORDERS_URL).map_err(|e| {
            QdError::launch(
                crate::tr(&crate::cur_lang(), "Could not open the browser"),
                e,
            )
        })?;
    crate::browser::center_window(child.id());
    crate::meta_auth::note("rift", "waiting for login in the window");
    let r = wait_orders(port, 600).and_then(|_| browser_cookies(port));
    let _ = child.kill();
    let _ = child.wait();
    if r.is_ok() {
        crate::meta_auth::note("rift", "cookies ok (visible)");
        crate::store::set_u64(crate::store::Setting::WebCookiesAt, now_secs());
    } else {
        crate::meta_auth::note("rift", "no cookies (visible)");
    }
    r
}

/// Requests a URL with the browser (same TLS + cookies) and returns status.
/// Used to know whether the CDN authorizes the web session (200+ZIP) or not.
pub fn browser_get_status(port: u16, url: &str, secs: u64) -> QdResult<String> {
    let mut engine = ChromiumEngine::connect(port, Instant::now() + Duration::from_secs(25))?;
    engine.request("Network.enable", "{}")?;
    // Empties the queue of previous events.
    engine.clear_pending();
    engine.navigate(url)?;
    let deadline = Instant::now() + Duration::from_secs(secs);
    loop {
        if Instant::now() > deadline {
            return Err(QdError::timeout("CDN"));
        }
        // First the queue accumulated by other reads.
        match engine.next_event() {
            Some(ev) => {
                if let Some(r) = cdp_response_for(&ev, url) {
                    return Ok(r);
                }
            }
            None => std::thread::sleep(Duration::from_millis(300)),
        }
    }
}

fn cdp_response_for(v: &serde_json::Value, url: &str) -> Option<String> {
    if v.get("method").and_then(|x| x.as_str()) != Some("Network.responseReceived") {
        return None;
    }
    let r = &v["params"]["response"];
    if r.get("url").and_then(|x| x.as_str()) != Some(url) {
        return None;
    }
    let st = r.get("status").and_then(|x| x.as_u64()).unwrap_or(0);
    let mime = r
        .get("mimeType")
        .and_then(|x| x.as_str())
        .unwrap_or("")
        .to_string();
    let len = r
        .get("headers")
        .and_then(|h| h.get("content-length").or_else(|| h.get("Content-Length")))
        .map(|x| {
            if let Some(s) = x.as_str() {
                s.to_string()
            } else {
                x.to_string()
            }
        })
        .unwrap_or("?".to_string());
    Some(format!("HTTP {st} {mime} len={len}"))
}

/// Cookie names visible via CDP (no values, inventory only).
pub fn cookie_names(port: u16) -> QdResult<Vec<String>> {
    let mut engine = ChromiumEngine::connect(port, Instant::now() + Duration::from_secs(25))?;
    let mut out = vec![];
    for c in engine.cookie_values()? {
        let d = c.get("domain").and_then(|x| x.as_str()).unwrap_or("");
        let n = c.get("name").and_then(|x| x.as_str()).unwrap_or("");
        out.push(format!("{n}@{d}"));
    }
    Ok(out)
}

/// Interactive web login (manual bypass of error 500).
pub fn login_interactive(
    progress: &dyn Fn(Vec<(String, String, String)>),
) -> QdResult<Vec<(String, String, String)>> {
    let port = {
        let s = std::net::TcpListener::bind("127.0.0.1:0")?;
        s.local_addr()?.port()
    };
    let profile = web_profile();
    std::fs::create_dir_all(&profile).ok();
    match crate::browser::detect() {
        crate::browser::DefaultBrowser::Chromium(exe) => {
            orders_chromium(&exe, port, &profile, progress)
        }
        crate::browser::DefaultBrowser::Firefox(exe) => {
            orders_firefox(&exe, port, &profile, progress)
        }
        crate::browser::DefaultBrowser::Other => Err(needs_supported_browser()),
    }
}

/// CDP path: Chrome, Chromium, Edge, Brave…
fn orders_chromium(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
    progress: &dyn Fn(Vec<(String, String, String)>),
) -> QdResult<Vec<(String, String, String)>> {
    // Clears disk caches (keeps cookies/session): always fresh bodies.
    for d in [
        "Default/Cache",
        "Default/Code Cache",
        "Default/GPUCache",
        "Default/Service Worker",
        "ShaderCache",
        "GrShaderCache",
    ] {
        std::fs::remove_dir_all(profile.join(d)).ok();
    }
    // 1) Invisible: if the session works, no window.
    if let Ok(mut headless) =
        crate::browser::launch_chromium_headless(exe, port, profile, ORDERS_URL)
    {
        if headless_listed(port) {
            crate::meta_auth::note("orders", "valid session, invisible");
            let mut engine =
                match ChromiumEngine::connect(port, Instant::now() + Duration::from_secs(60)) {
                    Ok(e) => e,
                    Err(e) => {
                        let _ = headless.kill();
                        let _ = headless.wait();
                        return Err(e);
                    }
                };
            let r = capture_orders(
                &mut engine,
                0,
                progress,
                Instant::now() + Duration::from_secs(900),
                &CaptureOptions::default(),
            );
            let _ = headless.kill();
            let _ = headless.wait();
            std::thread::sleep(Duration::from_secs(1));
            return r;
        }
        let _ = headless.kill();
        let _ = headless.wait();
        std::thread::sleep(Duration::from_secs(2));
    }
    // 2) Visible to log in.
    let mut child =
        crate::browser::launch_chromium(exe, port, profile, ORDERS_URL).map_err(|e| {
            QdError::launch(
                crate::tr(&crate::cur_lang(), "Could not open the browser"),
                e,
            )
        })?;
    let mut engine = match ChromiumEngine::connect(port, Instant::now() + Duration::from_secs(60)) {
        Ok(e) => e,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    let r = capture_orders(
        &mut engine,
        child.id(),
        progress,
        Instant::now() + Duration::from_secs(900),
        &CaptureOptions::default(),
    );
    let _ = child.kill();
    let _ = child.wait();
    std::thread::sleep(Duration::from_secs(1));
    r
}

/// BiDi path: Firefox.
fn orders_firefox(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
    progress: &dyn Fn(Vec<(String, String, String)>),
) -> QdResult<Vec<(String, String, String)>> {
    // 1) Invisible: if the session already works, it doesn't bother with a window.
    crate::meta_auth::note("orders", "Firefox: invisible attempt");
    let headless_deadline = Instant::now() + Duration::from_secs(20);
    if let Ok(mut child) = crate::browser::launch_firefox_url(exe, port, profile, ORDERS_URL, true)
    {
        if let Ok(mut engine) = Bidi::connect(port, headless_deadline) {
            engine.set_deadline(headless_deadline);
            if wait_ready(&mut engine, headless_deadline) {
                // The session already works: let the capture finish without hurry.
                let capture_deadline = Instant::now() + Duration::from_secs(900);
                engine.set_deadline(capture_deadline);
                let r = capture_orders(
                    &mut engine,
                    0,
                    progress,
                    capture_deadline,
                    &CaptureOptions::default(),
                );
                engine.close();
                let _ = child.kill();
                let _ = child.wait();
                if matches!(&r, Ok(v) if !v.is_empty()) {
                    return r;
                }
            } else {
                engine.close();
            }
        }
        let _ = child.kill();
        let _ = child.wait();
        std::thread::sleep(Duration::from_secs(2));
    }
    // 2) Visible to log in.
    crate::meta_auth::note("orders", "Firefox: visible window for login");
    let mut child = crate::browser::launch_firefox_url(exe, port, profile, ORDERS_URL, false)
        .map_err(|e| QdError::launch(crate::tr(&crate::cur_lang(), "Could not open Firefox"), e))?;
    crate::browser::center_window(child.id());
    let connect_deadline = Instant::now() + Duration::from_secs(60);
    let mut engine = match Bidi::connect(port, connect_deadline) {
        Ok(b) => b,
        Err(e) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e);
        }
    };
    let deadline = Instant::now() + Duration::from_secs(900);
    engine.set_deadline(deadline);
    let r = capture_orders(
        &mut engine,
        child.id(),
        progress,
        deadline,
        &CaptureOptions::default(),
    );
    engine.close();
    let _ = child.kill();
    let _ = child.wait();
    std::thread::sleep(Duration::from_secs(1));
    r
}
