//! Frozen catalogue migration step `v25 -> v26` (ADR 0026; `2.1-M21`, `2.1-M474`,
//! contracts §7 & §8).
//!
//! On native platforms, [`migrate_file_v25_to_v26`] migrates a verified copy
//! and swaps it into place durably via `canopi-support::durable::publish_durably`,
//! leaving the original file untouched if any check or step fails.

use std::collections::HashSet;

use canopi_types::library::{LibraryJobOutcome, LibraryJobState, Lineage};
use rusqlite::{Connection, OptionalExtension as _, params};

use crate::error::LibraryFailure;
use crate::kinds::parse_kind;
use crate::names::normalize_name_key;
use crate::repository::schema::{CATALOGUE_VERSION_V25, CATALOGUE_VERSION_V26, V26_TABLES_DDL};
use crate::repository::stored_version;

fn mig_err(context: &str, err: impl std::fmt::Display) -> LibraryFailure {
    LibraryFailure::MigrationFailed {
        from: 25,
        reason: format!("{context}: {err}"),
    }
}

fn table_exists(conn: &Connection, table: &str) -> Result<bool, LibraryFailure> {
    conn.query_row(
        "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = ?1)",
        [table],
        |row| row.get(0),
    )
    .map_err(|e| LibraryFailure::Sqlite {
        reason: format!("failed to check table {table}: {e}"),
    })
}

fn allocate_unique_name_key(base_name: &str, used: &mut HashSet<String>) -> String {
    let base = normalize_name_key(base_name);
    if used.insert(base.clone()) {
        return base;
    }
    let mut suffix: usize = 2;
    loop {
        let candidate = format!("{base} ({suffix})");
        if used.insert(candidate.clone()) {
            return candidate;
        }
        suffix += 1;
    }
}

/// Migrates an open SQLite connection from catalogue schema v25 to v26 in one
/// transaction.
///
/// Refuses with [`LibraryFailure::DuplicateItemId`] if the same item id appears
/// in both `lidar_source_layers` and `lidar_derived_items` (contracts §7 Identity).
pub fn migrate_v25_to_v26_in_connection(connection: &mut Connection) -> Result<(), LibraryFailure> {
    let version = stored_version(connection)?;
    if version != Some(CATALOGUE_VERSION_V25) {
        return Err(LibraryFailure::UnsupportedSchemaVersion {
            found: version.unwrap_or(0),
            current: CATALOGUE_VERSION_V25,
        });
    }

    let tx = connection
        .transaction()
        .map_err(|e| mig_err("failed to start v25 -> v26 transaction", e))?;

    tx.execute_batch(V26_TABLES_DDL)
        .map_err(|e| mig_err("failed to create v26 tables", e))?;

    let mut seen_ids = HashSet::new();
    let mut used_name_keys = HashSet::new();

    migrate_source_layers(&tx, &mut seen_ids, &mut used_name_keys)?;
    migrate_analysis_definitions(&tx)?;
    migrate_derived_items(&tx, &mut seen_ids, &mut used_name_keys)?;
    migrate_import_jobs(&tx, &seen_ids)?;
    migrate_analysis_jobs(&tx)?;
    drop_legacy_tables(&tx)?;

    tx.execute(
        "INSERT OR REPLACE INTO lidar_catalogue_meta(key, value) VALUES ('schema_version', ?1)",
        [CATALOGUE_VERSION_V26.to_string()],
    )
    .map_err(|e| mig_err("failed to update schema_version to 26", e))?;

    tx.commit()
        .map_err(|e| mig_err("failed to commit v25 -> v26 migration", e))
}

fn migrate_source_layers(
    tx: &Connection,
    seen_ids: &mut HashSet<String>,
    used_name_keys: &mut HashSet<String>,
) -> Result<(), LibraryFailure> {
    if !table_exists(tx, "lidar_source_layers")? {
        return Ok(());
    }
    let mut stmt = tx
        .prepare(
            "SELECT id, name, item_kind, quantity, units, created_at FROM lidar_source_layers ORDER BY id",
        )
        .map_err(|e| mig_err("failed to read lidar_source_layers", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
            ))
        })
        .map_err(|e| mig_err("failed to query lidar_source_layers", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| mig_err("failed to decode lidar_source_layers row", e))?;
    drop(stmt);

    for (id, name, kind_raw, quantity, units, created_at) in rows {
        let kind = parse_kind(&kind_raw)?;
        seen_ids.insert(id.clone());
        let name_key = allocate_unique_name_key(&name, used_name_keys);
        tx.execute(
            "INSERT INTO library_items(id, kind, lineage_tag, name, name_key) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![id, kind.literal(), Lineage::Source.literal(), name, name_key],
        )
        .map_err(|e| mig_err("failed to insert source item", e))?;
        tx.execute(
            "INSERT INTO library_source_details(item_id, quantity, units, created_at) VALUES (?1, ?2, ?3, ?4)",
            params![id, quantity, units, created_at],
        )
        .map_err(|e| mig_err("failed to insert source details", e))?;
    }
    Ok(())
}

fn migrate_analysis_definitions(tx: &Connection) -> Result<(), LibraryFailure> {
    if !table_exists(tx, "lidar_analysis_definitions")? {
        return Ok(());
    }
    tx.execute(
        "INSERT INTO library_analysis_definitions(id, analysis_id, parameters_json, outputs_json, created_at)
         SELECT id, analysis_id, parameters_json, outputs_json, created_at
         FROM lidar_analysis_definitions",
        [],
    )
    .map_err(|e| mig_err("failed to migrate lidar_analysis_definitions", e))?;
    Ok(())
}

fn migrate_derived_items(
    tx: &Connection,
    seen_ids: &mut HashSet<String>,
    used_name_keys: &mut HashSet<String>,
) -> Result<(), LibraryFailure> {
    if !table_exists(tx, "lidar_derived_items")? {
        return Ok(());
    }
    let mut stmt = tx
        .prepare(
            "SELECT id, definition_id, output_key, item_kind, quantity, units, name, created_at
             FROM lidar_derived_items ORDER BY id",
        )
        .map_err(|e| mig_err("failed to read lidar_derived_items", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, String>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, String>(7)?,
            ))
        })
        .map_err(|e| mig_err("failed to query lidar_derived_items", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| mig_err("failed to decode lidar_derived_items row", e))?;
    drop(stmt);

    for (id, definition_id, output_key, kind_raw, quantity, units, name_opt, created_at) in rows {
        if seen_ids.contains(&id) {
            return Err(LibraryFailure::DuplicateItemId { id });
        }
        let kind = parse_kind(&kind_raw)?;
        seen_ids.insert(id.clone());
        let display_name = name_opt.unwrap_or_else(|| output_key.clone());
        let name_key = allocate_unique_name_key(&display_name, used_name_keys);
        tx.execute(
            "INSERT INTO library_items(id, kind, lineage_tag, name, name_key) VALUES (?1, ?2, ?3, ?4, ?5)",
            params![
                id,
                kind.literal(),
                Lineage::Analysis.literal(),
                display_name,
                name_key
            ],
        )
        .map_err(|e| mig_err("failed to insert derived item", e))?;
        tx.execute(
            "INSERT INTO library_analysis_details(item_id, definition_id, output_key, quantity, units, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![id, definition_id, output_key, quantity, units, created_at],
        )
        .map_err(|e| mig_err("failed to insert analysis details", e))?;
    }
    Ok(())
}

fn drop_legacy_tables(tx: &Connection) -> Result<(), LibraryFailure> {
    let drops = [
        ("lidar_derived_items", "DROP TABLE lidar_derived_items"),
        (
            "lidar_analysis_definitions",
            "DROP TABLE lidar_analysis_definitions",
        ),
        ("lidar_source_layers", "DROP TABLE lidar_source_layers"),
        ("lidar_import_jobs", "DROP TABLE lidar_import_jobs"),
        ("lidar_analysis_jobs", "DROP TABLE lidar_analysis_jobs"),
    ];
    for (name, sql) in drops {
        if table_exists(tx, name)? {
            tx.execute(sql, [])
                .map_err(|e| mig_err("failed to drop legacy table", e))?;
        }
    }
    Ok(())
}

fn map_legacy_job_state(
    raw: &str,
) -> (
    LibraryJobState,
    Option<LibraryJobOutcome>,
    Option<&'static str>,
) {
    match raw {
        "complete" | "completed" | "succeeded" => (
            LibraryJobState::Settled,
            Some(LibraryJobOutcome::Succeeded),
            None,
        ),
        "failed" => (
            LibraryJobState::Settled,
            Some(LibraryJobOutcome::Failed),
            Some("{\"kind\":\"internal\"}"),
        ),
        "cancelled" => (
            LibraryJobState::Settled,
            Some(LibraryJobOutcome::Cancelled),
            None,
        ),
        _ => (
            LibraryJobState::Settled,
            Some(LibraryJobOutcome::Interrupted),
            None,
        ),
    }
}

fn migrate_import_jobs(tx: &Connection, seen_ids: &HashSet<String>) -> Result<(), LibraryFailure> {
    if !table_exists(tx, "lidar_import_jobs")? {
        return Ok(());
    }
    let mut stmt = tx
        .prepare("SELECT id, layer_id, state FROM lidar_import_jobs ORDER BY id")
        .map_err(|e| mig_err("failed to read lidar_import_jobs", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
            ))
        })
        .map_err(|e| mig_err("failed to query lidar_import_jobs", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| mig_err("failed to decode lidar_import_jobs row", e))?;
    drop(stmt);

    for (id, layer_id, raw_state) in rows {
        let item_id = layer_id.filter(|lid| seen_ids.contains(lid));
        let (state, outcome, failure) = map_legacy_job_state(&raw_state);
        let op_id = format!("s-migrated-{id}");
        tx.execute(
            "INSERT INTO library_jobs(id, item_id, state, outcome, failure, operation_id)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
            params![
                id,
                item_id,
                state.literal(),
                outcome.map(LibraryJobOutcome::literal),
                failure,
                op_id,
            ],
        )
        .map_err(|e| mig_err("failed to migrate import job", e))?;
    }
    Ok(())
}

fn migrate_analysis_jobs(tx: &Connection) -> Result<(), LibraryFailure> {
    if !table_exists(tx, "lidar_analysis_jobs")? {
        return Ok(());
    }
    let mut stmt = tx
        .prepare("SELECT id, state FROM lidar_analysis_jobs ORDER BY id")
        .map_err(|e| mig_err("failed to read lidar_analysis_jobs", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })
        .map_err(|e| mig_err("failed to query lidar_analysis_jobs", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| mig_err("failed to decode lidar_analysis_jobs row", e))?;
    drop(stmt);

    for (id, raw_state) in rows {
        let (state, outcome, failure) = map_legacy_job_state(&raw_state);
        let op_id = format!("s-migrated-{id}");
        let exists: Option<String> = tx
            .query_row("SELECT id FROM library_jobs WHERE id = ?1", [&id], |row| {
                row.get(0)
            })
            .optional()
            .map_err(|e| mig_err("failed to check migrated job id", e))?;
        if exists.is_some() {
            continue;
        }
        tx.execute(
            "INSERT INTO library_jobs(id, item_id, state, outcome, failure, operation_id)
             VALUES (?1, NULL, ?2, ?3, ?4, ?5)",
            params![
                id,
                state.literal(),
                outcome.map(LibraryJobOutcome::literal),
                failure,
                op_id,
            ],
        )
        .map_err(|e| mig_err("failed to migrate analysis job", e))?;
    }
    Ok(())
}

/// Migrates a v25 catalogue file on disk to v26 in place on a verified copy,
/// swapping it in durably via `canopi-support::durable::publish_durably`
/// (ADR 0026; `2.1-M21`).
///
/// If migration or verification fails, the original file is left untouched.
#[cfg(feature = "native")]
pub fn migrate_file_v25_to_v26(path: &std::path::Path) -> Result<(), LibraryFailure> {
    use canopi_support::durable::{
        OsDurableFs, Precondition, PublishSource, TargetLocks, publish_durably,
    };

    let parent = path.parent().ok_or_else(|| LibraryFailure::Io {
        reason: "catalogue path has no parent directory".to_string(),
    })?;
    let wal_path = std::path::PathBuf::from(format!("{}-wal", path.display()));
    let shm_path = std::path::PathBuf::from(format!("{}-shm", path.display()));

    // Checkpoint any live WAL frames into the main DB file before copying so the
    // copy sees the latest committed v25 state (review note #46).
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
        migrate_v25_to_v26_in_connection(&mut conn)?;

        let verdict: String = conn
            .query_row("PRAGMA quick_check(1)", [], |row| row.get(0))
            .map_err(|e| mig_err("failed to run quick_check on migrated copy", e))?;
        if verdict != "ok" {
            return Err(LibraryFailure::MigrationFailed {
                from: 25,
                reason: format!("migrated copy failed quick_check: {verdict}"),
            });
        }
        if stored_version(&conn)? != Some(CATALOGUE_VERSION_V26) {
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
