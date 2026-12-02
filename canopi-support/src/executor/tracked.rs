//! Executor-tracked async task counter and bounded drain (ADR 0025).

use std::future::Future;
use std::sync::{
    Arc,
    atomic::{AtomicUsize, Ordering},
};
use std::time::Duration;

use tokio::runtime::Handle;
use tokio::sync::Notify;
use tokio::time::Instant;

const CLOSED_BIT: usize = 1 << (usize::BITS - 1);
const COUNT_MASK: usize = !CLOSED_BIT;

/// Tracks background async tasks spawned through [`super::Executor::spawn_tracked`].
///
/// Packs the closed bit and active task count into one `AtomicUsize` so `spawn`
/// and `close` serialize atomically with zero TOCTOU window against `drain`.
pub(super) struct TrackedTasks {
    state: Arc<TrackedState>,
}

struct TrackedState {
    packed: AtomicUsize,
    notify: Notify,
}

impl TrackedTasks {
    pub(super) fn new() -> Self {
        Self {
            state: Arc::new(TrackedState {
                packed: AtomicUsize::new(0),
                notify: Notify::new(),
            }),
        }
    }

    pub(super) fn close(&self) {
        self.state.packed.fetch_or(CLOSED_BIT, Ordering::AcqRel);
    }

    pub(super) fn spawn<F>(&self, handle: &Handle, fut: F) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        let admitted = self
            .state
            .packed
            .fetch_update(Ordering::AcqRel, Ordering::Acquire, |cur| {
                if cur & CLOSED_BIT != 0 || (cur & COUNT_MASK) == COUNT_MASK {
                    return None;
                }
                Some(cur + 1)
            })
            .is_ok();
        if !admitted {
            return false;
        }
        let guard = TrackedTaskGuard {
            state: Arc::clone(&self.state),
        };
        handle.spawn(async move {
            let _guard = guard;
            fut.await;
        });
        true
    }

    pub(super) fn count(&self) -> usize {
        self.state.packed.load(Ordering::Acquire) & COUNT_MASK
    }

    pub(super) async fn drain(&self, deadline: Duration) -> bool {
        let Some(until) = Instant::now().checked_add(deadline) else {
            while self.count() > 0 {
                let notified = self.state.notify.notified();
                if self.count() == 0 {
                    return true;
                }
                notified.await;
            }
            return true;
        };
        loop {
            let notified = self.state.notify.notified();
            if self.count() == 0 {
                return true;
            }
            tokio::select! {
                biased;
                () = notified => {}
                () = tokio::time::sleep_until(until) => {
                    return self.count() == 0;
                }
            }
        }
    }
}

struct TrackedTaskGuard {
    state: Arc<TrackedState>,
}

impl Drop for TrackedTaskGuard {
    fn drop(&mut self) {
        let prev = self.state.packed.fetch_sub(1, Ordering::AcqRel);
        if (prev & COUNT_MASK) == 1 {
            self.state.notify.notify_waiters();
        }
    }
}
