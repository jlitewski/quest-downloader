//! Chromium: launch, CDP and network capture.

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use super::engine::{Engine, NetworkBatch, NetworkBody};
use super::ws::Ws;
use crate::error::{QdError, QdResult};
use serde_json::Value;

pub(crate) fn launch_chromium(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
    url: &str,
) -> std::io::Result<Child> {
    clean_stale_profile(profile);
    Command::new(exe)
        .arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--no-first-run")
        .arg("--disable-external-intent-requests")
        .arg("--new-window")
        .arg(url)
        .spawn()
}

/// Headless Chromium (same profile): if the session is valid, everything stays invisible.
pub(crate) fn launch_chromium_headless(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
    url: &str,
) -> std::io::Result<Child> {
    clean_stale_profile(profile);
    Command::new(exe)
        .arg("--headless=new")
        .arg("--disable-gpu")
        .arg("--window-size=1280,2400")
        .arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--no-first-run")
        .arg("--disable-external-intent-requests")
        .arg(url)
        .spawn()
}

/// Chromium aborts when `SingletonLock` names a live process using the profile.
///
/// After a crash the previous browser survives with `init` as its parent, so a
/// later launch exits immediately and interactive linking waits for a callback
/// that can never arrive. Close such orphans before spawning. Browsers owned by
/// this process (same parent) are left alone.
#[cfg(target_os = "linux")]
fn clean_stale_profile(profile: &std::path::Path) {
    let Some(pid) = lock_owner(profile) else {
        return;
    };
    match parent_pid(pid) {
        None => clear_locks(profile, pid),
        Some(parent) if parent != std::process::id() && owns_profile(pid, profile) => {
            crate::meta_auth::note("browser", &format!("closing stale browser pid={pid}"));
            terminate(pid);
            clear_locks(profile, pid);
        }
        _ => {}
    }
}

#[cfg(not(target_os = "linux"))]
fn clean_stale_profile(_profile: &std::path::Path) {}

#[cfg(target_os = "linux")]
fn lock_owner(profile: &std::path::Path) -> Option<u32> {
    let target = std::fs::read_link(profile.join("SingletonLock")).ok()?;
    let name = target.file_name()?.to_string_lossy().into_owned();
    name.rsplit_once('-')?.1.parse().ok()
}

#[cfg(target_os = "linux")]
fn parent_pid(pid: u32) -> Option<u32> {
    let stat = std::fs::read_to_string(format!("/proc/{pid}/stat")).ok()?;
    // Field 4 (ppid) follows the parenthesized command name.
    stat.rsplit_once(')')?
        .1
        .split_whitespace()
        .nth(1)?
        .parse()
        .ok()
}

#[cfg(target_os = "linux")]
fn owns_profile(pid: u32, profile: &std::path::Path) -> bool {
    let Ok(raw) = std::fs::read(format!("/proc/{pid}/cmdline")) else {
        return false;
    };
    // Chromium may rewrite argv into a single space-separated string, so match
    // the profile flag as text instead of splitting by NUL.
    let text = String::from_utf8_lossy(&raw).to_ascii_lowercase();
    let browser = ["chrom", "edge", "brave", "vivaldi"]
        .iter()
        .any(|name| text.contains(name));
    let want = format!(
        "--user-data-dir={}",
        profile.display().to_string().to_ascii_lowercase()
    );
    browser && text.contains(&want)
}

#[cfg(target_os = "linux")]
fn terminate(pid: u32) {
    let pid_text = pid.to_string();
    let _ = Command::new("/bin/kill")
        .arg("-TERM")
        .arg(&pid_text)
        .status();
    for _ in 0..20 {
        if !std::path::Path::new(&format!("/proc/{pid_text}")).exists() {
            return;
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let _ = Command::new("/bin/kill")
        .arg("-KILL")
        .arg(&pid_text)
        .status();
}

/// Removes Chromium's singleton symlinks only if they still name `pid`.
#[cfg(target_os = "linux")]
fn clear_locks(profile: &std::path::Path, pid: u32) {
    if lock_owner(profile) != Some(pid) {
        return;
    }
    for name in ["SingletonLock", "SingletonCookie", "SingletonSocket"] {
        std::fs::remove_file(profile.join(name)).ok();
    }
}

fn page_ws(port: u16, deadline: Instant) -> QdResult<Ws> {
    let http = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(3))
        .build()
        .map_err(|e| QdError::network("CDP", e))?;
    loop {
        if Instant::now() > deadline {
            return Err(QdError::NoPage);
        }
        if let Ok(r) = http
            .get(format!("http://127.0.0.1:{port}/json/list"))
            .send()
        {
            if let Ok(tabs) = r.json::<Value>() {
                if let Some(arr) = tabs.as_array() {
                    let mut best: Option<String> = None;
                    let mut fallback: Option<String> = None;
                    for t in arr {
                        if t.get("type").and_then(|x| x.as_str()) != Some("page") {
                            continue;
                        }
                        let u = t.get("url").and_then(|x| x.as_str()).unwrap_or("");
                        let w = t
                            .get("webSocketDebuggerUrl")
                            .and_then(|x| x.as_str())
                            .unwrap_or("");
                        if w.is_empty() || !(u.starts_with("https://") || u.starts_with("http://"))
                        {
                            continue;
                        }
                        if u.contains("meta.com/my/orders") {
                            best = Some(w.into());
                            break;
                        }
                        if fallback.is_none()
                            && (u.contains("meta.com") || u.contains("oculus.com"))
                        {
                            fallback = Some(w.into());
                        }
                    }
                    let w = match (best, fallback) {
                        (Some(w), _) => w,
                        (None, Some(w)) => w,
                        _ => continue,
                    };
                    if let Some(p) = w.split(&format!(":{port}")).nth(1) {
                        let ws = Ws::connect("127.0.0.1", port, p)?;
                        ws.stream
                            .set_read_timeout(Some(Duration::from_secs(5)))
                            .map_err(|e| QdError::io("WebSocket", e))?;
                        return Ok(ws);
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

/// CDP session for one tab, with an event queue and network capture.
pub(crate) struct ChromiumEngine {
    ws: Ws,
    next: u32,
    pending: Vec<String>,
    order_query: Option<String>,
}

impl ChromiumEngine {
    pub(crate) fn connect(port: u16, deadline: Instant) -> QdResult<Self> {
        Ok(Self {
            ws: page_ws(port, deadline)?,
            next: 100,
            pending: Vec::new(),
            order_query: None,
        })
    }

    /// Sends a CDP command without waiting for its response (the response arrives
    /// as an event with `id` in `network_pump`).
    fn send_cmd(&mut self, method: &str, params: &str) -> QdResult<u32> {
        self.next += 1;
        let id = self.next;
        self.ws.send_text(&format!(
            r#"{{"id":{id},"method":"{method}","params":{params}}}"#
        ))?;
        Ok(id)
    }

    /// Sends a CDP command and waits for the response with the same `id`.
    pub(crate) fn request(&mut self, method: &str, params: &str) -> QdResult<Value> {
        let id = self.send_cmd(method, params)?;
        let t0 = Instant::now();
        loop {
            if t0.elapsed() > Duration::from_secs(15) {
                return Err(QdError::timeout("CDP"));
            }
            let text = self.ws.recv_text()?;
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            if v.get("id").and_then(|x| x.as_u64()) == Some(id as u64) {
                return Ok(v);
            }
            self.pending.push(text);
        }
    }

    pub(crate) fn clear_pending(&mut self) {
        self.pending.clear();
    }

    /// Next CDP event (queue first, then socket). `None` on timeout.
    pub(crate) fn next_event(&mut self) -> Option<Value> {
        let text = if self.pending.is_empty() {
            self.ws.recv_text().ok()?
        } else {
            self.pending.remove(0)
        };
        serde_json::from_str(&text).ok()
    }

    pub(crate) fn cookie_values(&mut self) -> QdResult<Vec<Value>> {
        let v = self.request("Network.getAllCookies", "{}")?;
        Ok(v.pointer("/result/cookies")
            .and_then(|x| x.as_array())
            .cloned()
            .unwrap_or_default())
    }
}

impl Engine for ChromiumEngine {
    fn navigate(&mut self, url: &str) -> QdResult<()> {
        let params = serde_json::json!({ "url": url }).to_string();
        self.request("Page.navigate", &params).map(|_| ())
    }

    fn eval(&mut self, expression: &str) -> QdResult<Value> {
        let params =
            serde_json::json!({ "expression": expression, "returnByValue": true }).to_string();
        let v = self.request("Runtime.evaluate", &params)?;
        Ok(v.pointer("/result/result/value")
            .cloned()
            .unwrap_or(Value::Null))
    }

    fn eval_async(&mut self, expression: &str) -> String {
        let params = serde_json::json!({
            "expression": expression,
            "awaitPromise": true,
            "returnByValue": true,
        })
        .to_string();
        match self.request("Runtime.evaluate", &params) {
            Ok(v) => {
                if let Some(ex) = v.pointer("/result/exceptionDetails") {
                    let t = ex.get("text").and_then(|x| x.as_str()).unwrap_or("?");
                    let line = ex.get("lineNumber").and_then(|x| x.as_u64()).unwrap_or(0);
                    let col = ex.get("columnNumber").and_then(|x| x.as_u64()).unwrap_or(0);
                    crate::meta_auth::note("orders", &format!("JS exc {t} @{line}:{col}"));
                }
                v.pointer("/result/result/value")
                    .and_then(|x| x.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_default()
            }
            Err(e) => {
                crate::meta_auth::note("orders", &format!("JS eval err: {e}"));
                String::new()
            }
        }
    }

    fn network_enable(&mut self) -> QdResult<()> {
        self.request("Network.enable", "{}")?;
        // No cache: otherwise responses come back 304/empty and there are no bodies.
        match self.request("Network.setCacheDisabled", r#"{"cacheDisabled":true}"#) {
            Ok(_) => crate::meta_auth::note("orders", "CDP cache off"),
            Err(e) => crate::meta_auth::note("orders", &format!("CDP cache err: {e}")),
        }
        Ok(())
    }

    fn network_pump(&mut self, secs: u64) -> NetworkBatch {
        let mut batch = NetworkBatch::default();
        let t0 = Instant::now();
        let mut wanted: Vec<(String, String)> = vec![]; // (requestId, method+url)
        let mut sent: Vec<(u64, String, String)> = vec![]; // (CDP id, requestId, url)
        loop {
            if t0.elapsed() >= Duration::from_secs(secs) {
                break;
            }
            let text = if self.pending.is_empty() {
                match self.ws.recv_text() {
                    Ok(t) => t,
                    Err(_) => continue,
                }
            } else {
                self.pending.remove(0)
            };
            let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
            let method = v.get("method").and_then(|x| x.as_str()).unwrap_or("");
            let params = v.get("params").cloned().unwrap_or(Value::Null);
            if method == "Network.requestWillBeSent" {
                let url = params
                    .get("request")
                    .and_then(|r| r.get("url"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                let rid = params
                    .get("requestId")
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                let m = params
                    .get("request")
                    .and_then(|r| r.get("method"))
                    .and_then(|x| x.as_str())
                    .unwrap_or("?");
                if m == "POST" {
                    let tail: String = url
                        .chars()
                        .rev()
                        .take(110)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect();
                    crate::meta_auth::note("orders", &format!("POST {tail}"));
                }
                if (url.contains("/a/fl") || url.contains("api/graphql"))
                    && !url.contains("rsrc.php")
                {
                    wanted.push((rid.to_string(), format!("{m} {url}")));
                    batch.stats.requests += 1;
                    // Stores the data query body to paginate it later.
                    if url.contains("api/graphql") && self.order_query.is_none() {
                        if let Some(pd) = params
                            .get("request")
                            .and_then(|r| r.get("postData"))
                            .and_then(|x| x.as_str())
                        {
                            if pd.contains("SubscriptionsQuery") {
                                self.order_query = Some(pd.to_string());
                                crate::meta_auth::note(
                                    "orders",
                                    &format!("POST query len={}", pd.len()),
                                );
                            }
                        }
                    }
                }
            } else if method == "Network.responseReceived" {
                let rid = params
                    .get("requestId")
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                if let Some((_, u)) = wanted.iter().find(|(id, _)| id == rid) {
                    let resp = params.get("response").cloned().unwrap_or(Value::Null);
                    let status = resp.get("status").and_then(|x| x.as_u64()).unwrap_or(0);
                    let cached = resp
                        .get("fromDiskCache")
                        .and_then(|x| x.as_bool())
                        .unwrap_or(false);
                    let tail: String = u
                        .chars()
                        .rev()
                        .take(100)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect();
                    crate::meta_auth::note("orders", &format!("rr {status} cache={cached} {tail}"));
                }
            } else if method == "Network.loadingFinished" {
                let rid = params
                    .get("requestId")
                    .and_then(|x| x.as_str())
                    .unwrap_or("");
                if wanted.iter().any(|(id, _)| id == rid) {
                    batch.stats.finished += 1;
                    let u = wanted
                        .iter()
                        .find(|(id, _)| id == rid)
                        .map(|(_, u)| u.clone())
                        .unwrap_or_default();
                    if let Ok(gid) = self.send_cmd(
                        "Network.getResponseBody",
                        &format!(r#"{{"requestId":"{rid}"}}"#),
                    ) {
                        sent.push((gid as u64, rid.to_string(), u));
                    }
                }
            } else if v.get("id").is_some() {
                if let Some(err) = v.get("error") {
                    crate::meta_auth::note("orders", &format!("body error: {err}"));
                } else if let Some(body) = v.pointer("/result/body").and_then(|x| x.as_str()) {
                    let gid = v.get("id").and_then(|x| x.as_u64()).unwrap_or(0);
                    let u = sent
                        .iter()
                        .find(|(g, _, _)| *g == gid)
                        .map(|(_, _, u)| u.clone())
                        .unwrap_or_default();
                    let tail: String = u
                        .chars()
                        .rev()
                        .take(80)
                        .collect::<String>()
                        .chars()
                        .rev()
                        .collect();
                    crate::meta_auth::note("orders", &format!("body len={} {tail}", body.len()));
                    if body.len() > 500 {
                        batch.stats.bodies += 1;
                    }
                    batch.bodies.push(NetworkBody {
                        url: u,
                        body: body.to_string(),
                    });
                }
            }
        }
        batch
    }

    fn take_order_query(&mut self) -> Option<String> {
        self.order_query.take()
    }

    fn cookies(&mut self) -> QdResult<String> {
        let mut out = vec![];
        for c in self.cookie_values()? {
            let n = c.get("name").and_then(|x| x.as_str()).unwrap_or("");
            let val = c.get("value").and_then(|x| x.as_str()).unwrap_or("");
            if !n.is_empty() && !val.is_empty() {
                out.push(format!("{n}={val}"));
            }
        }
        if out.is_empty() {
            return Err(QdError::NoCookies);
        }
        Ok(out.join("; "))
    }
}

/// Waits for the oculus:// redirect (CDP login) and returns the URL.
pub(crate) fn wait_callback(port: u16, deadline: Instant) -> QdResult<String> {
    let http = reqwest::blocking::Client::builder()
        .timeout(Duration::from_secs(2))
        .build()
        .map_err(|e| QdError::network("CDP", e))?;
    loop {
        if Instant::now() > deadline {
            return Err(QdError::WindowNotOpen);
        }
        let pages: Value = http
            .get(format!("http://127.0.0.1:{port}/json"))
            .send()
            .ok()
            .and_then(|r| r.json().ok())
            .unwrap_or(Value::Null);
        let page = pages.as_array().and_then(|a| {
            a.iter()
                .find(|p| p.get("type").and_then(|t| t.as_str()) == Some("page"))
        });
        if let Some(p) = page {
            let ws_url = p
                .get("webSocketDebuggerUrl")
                .and_then(|u| u.as_str())
                .ok_or_else(|| QdError::protocol("No DevTools."))?;
            // ws://127.0.0.1:port/devtools/page/xxx
            let path = ws_url
                .splitn(4, '/')
                .nth(3)
                .map(|s| format!("/{s}"))
                .unwrap_or_default();
            let mut ws = Ws::connect("127.0.0.1", port, &path)?;
            ws.stream
                .set_read_timeout(Some(Duration::from_secs(1)))
                .map_err(|e| QdError::io("WebSocket", e))?;
            ws.send_text(r#"{"id":1,"method":"Page.enable"}"#)?;
            ws.send_text(r#"{"id":2,"method":"Network.enable"}"#)?;
            loop {
                if Instant::now() > deadline {
                    return Err(QdError::SignInExpired);
                }
                let text = match ws.recv_text() {
                    Ok(t) => t,
                    Err(e) if e.is_timeout() => continue,
                    Err(e) => return Err(e),
                };
                let ev: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
                let params = ev.get("params");
                let mut candidates = vec![
                    params
                        .and_then(|p| p.get("url"))
                        .and_then(|u| u.as_str())
                        .unwrap_or(""),
                    params
                        .and_then(|p| p.get("request"))
                        .and_then(|r| r.get("url"))
                        .and_then(|u| u.as_str())
                        .unwrap_or(""),
                    params
                        .and_then(|p| p.get("frame"))
                        .and_then(|r| r.get("url"))
                        .and_then(|u| u.as_str())
                        .unwrap_or(""),
                ];
                let mut locs = vec![];
                for key in ["redirectResponse", "response"] {
                    if let Some(hdrs) = params
                        .and_then(|p| p.get(key))
                        .and_then(|r| r.get("headers"))
                        .and_then(|h| h.as_object())
                    {
                        for (k, v) in hdrs {
                            if k.to_lowercase() == "location" {
                                if let Some(s) = v.as_str() {
                                    locs.push(s);
                                }
                            }
                        }
                    }
                }
                candidates.extend(locs);
                for url in candidates {
                    if url.starts_with("oculus://") || url.starts_with("oculus-client://") {
                        return Ok(url.to_string());
                    }
                }
            }
        }
        std::thread::sleep(Duration::from_millis(500));
    }
}

#[cfg(all(test, target_os = "linux"))]
mod tests {
    use super::lock_owner;

    #[test]
    fn reads_the_singleton_lock_pid() {
        let dir = std::env::temp_dir().join(format!("qd-lock-{}", std::process::id()));
        std::fs::create_dir_all(&dir).ok();
        let link = dir.join("SingletonLock");
        std::fs::remove_file(&link).ok();
        std::os::unix::fs::symlink("host-4242", &link).expect("symlink");
        assert_eq!(lock_owner(&dir), Some(4242));
        std::fs::remove_dir_all(&dir).ok();
    }
}
