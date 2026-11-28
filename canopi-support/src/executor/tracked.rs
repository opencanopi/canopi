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

/// Tracks background async tasks spawned through [`super::Executor::spawn_tracked`].
pub(super) struct TrackedTasks {
    state: Arc<TrackedState>,
}

struct TrackedState {
    active: AtomicUsize,
    notify: Notify,
}

impl TrackedTasks {
    pub(super) fn new() -> Self {
        Self {
            state: Arc::new(TrackedState {
                active: AtomicUsize::new(0),
                notify: Notify::new(),
            }),
        }
    }

    pub(super) fn spawn<F>(&self, handle: &Handle, fut: F)
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.state.active.fetch_add(1, Ordering::AcqRel);
        let guard = TrackedTaskGuard {
            state: Arc::clone(&self.state),
        };
        handle.spawn(async move {
            let _guard = guard;
            fut.await;
        });
    }

    pub(super) fn count(&self) -> usize {
        self.state.active.load(Ordering::Acquire)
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
        if self.state.active.fetch_sub(1, Ordering::AcqRel) == 1 {
            self.state.notify.notify_waiters();
        }
    }
}
