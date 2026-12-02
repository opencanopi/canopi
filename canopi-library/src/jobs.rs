//! Library jobs runner and per-caller channel subscriptions
//! (ADR 0023, ADR 0024, contracts §8; `2.1-M56`).
//!
//! - Two execution slots: [`Slot::Heavy`] (capacity 1, FIFO) and [`Slot::Display`].
//! - All SQLite state transitions delegate to [`crate::repository::jobs_repo`]
//!   under the `library_jobs` CHECK constraints.
//! - Subscribers receive an initial snapshot on subscribe followed by ordered
//!   events over per-caller channels (never a lossy broadcast).

use std::collections::{HashMap, HashSet};
use std::sync::mpsc::{self, Receiver, Sender};

use canopi_types::library::{LibraryJobOutcome, LibraryJobState};
use rusqlite::Connection;

use crate::error::LibraryFailure;
use crate::repository::{JobRow, jobs_repo};

/// Execution slot on the Job lane (contracts §8, ADR 0023).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Slot {
    /// Heavy work (imports and analyses), capacity 1 FIFO.
    Heavy,
    /// Display preparation, runs concurrently with one heavy job.
    Display,
}

/// Ordered event delivered to each per-caller job subscriber (`2.1-M56`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum JobEvent {
    /// Initial snapshot delivered immediately on subscribe.
    Snapshot(Vec<JobRow>),
    /// A job changed state.
    Updated {
        /// Job identifier.
        job_id: String,
        /// New job state.
        state: LibraryJobState,
        /// Outcome when `state == Settled`.
        outcome: Option<LibraryJobOutcome>,
    },
    /// A job row was removed (dismissed or withdrawn import).
    Removed {
        /// Job identifier.
        job_id: String,
    },
}

/// Coordinates `library_jobs` transitions, cancel-before-registration, open
/// recovery, and per-caller channel subscriptions (contracts §8).
pub struct JobRunner {
    next_subscriber_id: u64,
    subscribers: HashMap<u64, Sender<JobEvent>>,
    pending_cancels: HashSet<String>,
}

impl Default for JobRunner {
    fn default() -> Self {
        Self::new()
    }
}

impl JobRunner {
    /// Creates a new `JobRunner` with no active subscribers.
    #[must_use]
    pub fn new() -> Self {
        Self {
            next_subscriber_id: 1,
            subscribers: HashMap::new(),
            pending_cancels: HashSet::new(),
        }
    }

    /// Subscribes a caller, immediately delivering a [`JobEvent::Snapshot`] of
    /// current jobs, and returns `(subscriber_id, receiver)`.
    pub fn subscribe(
        &mut self,
        connection: &Connection,
    ) -> Result<(u64, Receiver<JobEvent>), LibraryFailure> {
        let snapshot = jobs_repo::snapshot_jobs(connection)?;
        let (tx, rx) = mpsc::channel();
        let _ = tx.send(JobEvent::Snapshot(snapshot));
        let id = self.next_subscriber_id;
        self.next_subscriber_id += 1;
        self.subscribers.insert(id, tx);
        Ok((id, rx))
    }

    /// Unsubscribes a caller by id.
    pub fn unsubscribe(&mut self, subscriber_id: u64) {
        self.subscribers.remove(&subscriber_id);
    }

    /// Returns the number of live subscribers.
    #[must_use]
    pub fn subscriber_count(&self) -> usize {
        self.subscribers.len()
    }

    fn emit(&mut self, event: JobEvent) {
        self.subscribers
            .retain(|_, tx| tx.send(event.clone()).is_ok());
    }

    /// Submits a new job in `queued` state.
    pub fn submit(
        &mut self,
        connection: &Connection,
        job_id: &str,
        item_id: Option<&str>,
        operation_id: &str,
    ) -> Result<(), LibraryFailure> {
        jobs_repo::insert_queued(connection, job_id, item_id, operation_id)?;
        self.emit(JobEvent::Updated {
            job_id: job_id.to_string(),
            state: LibraryJobState::Queued,
            outcome: None,
        });
        Ok(())
    }

    /// Records a cancellation request for `job_id` before the runner registers
    /// its token (contracts §8: "cancel before registration is recorded and
    /// applied at registration").
    pub fn request_cancel(&mut self, job_id: &str) {
        self.pending_cancels.insert(job_id.to_string());
    }

    /// Transitions `job_id` from `queued` to `running`, returning `true` if a
    /// pending cancel was already recorded before registration.
    pub fn start(&mut self, connection: &Connection, job_id: &str) -> Result<bool, LibraryFailure> {
        jobs_repo::transition_state(
            connection,
            job_id,
            LibraryJobState::Queued,
            LibraryJobState::Running,
            None,
            None,
        )?;
        self.emit(JobEvent::Updated {
            job_id: job_id.to_string(),
            state: LibraryJobState::Running,
            outcome: None,
        });
        Ok(self.pending_cancels.remove(job_id))
    }

    /// Transitions `job_id` from `running` to `settling`.
    pub fn begin_settling(
        &mut self,
        connection: &Connection,
        job_id: &str,
    ) -> Result<(), LibraryFailure> {
        jobs_repo::transition_state(
            connection,
            job_id,
            LibraryJobState::Running,
            LibraryJobState::Settling,
            None,
            None,
        )?;
        self.emit(JobEvent::Updated {
            job_id: job_id.to_string(),
            state: LibraryJobState::Settling,
            outcome: None,
        });
        Ok(())
    }

    /// Transitions `job_id` from `settling` to `settled` with `outcome` and
    /// optional `failure_json` (required iff `outcome == Failed`, enforced by
    /// the SQLite CHECK constraint).
    pub fn settle(
        &mut self,
        connection: &Connection,
        job_id: &str,
        outcome: LibraryJobOutcome,
        failure_json: Option<&str>,
    ) -> Result<(), LibraryFailure> {
        self.pending_cancels.remove(job_id);
        jobs_repo::transition_state(
            connection,
            job_id,
            LibraryJobState::Settling,
            LibraryJobState::Settled,
            Some(outcome),
            failure_json,
        )?;
        self.emit(JobEvent::Updated {
            job_id: job_id.to_string(),
            state: LibraryJobState::Settled,
            outcome: Some(outcome),
        });
        Ok(())
    }

    /// Dismisses a job row, notifying subscribers.
    pub fn dismiss(
        &mut self,
        connection: &Connection,
        job_id: &str,
    ) -> Result<bool, LibraryFailure> {
        self.pending_cancels.remove(job_id);
        let removed = jobs_repo::delete_job(connection, job_id)?;
        if removed {
            self.emit(JobEvent::Removed {
                job_id: job_id.to_string(),
            });
        }
        Ok(removed)
    }

    /// Open recovery: settles any `queued`, `running`, or `settling` job as
    /// `settled(interrupted)` (contracts §8).
    pub fn recover_on_open(&mut self, connection: &Connection) -> Result<usize, LibraryFailure> {
        let count = jobs_repo::recover_open_jobs(connection)?;
        if count > 0 {
            let snapshot = jobs_repo::snapshot_jobs(connection)?;
            self.emit(JobEvent::Snapshot(snapshot));
        }
        Ok(count)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::{list_jobs, open_in_memory};

    #[test]
    fn model_sequence_against_sqlite_check_cancel_before_registration_and_open_recovery() {
        let conn = open_in_memory().unwrap();
        let mut runner = JobRunner::new();

        let (sub_id, rx) = runner.subscribe(&conn).unwrap();
        assert_eq!(rx.recv().unwrap(), JobEvent::Snapshot(Vec::new()));

        // 1. Submit -> cancel before registration -> start observes cancel -> settling -> settled(cancelled)
        runner.submit(&conn, "job-1", None, "u-op-1").unwrap();
        runner.request_cancel("job-1");
        let cancelled_at_start = runner.start(&conn, "job-1").unwrap();
        assert!(cancelled_at_start);
        runner.begin_settling(&conn, "job-1").unwrap();
        runner
            .settle(&conn, "job-1", LibraryJobOutcome::Cancelled, None)
            .unwrap();

        // 2. Guarded transition rejects re-starting a settled job with JobConflict.
        assert!(matches!(
            runner.start(&conn, "job-1"),
            Err(LibraryFailure::JobConflict { .. })
        ));

        // 3. SQLite CHECK rejects Failed without failure_json.
        runner.submit(&conn, "job-2", None, "u-op-2").unwrap();
        assert!(!runner.start(&conn, "job-2").unwrap());
        runner.begin_settling(&conn, "job-2").unwrap();
        assert!(matches!(
            runner.settle(&conn, "job-2", LibraryJobOutcome::Failed, None),
            Err(LibraryFailure::Sqlite { .. })
        ));
        runner
            .settle(
                &conn,
                "job-2",
                LibraryJobOutcome::Failed,
                Some("{\"kind\":\"internal\"}"),
            )
            .unwrap();

        // 4. Quit while Running -> open recovery settles as Interrupted.
        runner.submit(&conn, "job-3", None, "u-op-3").unwrap();
        assert!(!runner.start(&conn, "job-3").unwrap());
        let recovered = runner.recover_on_open(&conn).unwrap();
        assert_eq!(recovered, 1);

        let jobs = list_jobs(&conn).unwrap();
        let job3 = jobs.iter().find(|j| j.id == "job-3").unwrap();
        assert_eq!(job3.state, LibraryJobState::Settled);
        assert_eq!(job3.outcome, Some(LibraryJobOutcome::Interrupted));

        runner.unsubscribe(sub_id);
        assert_eq!(runner.subscriber_count(), 0);
    }
}
