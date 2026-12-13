//! Firefox: lanzamiento y sesión WebDriver BiDi.

use std::process::{Child, Command};
use std::time::{Duration, Instant};

use super::engine::Engine;
use super::ws::Ws;
use crate::error::{QdError, QdResult};
use serde_json::Value;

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

pub(crate) fn launch_firefox(
    exe: &str,
    port: u16,
    profile: &std::path::Path,
) -> std::io::Result<Child> {
    // Sin URL: la navegación la ordena BiDi (una sola ventana).
    launch_firefox_url(exe, port, profile, "about:blank", false)
}

fn bidi_cmd(
    ws: &mut Ws,
    id: u32,
    method: &str,
    params: &str,
    deadline: Instant,
) -> QdResult<Value> {
    ws.send_text(&format!(
        r#"{{"id":{id},"method":"{method}","params":{params}}}"#
    ))?;
    loop {
        if Instant::now() > deadline {
            return Err(QdError::timeout("BiDi"));
        }
        let text = match ws.recv_text() {
            Ok(t) => t,
            Err(e) if e.is_timeout() => continue,
            Err(e) => return Err(e),
        };
        let v: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if v.get("id").and_then(|x| x.as_u64()) == Some(id as u64) {
            return Ok(v);
        }
        if v.get("type").and_then(|t| t.as_str()) == Some("error") {
            return Err(QdError::protocol(
                v.get("message")
                    .and_then(|x| x.as_str())
                    .unwrap_or("BiDi error"),
            ));
        }
        // eventos que lleguen antes de tiempo se ignoran aquí
    }
}

fn bidi_ok(r: &Value) -> bool {
    r.get("result").is_some() || r.get("type").and_then(|t| t.as_str()) == Some("success")
}

/// Espera el redirect oculus:// vía WebDriver BiDi (Firefox).
pub(crate) fn bidi_wait(port: u16, deadline: Instant, url: &str) -> QdResult<String> {
    let mut ws = loop {
        if Instant::now() > deadline {
            return Err(QdError::timeout("BiDi"));
        }
        match Ws::connect("127.0.0.1", port, "/session") {
            Ok(w) => {
                w.stream
                    .set_read_timeout(Some(Duration::from_secs(1)))
                    .map_err(|e| QdError::io("WebSocket", e))?;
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
        return Err(QdError::protocol("BiDi: sesión no creada."));
    }
    let r = bidi_cmd(
        &mut ws,
        2,
        "session.subscribe",
        r#"{"events":["network.beforeRequestSent","browsingContext.navigationStarted"]}"#,
        deadline,
    )?;
    if !bidi_ok(&r) {
        return Err(QdError::protocol("BiDi: suscripción rechazada."));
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
        return Err(QdError::protocol("BiDi: sin ventana."));
    }
    let nav = serde_json::json!({ "context": ctx, "url": url }).to_string();
    let r = bidi_cmd(&mut ws, id, "browsingContext.navigate", &nav, deadline)?;
    if !bidi_ok(&r) {
        return Err(QdError::protocol("BiDi: navegación rechazada."));
    }
    loop {
        if Instant::now() > deadline {
            return Err(QdError::timeout("BiDi"));
        }
        let text = match ws.recv_text() {
            Ok(t) => t,
            Err(e) if e.is_timeout() => continue,
            Err(e) => return Err(e),
        };
        let ev: Value = serde_json::from_str(&text).unwrap_or(Value::Null);
        if ev.get("type").and_then(|t| t.as_str()) != Some("event") {
            continue;
        }
        let params = ev.get("params").cloned().unwrap_or(Value::Null);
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
/// importación de pedidos.
pub(crate) struct Bidi {
    ws: Ws,
    context: String,
    next: u32,
    deadline: Instant,
}

impl Bidi {
    pub(crate) fn connect(port: u16, deadline: Instant) -> QdResult<Self> {
        let mut ws = loop {
            if Instant::now() > deadline {
                return Err(QdError::timeout("BiDi"));
            }
            match Ws::connect("127.0.0.1", port, "/session") {
                Ok(w) => {
                    w.stream
                        .set_read_timeout(Some(Duration::from_secs(1)))
                        .map_err(|e| QdError::io("WebSocket", e))?;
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
            return Err(QdError::protocol("BiDi: sesión no creada."));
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
    fn find_context(&mut self, deadline: Instant) -> QdResult<String> {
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
            Err(QdError::protocol("BiDi: sin ventana."))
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

    pub(crate) fn navigate(&mut self, url: &str) -> QdResult<()> {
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
            Err(QdError::protocol("BiDi: navegación rechazada."))
        }
    }

    /// Evalúa JavaScript en la página y devuelve el valor serializable.
    pub(crate) fn eval(&mut self, expression: &str) -> QdResult<Value> {
        let id = self.take_id();
        let params = serde_json::json!({
            "expression": expression,
            "target": { "context": self.context },
            "awaitPromise": true,
            "resultOwnership": "root",
        })
        .to_string();
        let r = bidi_cmd(&mut self.ws, id, "script.evaluate", &params, self.deadline)?;
        let result = r.pointer("/result/result").cloned().unwrap_or(Value::Null);
        if result.get("type").and_then(|t| t.as_str()) == Some("exception") {
            // Un error JS (p.ej. `document.body` aún no existe) no invalida la
            // sesión: se trata como valor vacío.
            return Ok(Value::Null);
        }
        Ok(result.get("value").cloned().unwrap_or(Value::Null))
    }
}

impl Engine for Bidi {
    fn navigate(&mut self, url: &str) -> QdResult<()> {
        Bidi::navigate(self, url)
    }

    fn eval(&mut self, expression: &str) -> QdResult<Value> {
        Bidi::eval(self, expression)
    }

    fn close(&mut self) {
        // Cierre ordenado (flush de cookies/perfil). Best-effort y con
        // deadline corto: muchos navegadores cierran el socket sin responder.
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
