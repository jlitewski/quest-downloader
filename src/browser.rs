//! Navegador predeterminado para el inicio de sesión.
//!
//! - Chromium (Edge, Chrome, Brave…): se lanza con depuración remota y se
//!   reutiliza el flujo CDP existente (`meta_auth::wait_callback`).
//! - Firefox: protocolo WebDriver BiDi (`/session` + `network.beforeRequestSent`).
//! - Si el predeterminado falla o no es compatible: vuelta a Edge.

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use crate::meta_auth::{wait_callback, Ws};

/// Centra la ventana principal del pid (1100x750): el login no queda
/// escondido en un borde. Best-effort con reintentos.
#[cfg(windows)]
pub(crate) fn center_window(pid: u32) {
    use windows::Win32::Foundation::*;
    use windows::Win32::UI::WindowsAndMessaging::*;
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
    let t0 = Instant::now();
    while t0.elapsed() < Duration::from_secs(8) {
        let mut ctx = Ctx { pid, hwnd: 0 };
        unsafe {
            let _ = EnumWindows(Some(cb), LPARAM(&mut ctx as *mut Ctx as isize));
            if ctx.hwnd != 0 {
                let (cx, cy) = (GetSystemMetrics(SM_CXSCREEN), GetSystemMetrics(SM_CYSCREEN));
                let (w, h) = (1100, 750);
                let _ = SetWindowPos(
                    HWND(ctx.hwnd as *mut _),
                    HWND(std::ptr::null_mut()),
                    ((cx - w) / 2).max(0),
                    ((cy - h) / 2).max(0),
                    w,
                    h,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
                return;
            }
        }
        std::thread::sleep(Duration::from_millis(250));
    }
}

/// En Linux/macOS no movemos ventanas de otros procesos: no-op.
#[cfg(not(windows))]
pub(crate) fn center_window(_pid: u32) {}

pub enum DefaultBrowser {
    Chromium(String),
    Firefox(String),
    Other,
}

#[cfg(windows)]
fn reg_sz(
    hive: windows::Win32::System::Registry::HKEY,
    subkey: &str,
    value: Option<&str>,
) -> Option<String> {
    use windows::core::PCWSTR;
    use windows::Win32::System::Registry::*;
    let sub: Vec<u16> = subkey.encode_utf16().chain([0]).collect();
    unsafe {
        let mut h = HKEY::default();
        if RegOpenKeyExW(hive, PCWSTR(sub.as_ptr()), 0, KEY_READ, &mut h).0 != 0 {
            return None;
        }
        let name: Vec<u16> = match value {
            Some(v) => v.encode_utf16().chain([0]).collect(),
            None => vec![0],
        };
        let mut len = 0u32;
        if RegQueryValueExW(h, PCWSTR(name.as_ptr()), None, None, None, Some(&mut len)).0 != 0
            || len == 0
            || len > 32768
        {
            RegCloseKey(h);
            return None;
        }
        let mut buf = vec![0u8; len as usize];
        let ok = RegQueryValueExW(
            h,
            PCWSTR(name.as_ptr()),
            None,
            None,
            Some(buf.as_mut_ptr()),
            Some(&mut len),
        )
        .0 == 0;
        RegCloseKey(h);
        if !ok {
            return None;
        }
        let u16s: Vec<u16> = buf
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .collect();
        Some(
            String::from_utf16_lossy(&u16s)
                .trim_matches('\0')
                .trim()
                .to_string(),
        )
    }
}

#[cfg(windows)]
fn exe_of(cmd: &str) -> Option<String> {
    let t = cmd.trim();
    if t.is_empty() {
        return None;
    }
    if let Some(rest) = t.strip_prefix('"') {
        return rest.split('"').next().map(|s| s.to_string());
    }
    t.to_lowercase()
        .find(".exe")
        .map(|i| t[..i + 4].trim_matches('"').to_string())
}

#[cfg(windows)]
fn exists(p: &str) -> bool {
    !p.is_empty() && std::path::Path::new(p).exists()
}

#[cfg(windows)]
fn find_firefox() -> Option<String> {
    [
        r"C:\Program Files\Mozilla Firefox\firefox.exe",
        r"C:\Program Files (x86)\Mozilla Firefox\firefox.exe",
    ]
    .iter()
    .find(|p| exists(p))
    .map(|s| s.to_string())
}

#[cfg(windows)]
fn find_chromium() -> Option<String> {
    [
        r"C:\Program Files (x86)\Microsoft\Edge\Application\msedge.exe",
        r"C:\Program Files\Microsoft\Edge\Application\msedge.exe",
    ]
    .iter()
    .find(|p| exists(p))
    .map(|s| s.to_string())
}

#[cfg(windows)]
pub fn detect() -> DefaultBrowser {
    use windows::Win32::System::Registry::{HKEY_CLASSES_ROOT, HKEY_CURRENT_USER};
    if let Some(prog) = reg_sz(
        HKEY_CURRENT_USER,
        r"Software\Microsoft\Windows\Shell\Associations\UrlAssociations\https\UserChoice",
        Some("ProgId"),
    ) {
        let key = format!(r"{prog}\shell\open\command");
        if let Some(cmd) = reg_sz(HKEY_CLASSES_ROOT, &key, None) {
            if let Some(exe) = exe_of(&cmd) {
                if exists(&exe) {
                    let low = exe.to_lowercase();
                    if low.contains("firefox") {
                        return DefaultBrowser::Firefox(exe);
                    }
                    if ["chrome", "msedge", "brave", "vivaldi", "opera", "chromium"]
                        .iter()
                        .any(|k| low.contains(k))
                    {
                        return DefaultBrowser::Chromium(exe);
                    }
                    return DefaultBrowser::Other;
                }
            }
        }
        let low = prog.to_lowercase();
        if low.contains("firefox") {
            if let Some(exe) = find_firefox() {
                return DefaultBrowser::Firefox(exe);
            }
        }
        if ["chrome", "msedge", "brave", "vivaldi", "opera"]
            .iter()
            .any(|k| low.contains(k))
        {
            if let Some(exe) = find_chromium() {
                return DefaultBrowser::Chromium(exe);
            }
        }
        return DefaultBrowser::Other;
    }
    if let Some(exe) = find_chromium() {
        return DefaultBrowser::Chromium(exe);
    }
    if let Some(exe) = find_firefox() {
        return DefaultBrowser::Firefox(exe);
    }
    DefaultBrowser::Other
}

/// Busca un ejecutable en `$PATH`.
#[cfg(not(windows))]
fn which(name: &str) -> Option<String> {
    let path = std::env::var_os("PATH")?;
    std::env::split_paths(&path)
        .map(|dir| dir.join(name))
        .find(|p| p.is_file())
        .map(|p| p.display().to_string())
}

#[cfg(not(windows))]
fn first_path(candidates: &[&str]) -> Option<String> {
    candidates.iter().find_map(|name| which(name))
}

/// Chromium (o compatible) instalado, para el flujo CDP.
#[cfg(not(windows))]
pub(crate) fn chromium_path() -> Option<String> {
    first_path(&[
        "google-chrome-stable",
        "google-chrome",
        "chromium",
        "chromium-browser",
        "brave-browser",
        "microsoft-edge-stable",
        "microsoft-edge",
        "vivaldi-stable",
        "vivaldi",
    ])
}

#[cfg(not(windows))]
pub fn detect() -> DefaultBrowser {
    // 1) $BROWSER tiene prioridad (lista separada por ':').
    if let Some(list) = std::env::var_os("BROWSER") {
        let list = list.to_string_lossy().into_owned();
        for entry in list.split(':') {
            let exe = entry.split_whitespace().next().unwrap_or("");
            if exe.is_empty() {
                continue;
            }
            let found = if exe.contains('/') {
                std::path::Path::new(exe).is_file().then(|| exe.to_string())
            } else {
                which(exe)
            };
            if let Some(exe) = found {
                let low = exe.to_lowercase();
                if low.contains("firefox") {
                    return DefaultBrowser::Firefox(exe);
                }
                return DefaultBrowser::Chromium(exe);
            }
        }
    }
    // 2) Chromium y derivados → flujo CDP.
    if let Some(exe) = chromium_path() {
        return DefaultBrowser::Chromium(exe);
    }
    // 3) Firefox → WebDriver BiDi.
    if let Some(exe) = which("firefox") {
        return DefaultBrowser::Firefox(exe);
    }
    DefaultBrowser::Other
}

pub(crate) fn launch_chromium(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
    url: &str,
) -> std::io::Result<Child> {
    Command::new(exe)
        .arg(format!("--remote-debugging-port={port}"))
        .arg(format!("--user-data-dir={}", profile.display()))
        .arg("--no-first-run")
        .arg("--disable-external-intent-requests")
        .arg("--new-window")
        .arg(url)
        .spawn()
}

/// Chromium sin ventana (mismo perfil): si la sesión vale, todo invisible.
pub(crate) fn launch_chromium_headless(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
    url: &str,
) -> std::io::Result<Child> {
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

fn launch_firefox(exe: &str, port: u16, profile: &std::path::Path) -> std::io::Result<Child> {
    // Sin URL: la navegación la ordena BiDi (una sola ventana).
    launch_firefox_url(exe, port, profile, "about:blank", false)
}

/// Lanza Firefox con BiDi. `headless` para capturas sin ventana.
pub(crate) fn launch_firefox_url(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
    url: &str,
    headless: bool,
) -> std::io::Result<Child> {
    let mut cmd = Command::new(exe);
    if headless {
        cmd.arg("-headless");
    }
    cmd.arg("-new-instance")
        .arg("--profile")
        .arg(profile)
        .arg("--remote-debugging-port")
        .arg(port.to_string())
        .arg(url)
        .spawn()
}

fn bidi_cmd(
    ws: &mut Ws,
    id: u32,
    method: &str,
    params: &str,
    deadline: Instant,
) -> Result<serde_json::Value, String> {
    ws.send_text(&format!(
        r#"{{"id":{id},"method":"{method}","params":{params}}}"#
    ))?;
    loop {
        if Instant::now() > deadline {
            return Err("BiDi: sin respuesta.".into());
        }
        let text = match ws.recv_text() {
            Ok(t) => t,
            Err(e) if is_bidi_timeout(&e) => continue,
            Err(e) => return Err(e),
        };
        let v: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
        if v.get("id").and_then(|x| x.as_u64()) == Some(id as u64) {
            return Ok(v);
        }
        if v.get("type").and_then(|t| t.as_str()) == Some("error") {
            return Err(v
                .get("message")
                .and_then(|x| x.as_str())
                .unwrap_or("BiDi error")
                .to_string());
        }
        // eventos que lleguen antes de tiempo se ignoran aquí
    }
}

fn bidi_ok(r: &serde_json::Value) -> bool {
    r.get("result").is_some() || r.get("type").and_then(|t| t.as_str()) == Some("success")
}

/// Un timeout de lectura del socket no es un fallo del login: en Linux llega
/// como `EAGAIN` ("Resource temporarily unavailable"), no como "timed out".
fn is_bidi_timeout(e: &str) -> bool {
    e.contains("timed out")
        || e.contains("WouldBlock")
        || e.contains("Resource temporarily unavailable")
        || e.contains("os error 11")
        || e.contains("os error 10060")
}

/// Espera el redirect oculus:// vía WebDriver BiDi (Firefox).
fn bidi_wait(port: u16, deadline: Instant, url: &str) -> Result<String, String> {
    let mut ws = loop {
        if Instant::now() > deadline {
            return Err("BiDi: sin respuesta.".into());
        }
        match Ws::connect("127.0.0.1", port, "/session") {
            Ok(w) => {
                w.stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .map_err(|e| e.to_string())?;
                break w;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(500)),
        }
    };
    let r = bidi_cmd(
        &mut ws,
        1,
        "session.new",
        r#"{"capabilities":{}}"#,
        deadline,
    )?;
    if !bidi_ok(&r) {
        return Err("BiDi: sesión no creada.".into());
    }
    let r = bidi_cmd(
        &mut ws,
        2,
        "session.subscribe",
        r#"{"events":["network.beforeRequestSent","browsingContext.navigationStarted"]}"#,
        deadline,
    )?;
    if !bidi_ok(&r) {
        return Err("BiDi: suscripción rechazada.".into());
    }
    // Firefox ya abrió una ventana con about:blank: reutilizarla evita que
    // aparezcan dos ventanas. Solo se crea otra si no hay ninguna.
    let mut ctx = bidi_cmd(&mut ws, 3, "browsingContext.getTree", r#"{}"#, deadline)
        .ok()
        .and_then(|r| {
            r.pointer("/result/contexts/0/context")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();
    let mut id = 4;
    if ctx.is_empty() {
        let r = bidi_cmd(
            &mut ws,
            id,
            "browsingContext.create",
            r#"{"type":"window"}"#,
            deadline,
        )?;
        id += 1;
        ctx = r
            .pointer("/result/context")
            .and_then(|x| x.as_str())
            .unwrap_or("")
            .to_string();
    }
    if ctx.is_empty() {
        return Err("BiDi: sin ventana.".into());
    }
    let nav = serde_json::json!({ "context": ctx, "url": url }).to_string();
    let r = bidi_cmd(&mut ws, id, "browsingContext.navigate", &nav, deadline)?;
    if !bidi_ok(&r) {
        return Err("BiDi: navegación rechazada.".into());
    }
    loop {
        if Instant::now() > deadline {
            return Err("BiDi: tiempo agotado.".into());
        }
        let text = match ws.recv_text() {
            Ok(t) => t,
            Err(e) if is_bidi_timeout(&e) => continue,
            Err(e) => return Err(e),
        };
        let ev: serde_json::Value = serde_json::from_str(&text).unwrap_or(serde_json::Value::Null);
        if ev.get("type").and_then(|t| t.as_str()) != Some("event") {
            continue;
        }
        let params = ev.get("params").cloned().unwrap_or(serde_json::Value::Null);
        let mut urls = vec![
            params.get("url").and_then(|u| u.as_str()).unwrap_or(""),
            params
                .get("request")
                .and_then(|r| r.get("url"))
                .and_then(|u| u.as_str())
                .unwrap_or(""),
        ];
        for url in urls.drain(..) {
            if url.starts_with("oculus://") || url.starts_with("oculus-client://") {
                // Cierre ordenado: Firefox vuelca cookies al perfil, así la
                // importación de pedidos puede reutilizar la sesión.
                let _ = bidi_cmd(
                    &mut ws,
                    999,
                    "browser.close",
                    r#"{}"#,
                    Instant::now() + Duration::from_secs(2),
                );
                return Ok(url.to_string());
            }
        }
    }
}

/// Sesión WebDriver BiDi reutilizable (Firefox). La usan el login y la
/// importación de pedidos, que antes solo funcionaba con CDP.
pub(crate) struct Bidi {
    ws: Ws,
    context: String,
    next: u32,
    deadline: Instant,
}

impl Bidi {
    pub(crate) fn connect(port: u16, deadline: Instant) -> Result<Self, String> {
        let mut ws = loop {
            if Instant::now() > deadline {
                return Err("BiDi: sin respuesta.".into());
            }
            match Ws::connect("127.0.0.1", port, "/session") {
                Ok(w) => {
                    w.stream
                        .set_read_timeout(Some(Duration::from_secs(1)))
                        .map_err(|e| e.to_string())?;
                    break w;
                }
                Err(_) => std::thread::sleep(Duration::from_millis(500)),
            }
        };
        let r = bidi_cmd(
            &mut ws,
            1,
            "session.new",
            r#"{"capabilities":{}}"#,
            deadline,
        )?;
        if !bidi_ok(&r) {
            return Err("BiDi: sesión no creada.".into());
        }
        let mut bidi = Self {
            ws,
            context: String::new(),
            next: 2,
            deadline,
        };
        bidi.context = bidi.find_context(deadline)?;
        Ok(bidi)
    }

    /// Reutiliza la ventana que Firefox abrió al arrancar.
    fn find_context(&mut self, deadline: Instant) -> Result<String, String> {
        let id = self.take_id();
        let mut ctx = bidi_cmd(
            &mut self.ws,
            id,
            "browsingContext.getTree",
            r#"{}"#,
            deadline,
        )
        .ok()
        .and_then(|r| {
            r.pointer("/result/contexts/0/context")
                .and_then(|x| x.as_str())
                .map(|s| s.to_string())
        })
        .unwrap_or_default();
        if ctx.is_empty() {
            let id = self.take_id();
            let r = bidi_cmd(
                &mut self.ws,
                id,
                "browsingContext.create",
                r#"{"type":"window"}"#,
                deadline,
            )?;
            ctx = r
                .pointer("/result/context")
                .and_then(|x| x.as_str())
                .unwrap_or("")
                .to_string();
        }
        if ctx.is_empty() {
            Err("BiDi: sin ventana.".into())
        } else {
            Ok(ctx)
        }
    }

    fn take_id(&mut self) -> u32 {
        let id = self.next;
        self.next += 1;
        id
    }

    pub(crate) fn set_deadline(&mut self, deadline: Instant) {
        self.deadline = deadline;
    }

    pub(crate) fn navigate(&mut self, url: &str) -> Result<(), String> {
        let id = self.take_id();
        let params = serde_json::json!({ "context": self.context, "url": url }).to_string();
        let r = bidi_cmd(
            &mut self.ws,
            id,
            "browsingContext.navigate",
            &params,
            self.deadline,
        )?;
        if bidi_ok(&r) {
            Ok(())
        } else {
            Err("BiDi: navegación rechazada.".into())
        }
    }

    /// Evalúa JavaScript en la página y devuelve el valor serializable.
    pub(crate) fn eval(&mut self, expression: &str) -> Result<serde_json::Value, String> {
        let id = self.take_id();
        let params = serde_json::json!({
            "expression": expression,
            "target": { "context": self.context },
            "awaitPromise": true,
            "resultOwnership": "root",
        })
        .to_string();
        let r = bidi_cmd(&mut self.ws, id, "script.evaluate", &params, self.deadline)?;
        let result = r
            .pointer("/result/result")
            .cloned()
            .unwrap_or(serde_json::Value::Null);
        if result.get("type").and_then(|t| t.as_str()) == Some("exception") {
            // Un error JS (p.ej. `document.body` aún no existe) no invalida la
            // sesión: se trata como valor vacío.
            return Ok(serde_json::Value::Null);
        }
        Ok(result
            .get("value")
            .cloned()
            .unwrap_or(serde_json::Value::Null))
    }

    pub(crate) fn eval_string(&mut self, expression: &str) -> String {
        self.eval(expression)
            .ok()
            .and_then(|v| v.as_str().map(|s| s.to_string()))
            .unwrap_or_default()
    }

    /// Cierre ordenado (flush de cookies/perfil). Best-effort y con deadline
    /// corto: muchos navegadores cierran el socket sin responder.
    pub(crate) fn close(&mut self) {
        let id = self.take_id();
        let _ = bidi_cmd(
            &mut self.ws,
            id,
            "browser.close",
            r#"{}"#,
            Instant::now() + Duration::from_secs(2),
        );
    }
}

/// ¿Hay un navegador válido para importar pedidos (CDP o BiDi)?
pub(crate) fn orders_supported() -> bool {
    matches!(
        detect(),
        DefaultBrowser::Chromium(_) | DefaultBrowser::Firefox(_)
    )
}

fn edge_login(
    confirm: &str,
    port: u16,
    profile: &std::path::Path,
    deadline: Instant,
) -> Result<(Child, String), String> {
    let exe = crate::meta_auth::edge_path()?;
    let mut child = launch_chromium(&exe, port, profile, confirm).map_err(|e| {
        format!(
            "{}: {e}",
            crate::tr(&crate::cur_lang(), "No se pudo abrir el navegador")
        )
    })?;
    center_window(child.id());
    match wait_callback(port, deadline) {
        Ok(url) => Ok((child, url)),
        Err(e) => {
            let _ = child.kill();
            Err(e)
        }
    }
}

/// Abre el login en el navegador predeterminado y espera el redirect.
/// Si falla, reintenta con Edge. Devuelve (proceso, url de retorno).
pub fn login(
    confirm: &str,
    port: u16,
    profile: &std::path::Path,
) -> Result<(Child, String), String> {
    let deadline = Instant::now() + Duration::from_secs(600);
    match detect() {
        DefaultBrowser::Firefox(exe) => {
            crate::meta_auth::note("sso", &format!("navegador: Firefox {exe}"));
            match launch_firefox(&exe, port, profile) {
                Ok(mut child) => {
                    center_window(child.id());
                    match bidi_wait(port, deadline, confirm) {
                        Ok(url) => {
                            crate::meta_auth::note("sso", "callback ok (Firefox)");
                            Ok((child, url))
                        }
                        Err(e) => {
                            crate::meta_auth::note(
                                "sso",
                                &format!("BiDi fallo: {e}; reintento Edge"),
                            );
                            let _ = child.kill();
                            edge_login(confirm, port, profile, deadline)
                        }
                    }
                }
                Err(e) => {
                    crate::meta_auth::note(
                        "sso",
                        &format!("lanzar Firefox fallo: {e}; reintento Edge"),
                    );
                    edge_login(confirm, port, profile, deadline)
                }
            }
        }
        DefaultBrowser::Chromium(exe) => {
            crate::meta_auth::note("sso", &format!("navegador: Chromium {exe}"));
            match launch_chromium(&exe, port, profile, confirm) {
                Ok(mut child) => {
                    center_window(child.id());
                    match wait_callback(port, deadline) {
                        Ok(url) => {
                            crate::meta_auth::note("sso", "callback ok (Chromium)");
                            Ok((child, url))
                        }
                        Err(e) => {
                            crate::meta_auth::note(
                                "sso",
                                &format!("CDP fallo: {e}; reintento Edge"),
                            );
                            let _ = child.kill();
                            edge_login(confirm, port, profile, deadline)
                        }
                    }
                }
                Err(e) => {
                    crate::meta_auth::note(
                        "sso",
                        &format!("lanzar Chromium fallo: {e}; reintento Edge"),
                    );
                    edge_login(confirm, port, profile, deadline)
                }
            }
        }
        DefaultBrowser::Other => {
            crate::meta_auth::note("sso", "navegador: otro/Edge");
            edge_login(confirm, port, profile, deadline)
        }
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::time::{Duration, Instant};

    /// Verifica que BiDi espera eventos en vez de abortar por un timeout de
    /// socket (EAGAIN) y que reutiliza la ventana inicial de Firefox.
    ///
    /// `cargo test firefox_bidi_waits -- --ignored --test-threads=1`
    #[test]
    #[ignore = "abre una ventana real de Firefox durante ~10 s"]
    fn firefox_bidi_waits() {
        let Some(exe) = which("firefox") else {
            eprintln!("firefox no instalado; test omitido");
            return;
        };
        let profile = std::env::temp_dir().join(format!("qd-ff-test-{}", std::process::id()));
        std::fs::create_dir_all(&profile).expect("crear perfil");
        let port = {
            let l = TcpListener::bind("127.0.0.1:0").expect("puerto libre");
            l.local_addr().expect("addr").port()
        };
        let mut child = launch_firefox(&exe, port, &profile).expect("lanzar Firefox");
        let deadline = Instant::now() + Duration::from_secs(10);
        let started = Instant::now();
        let result = bidi_wait(port, deadline, "data:text/html,<title>QD test</title>ok");
        let elapsed = started.elapsed();
        let _ = child.kill();
        let _ = child.wait();
        std::fs::remove_dir_all(&profile).ok();

        assert!(
            elapsed >= Duration::from_secs(8),
            "BiDi abortó demasiado pronto ({elapsed:?}): {result:?}"
        );
        assert!(
            matches!(&result, Err(e) if e.contains("tiempo agotado")),
            "resultado inesperado: {result:?}"
        );
    }
}
