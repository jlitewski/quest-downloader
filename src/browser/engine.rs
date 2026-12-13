//! Minimal abstraction over a protocol-driven browser.
//!
//! Chromium speaks CDP and Firefox WebDriver BiDi. Order capture, login
//! and Rift downloads use this interface; each engine implements what it
//! can and optional capabilities (network/cookies) have default values.

use serde_json::Value;

use crate::error::{QdError, QdResult};

/// Network body associated with a URL, returned by engines with capture.
pub(crate) struct NetworkBody {
    pub url: String,
    pub body: String,
}

/// Diagnostic counters for one network capture batch.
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

/// Result of one network capture batch.
#[derive(Default)]
pub(crate) struct NetworkBatch {
    pub bodies: Vec<NetworkBody>,
    pub stats: NetworkStats,
}

pub(crate) trait Engine {
    fn navigate(&mut self, url: &str) -> QdResult<()>;

    /// Evaluates JavaScript and returns the serializable value.
    fn eval(&mut self, expression: &str) -> QdResult<Value>;

    /// Same as [`Engine::eval`], but returns strings only.
    fn eval_string(&mut self, expression: &str) -> String {
        self.eval(expression)
            .ok()
            .and_then(|v| v.as_str().map(str::to_string))
            .unwrap_or_default()
    }

    /// Evaluation that awaits promises (used by the order paginator).
    fn eval_async(&mut self, expression: &str) -> String {
        self.eval_string(expression)
    }

    /// Orderly close (profile/cookie flush). Best-effort.
    fn close(&mut self) {}

    /// Enables network capture if the engine supports it.
    fn network_enable(&mut self) -> QdResult<()> {
        Ok(())
    }

    /// Processes network events for `secs` and returns the bodies received.
    fn network_pump(&mut self, _secs: u64) -> NetworkBatch {
        NetworkBatch::default()
    }

    /// POST body of the order query seen on the network (if any).
    fn take_order_query(&mut self) -> Option<String> {
        None
    }

    /// Cookie header of the web session (for Rift downloads).
    fn cookies(&mut self) -> QdResult<String> {
        Err(QdError::unsupported(crate::lang::m(
            &crate::cur_lang(),
            "The engine does not expose cookies.",
            "El motor no expone cookies.",
        )))
    }
}
