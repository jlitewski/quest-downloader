//! Background task bookkeeping.
//!
//! Every long-running operation (sync, order import, linking, download plan,
//! verification, search) owns one [`TaskState`]. Workers report completion with
//! an [`crate::model::AsyncMsg`]; the event pump calls [`TaskState::finish`].
//! Because the flag can only be cleared through that method, a missing or
//! duplicated completion shows up in the log instead of leaving the UI busy
//! forever with no explanation.

/// State of one background operation.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum TaskState {
    #[default]
    Idle,
    Running,
    /// A re-run was requested while running; [`TaskState::finish`] reports it.
    Queued,
}

impl TaskState {
    pub(crate) fn is_busy(self) -> bool {
        self != Self::Idle
    }

    /// Marks the operation as running. Returns `false` when it already was, so
    /// the caller must not start a second worker.
    pub(crate) fn start(&mut self) -> bool {
        if self.is_busy() {
            return false;
        }
        *self = Self::Running;
        true
    }

    /// Requests one more run after the current one. No-op when idle.
    pub(crate) fn queue(&mut self) {
        if self.is_busy() {
            *self = Self::Queued;
        }
    }

    /// Ends the operation and reports whether a re-run is due.
    ///
    /// Finishing an idle task means a completion arrived without a start (or
    /// arrived twice); it is logged so the mismatch is visible.
    pub(crate) fn finish(&mut self, name: &str) -> bool {
        let queued = *self == Self::Queued;
        if *self == Self::Idle {
            crate::meta_auth::note("task", &format!("{name}: completion while idle"));
        }
        *self = Self::Idle;
        queued
    }
}

/// Every operation that can keep the UI busy, in one place.
#[derive(Default)]
pub(crate) struct Tasks {
    /// Library sync and order import share the Meta session: only one runs.
    pub(crate) sync: TaskState,
    pub(crate) verify: TaskState,
    pub(crate) link: TaskState,
    pub(crate) plan: TaskState,
    pub(crate) search: TaskState,
    pub(crate) covers: TaskState,
}

impl Tasks {
    /// Any operation still running (drives repaint and the busy indicator).
    pub(crate) fn any_busy(&self) -> bool {
        self.sync.is_busy()
            || self.verify.is_busy()
            || self.link.is_busy()
            || self.plan.is_busy()
            || self.search.is_busy()
            || self.covers.is_busy()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn start_is_exclusive_and_finish_clears() {
        let mut t = TaskState::Idle;
        assert!(t.start());
        assert!(t.is_busy());
        assert!(!t.start(), "a busy task must not start twice");
        assert!(!t.finish("test"));
        assert!(!t.is_busy());
    }

    #[test]
    fn queued_completion_requests_one_rerun() {
        let mut t = TaskState::Idle;
        t.queue();
        assert!(!t.is_busy(), "queue must not start an idle task");
        assert!(t.start());
        t.queue();
        t.queue();
        assert!(t.finish("test"), "queued run must be reported");
        assert!(t.start(), "caller reruns the queued work");
        assert!(!t.finish("test"), "only one rerun is queued");
    }

    #[test]
    fn any_busy_tracks_every_lane() {
        let mut tasks = Tasks::default();
        assert!(!tasks.any_busy());
        macro_rules! lane {
            ($field:ident) => {{
                tasks.$field.start();
                assert!(tasks.any_busy(), concat!(stringify!($field), " not busy"));
                tasks.$field.finish("test");
                assert!(
                    !tasks.any_busy(),
                    concat!(stringify!($field), " still busy")
                );
            }};
        }
        lane!(sync);
        lane!(verify);
        lane!(link);
        lane!(plan);
        lane!(search);
        lane!(covers);
    }
}
