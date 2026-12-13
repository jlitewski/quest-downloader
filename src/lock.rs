//! Shared synchronization utilities.

use std::sync::{Mutex, MutexGuard};

/// Locks `m`, recovering the data even if another thread panicked.
///
/// The protected data is counters, states and snapshots: a poison does not
/// make them inconsistent, so continuing is preferable to propagating the panic.
pub(crate) fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|e| e.into_inner())
}
