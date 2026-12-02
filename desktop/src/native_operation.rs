//! Desktop facade over `canopi_support::executor::Executor`: maps legacy operation classes,
//! immediate admission caps, and synchronous exit write-drains onto the shared lane executor
//! (ADR 0023, ADR 0025, 2.1-M28; until N1's typed `commands!` step retires the wrapper).

use canopi_support::executor::{
    CancelToken, Deadline, Executor, ExecutorLane, LANES, LaneConfig, OpSpec,
};
use canopi_types::failure::{Failure, FailureCode, Lane};
#[cfg(test)]
use std::sync::OnceLock;
use std::{
    future::Future,
    sync::Arc,
    time::{Duration, Instant},
};
use tokio::sync::{OwnedSemaphorePermit, Semaphore, TryAcquireError};

const OPERATION_CLASSES: [NativeOperationClass; 5] = [
    NativeOperationClass::Catalog,
    NativeOperationClass::UserData,
    NativeOperationClass::Local,
    NativeOperationClass::Network,
    NativeOperationClass::Raster,
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum NativeOperationClass {
    Catalog,
    UserData,
    Local,
    Network,
    /// LiDAR import, analysis and display preparation (U50(1)): their own
    /// class, so raster work never fills the Local slots that saves, loads and
    /// Site data sampling need.
    Raster,
}

impl NativeOperationClass {
    const fn index(self) -> usize {
        match self {
            Self::Catalog => 0,
            Self::UserData => 1,
            Self::Local => 2,
            Self::Network => 3,
            Self::Raster => 4,
        }
    }

    const fn as_str(self) -> &'static str {
        match self {
            Self::Catalog => "catalog",
            Self::UserData => "user-data",
            Self::Local => "local",
            Self::Network => "network",
            Self::Raster => "raster",
        }
    }

    /// The lane this class is on the wire (2.1-M420): today's Raster class is the library's.
    pub const fn lane(self) -> Lane {
        match self {
            Self::Catalog => Lane::Catalog,
            Self::UserData => Lane::UserData,
            Self::Local => Lane::Local,
            Self::Network => Lane::Network,
            Self::Raster => Lane::Library,
        }
    }

    const fn executor_lane(self) -> ExecutorLane {
        match self {
            Self::Catalog => ExecutorLane::Catalog,
            Self::UserData => ExecutorLane::UserData,
            Self::Local => ExecutorLane::Local,
            Self::Network => ExecutorLane::Network,
            Self::Raster => ExecutorLane::Library,
        }
    }
}

/// A run the executor settled without the work's own result. `op` is the label the run
/// was admitted under: a typed command's dotted op constant.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ExecutorError {
    /// The class's admission was full; the work never ran.
    Busy {
        /// The full class.
        class: NativeOperationClass,
        /// The refused run's label.
        op: &'static str,
    },
    /// The executor is closed; the work never ran.
    Unavailable {
        /// The refused run's label.
        op: &'static str,
    },
    /// The work panicked; its permits are freed and the panic is not resumed.
    Panicked {
        /// The run's label.
        op: &'static str,
    },
    /// The work's blocking task could not be joined.
    JoinFailed {
        /// The run's label.
        op: &'static str,
    },
}

impl ExecutorError {
    /// The catalogue code of this settlement.
    pub const fn code(self) -> FailureCode {
        match self {
            Self::Busy { class, .. } => FailureCode::Busy { lane: class.lane() },
            Self::Unavailable { .. } => FailureCode::Unavailable,
            Self::Panicked { .. } => FailureCode::Panicked,
            Self::JoinFailed { .. } => FailureCode::JoinFailed,
        }
    }
}

/// A typed command's failure: the settlement's code, for the op the run was admitted under.
impl From<ExecutorError> for Failure {
    fn from(error: ExecutorError) -> Self {
        let op = match error {
            ExecutorError::Busy { op, .. }
            | ExecutorError::Unavailable { op }
            | ExecutorError::Panicked { op }
            | ExecutorError::JoinFailed { op } => op,
        };
        Failure::new(error.code(), op)
    }
}

/// A String command's rejection, byte for byte the text it had before the executor was
/// typed: the frontend's busy matchers read it until N1 and N2 type their commands
/// (2.1-M41), and a panic reads as a failed task, as it did when it was resumed.
impl From<ExecutorError> for String {
    fn from(error: ExecutorError) -> Self {
        match error {
            ExecutorError::Busy { class, .. } => {
                format!("Native {} operations are busy; try again", class.as_str())
            }
            ExecutorError::Unavailable { op } => {
                format!("{op} native operation executor is unavailable")
            }
            ExecutorError::Panicked { op } | ExecutorError::JoinFailed { op } => {
                format!("{op} native operation task failed")
            }
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeOperationClassLimits {
    admitted: usize,
    running: usize,
}

impl NativeOperationClassLimits {
    pub const fn new(admitted: usize, running: usize) -> Self {
        Self { admitted, running }
    }

    fn validate(self, class: NativeOperationClass) -> Result<(), String> {
        if self.running == 0 {
            return Err(format!(
                "Native {} operation running capacity must be greater than zero",
                class.as_str(),
            ));
        }
        if self.admitted < self.running {
            return Err(format!(
                "Native {} operation admission capacity must be at least its running capacity",
                class.as_str(),
            ));
        }
        Ok(())
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct NativeOperationLimits {
    classes: [NativeOperationClassLimits; 5],
}

impl NativeOperationLimits {
    pub const fn new(
        catalog: NativeOperationClassLimits,
        user_data: NativeOperationClassLimits,
        local: NativeOperationClassLimits,
        network: NativeOperationClassLimits,
        raster: NativeOperationClassLimits,
    ) -> Self {
        Self {
            classes: [catalog, user_data, local, network, raster],
        }
    }

    #[cfg(test)]
    const fn uniform(limits: NativeOperationClassLimits) -> Self {
        Self::new(limits, limits, limits, limits, limits)
    }

    pub const fn production() -> Self {
        Self::new(
            NativeOperationClassLimits::new(8, 1),
            NativeOperationClassLimits::new(8, 1),
            NativeOperationClassLimits::new(6, 2),
            NativeOperationClassLimits::new(12, 4),
            NativeOperationClassLimits::new(4, 2),
        )
    }

    pub const fn for_class(self, class: NativeOperationClass) -> NativeOperationClassLimits {
        self.classes[class.index()]
    }

    fn to_lane_configs(self) -> [LaneConfig; 6] {
        let mut lanes = LANES;
        for class in OPERATION_CLASSES {
            let class_limits = self.for_class(class);
            let lane_idx = class.executor_lane().index();
            lanes[lane_idx] = LaneConfig {
                workers: class_limits.running,
                queue_bound: class_limits.admitted.max(1),
                ..lanes[lane_idx]
            };
        }
        lanes
    }
}

#[derive(Clone)]
pub struct NativeOperationExecutor {
    classes: [NativeOperationClassExecutor; 5],
    #[cfg(test)]
    limits: NativeOperationLimits,
    #[cfg(not(test))]
    inner: Executor,
    #[cfg(test)]
    inner: Arc<OnceLock<Executor>>,
}

impl NativeOperationExecutor {
    /// Builds a desktop executor bound to `handle` immediately (production path from `lib.rs`).
    pub fn new_with_handle(
        handle: tokio::runtime::Handle,
        limits: NativeOperationLimits,
    ) -> Result<Self, String> {
        for class in OPERATION_CLASSES {
            limits.for_class(class).validate(class)?;
        }
        let executor =
            Executor::with_lanes(handle, limits.to_lane_configs(), None).map_err(str::to_owned)?;
        #[cfg(test)]
        let inner = {
            let cell = Arc::new(OnceLock::new());
            let _ = cell.set(executor);
            cell
        };
        #[cfg(not(test))]
        let inner = executor;
        Ok(Self {
            classes: OPERATION_CLASSES
                .map(|class| NativeOperationClassExecutor::new(limits.for_class(class))),
            #[cfg(test)]
            limits,
            inner,
        })
    }

    #[expect(
        clippy::expect_used,
        reason = "the production limits are constants validated by tests"
    )]
    pub fn production_with_handle(handle: tokio::runtime::Handle) -> Self {
        Self::new_with_handle(handle, NativeOperationLimits::production())
            .expect("production native operation limits must be valid")
    }

    #[cfg(test)]
    pub fn new(limits: NativeOperationLimits) -> Result<Self, String> {
        for class in OPERATION_CLASSES {
            limits.for_class(class).validate(class)?;
        }
        let inner = Arc::new(OnceLock::new());
        if let Ok(handle) = tokio::runtime::Handle::try_current()
            && let Ok(executor) = Executor::with_lanes(handle, limits.to_lane_configs(), None)
        {
            let _ = inner.set(executor);
        }
        Ok(Self {
            classes: OPERATION_CLASSES
                .map(|class| NativeOperationClassExecutor::new(limits.for_class(class))),
            limits,
            inner,
        })
    }

    #[cfg(test)]
    pub fn production() -> Self {
        match Self::new(NativeOperationLimits::production()) {
            Ok(executor) => executor,
            Err(error) => panic!("production native operation limits must be valid: {error}"),
        }
    }

    fn installed_executor(&self) -> Option<&Executor> {
        #[cfg(not(test))]
        {
            Some(&self.inner)
        }
        #[cfg(test)]
        {
            self.inner.get()
        }
    }

    fn support_executor(&self) -> &Executor {
        #[cfg(not(test))]
        {
            &self.inner
        }
        #[cfg(test)]
        {
            self.inner.get_or_init(|| {
                let handle = resolve_runtime_handle();
                Executor::with_lanes(handle.clone(), self.limits.to_lane_configs(), None)
                    .unwrap_or_else(|_| Executor::new(handle))
            })
        }
    }

    /// Returns `true` once the underlying executor has been closed for shutdown.
    #[must_use]
    pub fn is_closed(&self) -> bool {
        self.installed_executor().is_some_and(Executor::is_closed)
    }

    /// Spawns an executor-tracked async task (ADR 0025), replacing detached spawns.
    #[must_use]
    pub fn spawn_tracked<F>(&self, fut: F) -> bool
    where
        F: Future<Output = ()> + Send + 'static,
    {
        self.support_executor().spawn_tracked(fut)
    }

    /// Run a String command's `work` in `class`: an executor settlement rejects with the
    /// text it always has ([`ExecutorError`]'s String rendering).
    pub async fn run<T, F>(
        &self,
        class: NativeOperationClass,
        label: &'static str,
        work: F,
    ) -> Result<T, String>
    where
        T: Send + 'static,
        F: FnOnce() -> Result<T, String> + Send + 'static,
    {
        self.run_typed(class, label, work).await
    }

    /// Run `work` in `class` under `op`, admitted at once or refused [`ExecutorError::Busy`]
    /// with no spawn, then executed on `canopi_support::executor::Executor`. The work's own
    /// error passes through unchanged; an executor settlement becomes `E` (a typed command's
    /// `Failure`). A caller that goes away does not stop started work: it runs to its end,
    /// logs its settlement and frees its permits.
    pub async fn run_typed<T, E, F>(
        &self,
        class: NativeOperationClass,
        op: &'static str,
        work: F,
    ) -> Result<T, E>
    where
        T: Send + 'static,
        E: From<ExecutorError> + Send + 'static,
        F: FnOnce() -> Result<T, E> + Send + 'static,
    {
        let class_exec = &self.classes[class.index()];
        let admission_permit = match Arc::clone(&class_exec.admission).try_acquire_owned() {
            Ok(permit) => permit,
            Err(TryAcquireError::NoPermits) => {
                return Err(settled(class, ExecutorError::Busy { class, op }).into());
            }
            Err(TryAcquireError::Closed) => return Err(unavailable(class, op).into()),
        };

        let spec =
            OpSpec::interactive(op, class.executor_lane()).with_deadline(Deadline::Unbounded);
        let outcome = self
            .support_executor()
            .run(spec, None, CancelToken::new(), move |_token| {
                let _permit = admission_permit;
                Ok(work())
            })
            .await;

        match outcome {
            Ok(result) => result,
            Err(failure) => match failure.code {
                FailureCode::Busy { .. } => {
                    Err(settled(class, ExecutorError::Busy { class, op }).into())
                }
                FailureCode::Unavailable => Err(unavailable(class, op).into()),
                FailureCode::Panicked => Err(settled(class, ExecutorError::Panicked { op }).into()),
                _ => Err(settled(class, ExecutorError::JoinFailed { op }).into()),
            },
        }
    }

    #[cfg(test)]
    fn close_for_test(&self, class: NativeOperationClass) {
        self.classes[class.index()].admission.close();
    }

    /// The bounded exit flush, for an exit nothing asked first (the NSIS installer's Restart
    /// Manager close ends Canopi with `RunEvent::Exit` only; 2.1-M82): waits up to `deadline` for
    /// every admitted write-class operation to settle, so a Design, Draft or settings write the
    /// frontend already sent lands whole, and admits no write after, since Canopi is exiting. A
    /// poll of the admission permits, so it needs no runtime on the exiting event-loop thread.
    /// True when every write settled in time.
    pub fn drain_writes_before_exit(&self, deadline: Duration) -> bool {
        let drain = self.hold_writes_for_exit(deadline, None);
        let writes_settled = drain.settled();
        let tracked_settled = drain.keep_and_drain_tracked();
        writes_settled && tracked_settled
    }

    /// The exit flush for an exit Canopi starts itself (the update's restart, its Windows
    /// installer): waits up to `deadline` for the admitted write-class operations to settle and
    /// holds their admission, so no write starts while the [`ExitDrain`] lives. `caller` is the
    /// write class the calling operation runs in, whose own admission it leaves out. An exit that
    /// does not happen drops the drain, and writes are admitted again.
    pub fn hold_writes_for_exit(
        &self,
        deadline: Duration,
        caller: Option<NativeOperationClass>,
    ) -> ExitDrain {
        let until = Instant::now() + deadline;
        let mut drain = ExitDrain {
            held: Vec::new(),
            settled: true,
            executor: self.installed_executor().cloned(),
            until,
        };
        for class in WRITE_CLASSES {
            let executor = &self.classes[class.index()];
            let own = usize::from(caller == Some(class));
            let wanted = u32::try_from(executor.admitted.saturating_sub(own)).unwrap_or(u32::MAX);
            loop {
                if let Ok(permits) = Arc::clone(&executor.admission).try_acquire_many_owned(wanted)
                {
                    drain.held.push(permits);
                    break;
                }
                if Instant::now() >= until {
                    // Info, not warn: warn and error belong to the failure logger (R15), and nothing
                    // shows a user an exit that is already under way; the log keeps the record.
                    tracing::info!(
                        native_operation_class = class.as_str(),
                        "Exit flush reached its deadline with writes still running",
                    );
                    drain.settled = false;
                    return drain;
                }
                std::thread::sleep(EXIT_FLUSH_POLL);
            }
        }
        drain
    }

    #[cfg(test)]
    fn available_admission_for_test(&self, class: NativeOperationClass) -> usize {
        self.classes[class.index()].admission.available_permits()
    }

    #[cfg(test)]
    fn in_flight_count_for_test(&self) -> usize {
        self.inner.get().map_or(0, |exec| exec.in_flight().len())
    }

    #[cfg(test)]
    pub(crate) fn close_for_shutdown_test(&self) {
        self.support_executor().close();
    }
}

#[cfg(test)]
fn resolve_runtime_handle() -> tokio::runtime::Handle {
    tokio::runtime::Handle::try_current().unwrap_or_else(|_| {
        let tauri::async_runtime::RuntimeHandle::Tokio(handle) = tauri::async_runtime::handle();
        handle
    })
}

#[derive(Clone)]
struct NativeOperationClassExecutor {
    admission: Arc<Semaphore>,
    admitted: usize,
}

impl NativeOperationClassExecutor {
    fn new(limits: NativeOperationClassLimits) -> Self {
        Self {
            admission: Arc::new(Semaphore::new(limits.admitted)),
            admitted: limits.admitted,
        }
    }
}

/// How long an exit waits for the writes already sent to land.
pub const EXIT_DRAIN_DEADLINE: Duration = Duration::from_secs(2);

/// The write classes' admission, held by an exit: no write starts while it lives. Dropped, the
/// writes are admitted again (an exit that did not happen); kept, never again (an exit under way).
#[must_use = "dropping the drain admits writes again"]
pub struct ExitDrain {
    held: Vec<OwnedSemaphorePermit>,
    settled: bool,
    executor: Option<Executor>,
    until: Instant,
}

impl ExitDrain {
    /// Whether every write settled before the deadline.
    pub fn settled(&self) -> bool {
        self.settled
    }

    /// Keeps the admission for good, closes the underlying executor, and drains tracked tasks
    /// within the remaining deadline budget: Canopi is exiting.
    pub fn keep(self) {
        let _ = self.keep_and_drain_tracked();
    }

    fn keep_and_drain_tracked(self) -> bool {
        for permits in self.held {
            permits.forget();
        }
        let Some(executor) = self.executor else {
            return true;
        };
        executor.close();
        while executor.tracked_count() > 0 {
            if Instant::now() >= self.until {
                tracing::info!(
                    tracked_active = executor.tracked_count(),
                    "Exit flush reached its deadline with tracked tasks still running",
                );
                return false;
            }
            std::thread::sleep(EXIT_FLUSH_POLL);
        }
        true
    }
}

/// The classes whose operations write user work: Design, Draft and settings writes.
const WRITE_CLASSES: [NativeOperationClass; 2] =
    [NativeOperationClass::UserData, NativeOperationClass::Local];

/// How often the exit flush looks again for the write classes to settle.
const EXIT_FLUSH_POLL: Duration = Duration::from_millis(5);

/// A closed executor refused `op`: the work never ran.
fn unavailable(class: NativeOperationClass, op: &'static str) -> ExecutorError {
    settled(class, ExecutorError::Unavailable { op })
}

/// `error`, the executor's own settlement in `class`, through the failure logger: logged at
/// its catalogue row's level and kept for the problem report.
fn settled(class: NativeOperationClass, error: ExecutorError) -> ExecutorError {
    crate::logging::log_failure(&Failure::from(error), Some(class.lane()));
    error
}

#[cfg(test)]
mod tests;
