//! Shared v26 write and delete helpers for `library_items` and `library_jobs`.

use canopi_types::library::LibraryJobOutcome;
use rusqlite::{Connection, OptionalExtension as _, params};

/// Fields required to insert a derived analysis item into `library_items` + `library_analysis_details`.
pub struct NewDerivedItem<'a> {
    pub id: &'a str,
    pub definition_id: &'a str,
    pub output_key: &'a str,
    pub quantity: &'a str,
    pub units: &'a str,
    pub custom_name: Option<&'a str>,
    pub created_at: &'a str,
}

fn next_unique_name_key(connection: &Connection, base: &str, exclude_id: Option<&str>) -> String {
    let normalized = crate::names::normalize_name_key(base);
    let base_key = if normalized.is_empty() {
        "item".to_string()
    } else {
        normalized
    };
    let mut candidate = base_key.clone();
    let mut suffix = 2usize;
    loop {
        let exists: bool = match exclude_id {
            Some(id) => connection
                .query_row(
                    "SELECT 1 FROM library_items WHERE name_key = ?1 AND id <> ?2 LIMIT 1",
                    params![candidate, id],
                    |_| Ok(true),
                )
                .optional()
                .ok()
                .flatten()
                .unwrap_or(false),
            None => connection
                .query_row(
                    "SELECT 1 FROM library_items WHERE name_key = ?1 LIMIT 1",
                    params![candidate],
                    |_| Ok(true),
                )
                .optional()
                .ok()
                .flatten()
                .unwrap_or(false),
        };
        if !exists {
            return candidate;
        }
        candidate = format!("{base_key} ({suffix})");
        suffix += 1;
    }
}

/// Inserts a source raster item into `library_items` and `library_source_details`.
pub fn insert_source_item(
    connection: &Connection,
    id: &str,
    name: &str,
    quantity: &str,
    units: &str,
    created_at: &str,
) -> Result<(), rusqlite::Error> {
    let key = next_unique_name_key(connection, name, None);
    connection.execute(
        "INSERT INTO library_items(id, kind, lineage_tag, name, name_key) VALUES(?1, 'raster', 'source', ?2, ?3)",
        params![id, name, key],
    )?;
    connection.execute(
        "INSERT INTO library_source_details(item_id, quantity, units, created_at) VALUES(?1, ?2, ?3, ?4)",
        params![id, quantity, units, created_at],
    )?;
    Ok(())
}

/// Inserts a derived analysis item into `library_items` and `library_analysis_details`.
pub fn insert_derived_item(
    connection: &Connection,
    item: &NewDerivedItem<'_>,
) -> Result<(), rusqlite::Error> {
    let display = item.custom_name.unwrap_or(item.output_key);
    let key = next_unique_name_key(connection, display, None);
    connection.execute(
        "INSERT INTO library_items(id, kind, lineage_tag, name, name_key) VALUES(?1, 'raster', 'analysis', ?2, ?3)",
        params![item.id, display, key],
    )?;
    connection.execute(
        "INSERT INTO library_analysis_details(item_id, definition_id, output_key, quantity, units, custom_name, created_at)
         VALUES(?1, ?2, ?3, ?4, ?5, ?6, ?7)",
        params![
            item.id,
            item.definition_id,
            item.output_key,
            item.quantity,
            item.units,
            item.custom_name,
            item.created_at
        ],
    )?;
    Ok(())
}

/// Renames an item in `library_items` (and `library_analysis_details.custom_name` if present).
pub fn rename_item(
    connection: &Connection,
    id: &str,
    name: &str,
) -> Result<usize, rusqlite::Error> {
    let key = next_unique_name_key(connection, name, Some(id));
    let n = connection.execute(
        "UPDATE library_items SET name = ?1, name_key = ?2 WHERE id = ?3",
        params![name, key, id],
    )?;
    if n > 0 {
        connection.execute(
            "UPDATE library_analysis_details SET custom_name = ?1 WHERE item_id = ?2",
            params![name, id],
        )?;
    }
    Ok(n)
}

/// Maps a legacy job state literal to `(library_jobs.state, outcome, failure)`.
#[must_use]
pub fn map_job_lifecycle(
    state_literal: &str,
) -> (&'static str, Option<&'static str>, Option<&'static str>) {
    let cancelled = LibraryJobOutcome::Cancelled.literal();
    match state_literal {
        "queued" => ("queued", None, None),
        "staging" | "applying" | "preparing" => ("running", None, None),
        "ready" | "complete" => ("settled", Some("succeeded"), None),
        "failed" => ("settled", Some("failed"), Some("{\"kind\":\"internal\"}")),
        s if s == cancelled => ("settled", Some(cancelled), None),
        _ => ("settled", Some("interrupted"), None),
    }
}

/// Synchronizes `library_jobs` lifecycle columns for `job_id`.
pub fn sync_job_lifecycle(
    connection: &Connection,
    job_id: &str,
    state_literal: &str,
) -> Result<(), rusqlite::Error> {
    let (state, outcome, failure) = map_job_lifecycle(state_literal);
    connection.execute(
        "UPDATE library_jobs SET state = ?2, outcome = ?3, failure = ?4 WHERE id = ?1",
        params![job_id, state, outcome, failure],
    )?;
    Ok(())
}

/// Inserts a row into `library_jobs` matching `state_literal`.
pub fn insert_job_row(
    connection: &Connection,
    job_id: &str,
    item_id: Option<&str>,
    state_literal: &str,
) -> Result<(), rusqlite::Error> {
    let (state, outcome, failure) = map_job_lifecycle(state_literal);
    let op_id = format!("s-job-{job_id}");
    connection.execute(
        "INSERT INTO library_jobs(id, item_id, state, outcome, failure, operation_id) VALUES(?1, ?2, ?3, ?4, ?5, ?6)",
        params![job_id, item_id, state, outcome, failure, op_id],
    )?;
    Ok(())
}

/// Deletes an unpublished source item and its import jobs.
pub fn delete_unpublished_source_item(
    connection: &Connection,
    layer_id: &str,
) -> Result<(), String> {
    for sql in [
        "DELETE FROM library_jobs WHERE id IN (SELECT job_id FROM library_import_job_details WHERE layer_id = ?1)",
        "DELETE FROM library_import_job_details WHERE layer_id = ?1",
        "DELETE FROM library_source_details WHERE item_id = ?1",
        "DELETE FROM library_items WHERE id = ?1",
    ] {
        connection
            .execute(sql, [layer_id])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Deletes a source item and all its referencing generation/chunk/job rows.
pub fn delete_source_item_graph(connection: &Connection, layer_id: &str) -> Result<(), String> {
    for sql in [
        "DELETE FROM lidar_collection_members WHERE generation_id IN
         (SELECT id FROM lidar_layer_generations WHERE layer_id = ?1)",
        "DELETE FROM lidar_generation_chunks WHERE generation_id IN
         (SELECT id FROM lidar_layer_generations WHERE layer_id = ?1)",
        "DELETE FROM lidar_layer_heads WHERE layer_id = ?1",
        "DELETE FROM library_jobs WHERE id IN (SELECT job_id FROM library_import_job_details WHERE layer_id = ?1)",
        "DELETE FROM library_import_job_details WHERE layer_id = ?1",
        "DELETE FROM lidar_layer_generations WHERE layer_id = ?1",
        "DELETE FROM library_source_details WHERE item_id = ?1",
        "DELETE FROM library_items WHERE id = ?1",
    ] {
        connection
            .execute(sql, [layer_id])
            .map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Deletes a derived item's rows and, if `delete_definition` is true, its definition and jobs.
pub fn delete_derived_item_graph(
    connection: &Connection,
    item_id: &str,
    definition_id: &str,
    delete_definition: bool,
) -> Result<(), String> {
    for sql in [
        "DELETE FROM lidar_generation_chunks WHERE generation_id IN
         (SELECT id FROM lidar_derived_generations WHERE item_id = ?1)",
        "DELETE FROM lidar_derived_heads WHERE item_id = ?1",
        "DELETE FROM lidar_derived_generations WHERE item_id = ?1",
        "DELETE FROM library_analysis_details WHERE item_id = ?1",
        "UPDATE library_jobs SET item_id = NULL WHERE item_id = ?1",
        "DELETE FROM library_items WHERE id = ?1",
    ] {
        connection
            .execute(sql, [item_id])
            .map_err(|e| e.to_string())?;
    }
    if delete_definition {
        for sql in [
            "DELETE FROM library_jobs WHERE id IN (SELECT job_id FROM library_analysis_job_details WHERE definition_id = ?1)",
            "DELETE FROM library_analysis_job_details WHERE definition_id = ?1",
            "DELETE FROM lidar_analysis_inputs WHERE definition_id = ?1",
            "DELETE FROM library_analysis_definitions WHERE id = ?1",
        ] {
            connection
                .execute(sql, [definition_id])
                .map_err(|e| e.to_string())?;
        }
    }
    Ok(())
}

/// Moves a staging import job to `applying` and synchronizes `library_jobs`.
pub fn mark_import_publishing(
    connection: &Connection,
    job_id: &str,
    phase: &str,
    percent: i64,
    now: &str,
) -> Result<(), String> {
    let changed = connection
        .execute(
            "UPDATE library_import_job_details
             SET state = 'applying', message = NULL, progress_phase = ?2, progress_percent = ?3, updated_at = ?4
             WHERE job_id = ?1 AND state = 'staging'",
            params![job_id, phase, percent, now],
        )
        .map_err(|e| e.to_string())?;
    if changed > 0 {
        sync_job_lifecycle(connection, job_id, "applying").map_err(|e| e.to_string())?;
    }
    Ok(())
}

/// Marks an import job complete at 100% and synchronizes `library_jobs`.
pub fn mark_import_complete(
    connection: &Connection,
    job_id: &str,
    now: &str,
) -> Result<(), String> {
    connection
        .execute(
            "UPDATE library_import_job_details
             SET state = 'complete', progress_phase = 'finalizing', progress_percent = 100, updated_at = ?2
             WHERE job_id = ?1",
            params![job_id, now],
        )
        .map_err(|e| e.to_string())?;
    sync_job_lifecycle(connection, job_id, "complete").map_err(|e| e.to_string())
}

/// Migrates a v25 catalogue file on disk to v26 in place on a verified copy,
/// swapping it in durably via `canopi-support::durable::publish_durably`
/// (ADR 0026; `2.1-M21`).
#[cfg(feature = "native")]
pub fn migrate_file_v25_to_v26(path: &std::path::Path) -> Result<(), crate::error::LibraryFailure> {
    use crate::error::LibraryFailure;
    use crate::repository::schema::CATALOGUE_VERSION_V26;
    use canopi_support::durable::{
        OsDurableFs, Precondition, PublishSource, TargetLocks, publish_durably,
    };

    let parent = path.parent().ok_or_else(|| LibraryFailure::Io {
        reason: "catalogue path has no parent directory".to_string(),
    })?;
    let wal_path = std::path::PathBuf::from(format!("{}-wal", path.display()));
    let shm_path = std::path::PathBuf::from(format!("{}-shm", path.display()));
    if wal_path.exists() {
        let src_conn = Connection::open(path).map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to open v25 catalogue for WAL checkpoint: {e}"),
        })?;
        let _ = src_conn.execute_batch("PRAGMA wal_checkpoint(TRUNCATE);");
    }
    let staging = parent.join(format!(
        ".{}.v26-migrate.tmp",
        path.file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("catalogue")
    ));
    std::fs::copy(path, &staging).map_err(|e| LibraryFailure::Io {
        reason: format!("failed to copy catalogue for v26 migration: {e}"),
    })?;
    let migrate_result = (|| -> Result<Vec<u8>, LibraryFailure> {
        let mut conn = Connection::open(&staging).map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to open migration copy: {e}"),
        })?;
        conn.pragma_update(None, "foreign_keys", "ON")
            .map_err(|e| LibraryFailure::Sqlite {
                reason: format!("failed to enable foreign_keys on migration copy: {e}"),
            })?;
        super::migrate::migrate_v25_to_v26_in_connection(&mut conn)?;
        let verdict: String = conn
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
            .map_err(|e| LibraryFailure::MigrationFailed {
                from: 25,
                reason: format!("failed to run quick_check on migrated copy: {e}"),
            })?;
        if verdict != "ok" {
            return Err(LibraryFailure::MigrationFailed {
                from: 25,
                reason: format!("migrated copy failed quick_check: {verdict}"),
            });
        }
        if super::stored_version(&conn)? != Some(CATALOGUE_VERSION_V26) {
            return Err(LibraryFailure::MigrationFailed {
                from: 25,
                reason: "migrated copy did not record schema_version 26".to_string(),
            });
        }
        drop(conn);
        std::fs::read(&staging).map_err(|e| LibraryFailure::Io {
            reason: format!("failed to read verified v26 copy: {e}"),
        })
    })();
    let _ = canopi_support::durable::DurableFs::remove_file(&OsDurableFs, &staging);
    let verified_bytes = migrate_result?;
    let locks = TargetLocks::new();
    publish_durably(
        &OsDurableFs,
        &locks,
        PublishSource::Bytes(&verified_bytes),
        path,
        "library-catalogue-v26",
        Precondition::Any,
    )
    .map_err(|e| LibraryFailure::Io {
        reason: format!("failed to swap verified v26 catalogue into place: {e}"),
    })?;
    let _ = canopi_support::durable::DurableFs::remove_file(&OsDurableFs, &wal_path);
    let _ = canopi_support::durable::DurableFs::remove_file(&OsDurableFs, &shm_path);
    Ok(())
}
