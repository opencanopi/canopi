//! Frozen user database `v9 -> v10` migration step (`2.1-M21`, ADR 0026).
//!
//! Runs on a verified copy of `user.db` (checkpointing any WAL first, applying the additive
//! `v10` step, verifying `PRAGMA integrity_check` and `PRAGMA foreign_key_check`, and swapping
//! the verified copy into place via `canopi-support::durable::publish_durably`).
//!
//! All `v9` tables and columns remain intact so the Canopi 2.0 rollback lane can still open
//! a `v10` database read-only.

use std::path::Path;

use canopi_support::durable::{
    DurableFs, OsDurableFs, Precondition, PublishSource, TargetLocks, publish_durably,
};
use rusqlite::{Connection, OpenFlags};

use crate::error::StoreError;

/// The Canopi 2.0 user database schema version.
pub const PREVIOUS_USER_DB_VERSION: i32 = 9;

/// The Canopi 2.1 user database schema version (`2.1-M21`).
pub const CURRENT_USER_DB_VERSION: i32 = 10;

/// Additive `v9 -> v10` schema step.
///
/// Preserves every `v9` table and column so the 2.0 rollback lane reads `v10` cleanly,
/// while adding `design_notebook_home_keys` for Design-home-keyed Notebook entries (ED-06).
const MIGRATE_V9_TO_V10_SQL: &str = "
CREATE TABLE IF NOT EXISTS design_notebook_home_keys (
    path TEXT PRIMARY KEY,
    home_key TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    FOREIGN KEY(path) REFERENCES design_notebook_entries(path) ON DELETE CASCADE
);
";

/// Read `PRAGMA user_version` from `conn`.
pub fn read_schema_version(conn: &Connection) -> Result<i32, StoreError> {
    conn.query_row("PRAGMA user_version", [], |row| row.get(0))
        .map_err(|e| StoreError::Sqlite {
            reason: format!("failed to read PRAGMA user_version: {e}"),
        })
}

/// Apply the frozen `v9 -> v10` migration step in-place on an open connection.
pub fn migrate_v9_to_v10(conn: &Connection) -> Result<(), StoreError> {
    let version = read_schema_version(conn)?;
    if version == CURRENT_USER_DB_VERSION {
        return Ok(());
    }
    if version != PREVIOUS_USER_DB_VERSION {
        return Err(StoreError::UnsupportedVersion {
            found: version,
            expected: PREVIOUS_USER_DB_VERSION,
        });
    }

    conn.execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| StoreError::Sqlite {
            reason: format!("failed to enable foreign_keys: {e}"),
        })?;
    conn.execute_batch("BEGIN IMMEDIATE;")
        .map_err(|e| StoreError::Sqlite {
            reason: format!("failed to begin v9->v10 transaction: {e}"),
        })?;

    let step = (|| -> Result<(), StoreError> {
        conn.execute_batch(MIGRATE_V9_TO_V10_SQL)
            .map_err(|e| StoreError::Sqlite {
                reason: format!("failed to apply v10 schema step: {e}"),
            })?;
        conn.execute_batch("PRAGMA user_version = 10;")
            .map_err(|e| StoreError::Sqlite {
                reason: format!("failed to set user_version = 10: {e}"),
            })?;
        Ok(())
    })();

    match step {
        Ok(()) => conn
            .execute_batch("COMMIT;")
            .map_err(|e| StoreError::Sqlite {
                reason: format!("failed to commit v9->v10 transaction: {e}"),
            })?,
        Err(err) => {
            let _ = conn.execute_batch("ROLLBACK;");
            return Err(err);
        }
    }

    verify_integrity(conn)?;
    Ok(())
}

fn verify_integrity(conn: &Connection) -> Result<(), StoreError> {
    let integrity: String = conn
        .query_row("PRAGMA integrity_check", [], |row| row.get(0))
        .map_err(|e| StoreError::Sqlite {
            reason: format!("failed to run PRAGMA integrity_check: {e}"),
        })?;
    if integrity != "ok" {
        return Err(StoreError::IntegrityFailed { reason: integrity });
    }
    let mut fk_stmt = conn
        .prepare("PRAGMA foreign_key_check")
        .map_err(|e| StoreError::Sqlite {
            reason: format!("failed to prepare PRAGMA foreign_key_check: {e}"),
        })?;
    let fk_violation = fk_stmt.query_row([], |row| row.get::<_, String>(0)).ok();
    if let Some(table) = fk_violation {
        return Err(StoreError::IntegrityFailed {
            reason: format!("foreign key violation in table {table}"),
        });
    }
    Ok(())
}

/// Migrate a `user.db` file from `v9` to `v10` on a verified copy (ADR 0026, `2.1-M21`).
///
/// 1. Checkpoints any live WAL frames into the main file (`PRAGMA wal_checkpoint(TRUNCATE)`).
/// 2. Copies the file to a sibling staging file and runs [`migrate_v9_to_v10`].
/// 3. Verifies `user_version == 10` and `PRAGMA integrity_check == ok`.
/// 4. Swaps the verified copy into place atomically via `canopi-support::durable::publish_durably`
///    and removes stale `-wal` / `-shm` sidecars.
pub fn migrate_file_v9_to_v10(path: &Path) -> Result<(), StoreError> {
    let wal_path = Path::new(&format!("{}-wal", path.display())).to_path_buf();
    let shm_path = Path::new(&format!("{}-shm", path.display())).to_path_buf();

    // Checkpoint any live WAL frames before copying the main file.
    if let Ok(source_conn) = Connection::open(path) {
        let _ = source_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }

    let staging = path.with_extension("v10-staging.sqlite");
    std::fs::copy(path, &staging).map_err(|e| StoreError::Io {
        reason: format!("failed to copy user DB to staging: {e}"),
    })?;

    let migrate_result = (|| -> Result<Vec<u8>, StoreError> {
        let conn = Connection::open_with_flags(
            &staging,
            OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .map_err(|e| StoreError::Sqlite {
            reason: format!("failed to open staging user DB: {e}"),
        })?;
        migrate_v9_to_v10(&conn)?;
        if read_schema_version(&conn)? != CURRENT_USER_DB_VERSION {
            return Err(StoreError::IntegrityFailed {
                reason: "migrated copy did not record user_version 10".to_string(),
            });
        }
        drop(conn);
        std::fs::read(&staging).map_err(|e| StoreError::Io {
            reason: format!("failed to read verified v10 copy: {e}"),
        })
    })();

    let _ = OsDurableFs.remove_file(&staging);
    let verified_bytes = migrate_result?;

    let locks = TargetLocks::new();
    publish_durably(
        &OsDurableFs,
        &locks,
        PublishSource::Bytes(&verified_bytes),
        path,
        "user-db-v10",
        Precondition::Any,
    )
    .map_err(|e| StoreError::Io {
        reason: format!("failed to swap verified v10 user DB into place: {e}"),
    })?;
    let _ = OsDurableFs.remove_file(&wal_path);
    let _ = OsDurableFs.remove_file(&shm_path);
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    const V9_SCHEMA: &str = "
        PRAGMA user_version = 9;
        CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
        CREATE TABLE recent_files (path TEXT PRIMARY KEY, name TEXT NOT NULL, last_opened TEXT NOT NULL);
        CREATE TABLE favorites (canonical_name TEXT PRIMARY KEY, added_at TEXT NOT NULL);
        CREATE TABLE recently_viewed (canonical_name TEXT PRIMARY KEY, viewed_at TEXT NOT NULL DEFAULT (datetime('now')));
        CREATE TABLE saved_object_stamps (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, payload_json TEXT NOT NULL,
            sort_order INTEGER NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL
        );
        CREATE TABLE design_notebook_entries (
            path TEXT PRIMARY KEY, name TEXT NOT NULL, updated_at TEXT NOT NULL,
            plant_count INTEGER NOT NULL DEFAULT 0, sort_order INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL, last_opened TEXT NOT NULL
        );
        CREATE TABLE design_notebook_sections (
            id TEXT PRIMARY KEY, name TEXT NOT NULL, sort_order INTEGER NOT NULL DEFAULT 0,
            created_at TEXT NOT NULL, updated_at TEXT NOT NULL
        );
        CREATE TABLE design_notebook_section_memberships (
            path TEXT PRIMARY KEY, section_id TEXT NOT NULL, created_at TEXT NOT NULL, updated_at TEXT NOT NULL,
            FOREIGN KEY(path) REFERENCES design_notebook_entries(path) ON DELETE CASCADE,
            FOREIGN KEY(section_id) REFERENCES design_notebook_sections(id) ON DELETE CASCADE
        );
    ";

    #[test]
    fn user_db_v9_to_v10_migration_preserves_rows_and_bumps_version() {
        let conn = Connection::open_in_memory().expect("open in-memory db");
        conn.execute_batch(V9_SCHEMA).expect("seed v9 schema");
        conn.execute(
            "INSERT INTO favorites (canonical_name, added_at) VALUES ('Malus domestica', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("insert favorite");

        migrate_v9_to_v10(&conn).expect("migrate v9->v10");
        assert_eq!(read_schema_version(&conn).expect("version"), 10);

        // Idempotent when already v10.
        migrate_v9_to_v10(&conn).expect("idempotent v10");
        let fav: String = conn
            .query_row("SELECT canonical_name FROM favorites", [], |row| row.get(0))
            .expect("favorite preserved");
        assert_eq!(fav, "Malus domestica");
    }

    #[test]
    fn user_db_v9_to_v10_file_migration_swaps_verified_copy_and_leaves_rollback_readable() {
        let dir = tempfile::tempdir().expect("tempdir");
        let db_path = dir.path().join("user.db");

        {
            let conn = Connection::open(&db_path).expect("open v9 db");
            conn.execute_batch("PRAGMA journal_mode = WAL;")
                .expect("wal");
            conn.execute_batch(V9_SCHEMA).expect("seed v9");
            conn.execute(
                "INSERT INTO recent_files (path, name, last_opened) VALUES ('/a.canopi', 'Orchard', '2026-01-01T00:00:00Z')",
                [],
            )
            .expect("insert recent");
        }

        migrate_file_v9_to_v10(&db_path).expect("migrate file v9->v10");

        // Rollback lane opens v10 read-only and reads v9 tables cleanly.
        let ro = Connection::open_with_flags(
            &db_path,
            OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
        )
        .expect("open v10 read-only");
        assert_eq!(read_schema_version(&ro).expect("version"), 10);
        let name: String = ro
            .query_row("SELECT name FROM recent_files", [], |row| row.get(0))
            .expect("read recent_files");
        assert_eq!(name, "Orchard");
    }

    #[test]
    fn user_db_migration_refuses_unsupported_version() {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch("PRAGMA user_version = 8;")
            .expect("set v8");
        assert_eq!(
            migrate_v9_to_v10(&conn),
            Err(StoreError::UnsupportedVersion {
                found: 8,
                expected: 9
            })
        );
    }
}
