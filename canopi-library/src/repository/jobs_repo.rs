//! Repository SQL for `library_jobs` state transitions and open recovery
//! (ADR 0023, contracts §8).
//!
//! All SQLite writes to `library_jobs` live here so `jobs.rs` contains zero SQL.

use canopi_types::library::{LibraryJobOutcome, LibraryJobState};
use rusqlite::{Connection, params};

use crate::error::LibraryFailure;
use crate::repository::{JobRow, list_jobs};

/// Inserts a new job row in `queued` state.
pub fn insert_queued(
    connection: &Connection,
    id: &str,
    item_id: Option<&str>,
    operation_id: &str,
) -> Result<(), LibraryFailure> {
    connection
        .execute(
            "INSERT INTO library_jobs(id, item_id, state, outcome, failure, operation_id)
             VALUES (?1, ?2, ?3, NULL, NULL, ?4)",
            params![id, item_id, LibraryJobState::Queued.literal(), operation_id],
        )
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to insert queued job {id}: {e}"),
        })?;
    Ok(())
}

/// Guarded state transition `UPDATE library_jobs SET state = ? WHERE id = ? AND state = ?`.
///
/// Returns [`LibraryFailure::JobConflict`] if 0 rows matched (contracts §8).
pub fn transition_state(
    connection: &Connection,
    id: &str,
    expected_from: LibraryJobState,
    next_state: LibraryJobState,
    outcome: Option<LibraryJobOutcome>,
    failure_json: Option<&str>,
) -> Result<(), LibraryFailure> {
    let changed = connection
        .execute(
            "UPDATE library_jobs
             SET state = ?1, outcome = ?2, failure = ?3
             WHERE id = ?4 AND state = ?5",
            params![
                next_state.literal(),
                outcome.map(LibraryJobOutcome::literal),
                failure_json,
                id,
                expected_from.literal(),
            ],
        )
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to transition job {id}: {e}"),
        })?;
    if changed == 0 {
        return Err(LibraryFailure::JobConflict {
            job_id: id.to_string(),
            reason: format!("expected state {}", expected_from.literal()),
        });
    }
    Ok(())
}

/// Deletes a settled (or withdrawn import) job row from `library_jobs`.
pub fn delete_job(connection: &Connection, id: &str) -> Result<bool, LibraryFailure> {
    let changed = connection
        .execute("DELETE FROM library_jobs WHERE id = ?1", [id])
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to delete job {id}: {e}"),
        })?;
    Ok(changed > 0)
}

/// Open recovery (contracts §8): settles every non-settled job (`queued`,
/// `running`, `settling`) as `settled` with outcome `interrupted`.
pub fn recover_open_jobs(connection: &Connection) -> Result<usize, LibraryFailure> {
    let changed = connection
        .execute(
            "UPDATE library_jobs
             SET state = ?1, outcome = ?2, failure = NULL
             WHERE state IN (?3, ?4, ?5)",
            params![
                LibraryJobState::Settled.literal(),
                LibraryJobOutcome::Interrupted.literal(),
                LibraryJobState::Queued.literal(),
                LibraryJobState::Running.literal(),
                LibraryJobState::Settling.literal(),
            ],
        )
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to recover open jobs: {e}"),
        })?;
    Ok(changed)
}

/// Returns all current rows in `library_jobs` for snapshot delivery.
pub fn snapshot_jobs(connection: &Connection) -> Result<Vec<JobRow>, LibraryFailure> {
    list_jobs(connection)
}
