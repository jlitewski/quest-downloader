//! Abstracción mínima sobre un navegador controlado por protocolo.
//!
//! Chromium habla CDP y Firefox WebDriver BiDi. La captura de pedidos, el
//! login y las descargas Rift usan esta interfaz; cada motor implementa lo que
//! puede y las capacidades opcionales (red/cookies) tienen valores por defecto.

use serde_json::Value;

use crate::error::{QdError, QdResult};

/// Cuerpo de red asociado a una URL, devuelto por motores con captura.
pub(crate) struct NetworkBody {
    pub url: String,
    pub body: String,
}

/// Contadores de diagnóstico de una tanda de captura de red.
#[derive(Clone, Copy, Default)]
pub(crate) struct NetworkStats {
    pub requests: u32,
    pub finished: u32,
    pub bodies: u32,
}

impl NetworkStats {
    pub(crate) fn add(&mut self, other: Self) {
        self.requests += other.requests;
        self.finished += other.finished;
        self.bodies += other.bodies;
    }
}

/// Resultado de una tanda de captura de red.
#[derive(Default)]
pub(crate) struct NetworkBatch {
    pub bodies: Vec<NetworkBody>,
    pub stats: NetworkStats,
}

pub(crate) trait Engine {
    fn navigate(&mut self, url: &str) -> QdResult<()>;

    /// Evalúa JavaScript y devuelve el valor serializable.
    fn eval(&mut self, expression: &str) -> QdResult<Value>;

    /// Igual que [`Engine::eval`], pero solo devuelve cadenas.
    fn eval_string(&mut self, expression: &str) -> String {
        self.eval(expression)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    /// Evaluación que espera promesas (usada por el paginador de pedidos).
    fn eval_async(&mut self, expression: &str) -> String {
        self.eval_string(expression)
    }

    /// Cierre ordenado (flush de perfil/cookies). Best-effort.
    fn close(&mut self) {}

    /// Activa la captura de red si el motor la soporta.
    fn network_enable(&mut self) -> QdResult<()> {
        Ok(())
    }

    /// Procesa eventos de red durante `secs` y devuelve los cuerpos recibidos.
    fn network_pump(&mut self, _secs: u64) -> NetworkBatch {
        NetworkBatch::default()
    }

    /// Cuerpo POST de la consulta de pedidos vista por la red (si la hay).
    fn take_order_query(&mut self) -> Option<String> {
        None
    }

    /// Cabecera Cookie de la sesión web (para descargas Rift).
    fn cookies(&mut self) -> QdResult<String> {
        Err(QdError::unsupported(crate::lang::m(
            &crate::cur_lang(),
            "El motor no expone cookies.",
            "The engine does not expose cookies.",
        )))
    }
}
