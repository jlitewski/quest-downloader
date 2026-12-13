//! Utilidades de sincronización compartidas.

use std::sync::{Mutex, MutexGuard};

/// Bloquea `m` recuperando el dato aunque otro hilo haya paniqueado.
///
/// Los datos protegidos son contadores, estados y snapshots: un veneno no los
/// vuelve inconsistentes, así que seguir es preferible a propagar el pánico.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
