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
use crate::repository::schema::{
    CATALOGUE_VERSION_V25, CATALOGUE_VERSION_V26, V26_JOB_DETAIL_TABLES_DDL, V26_TABLES_DDL,
};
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

    connection
        .execute_batch("PRAGMA foreign_keys = OFF;")
        .map_err(|e| mig_err("failed to disable foreign_keys for v25 -> v26", e))?;

    let result = (|| -> Result<(), LibraryFailure> {
        let tx = connection
            .transaction()
            .map_err(|e| mig_err("failed to start v25 -> v26 transaction", e))?;

        tx.execute_batch(V26_TABLES_DDL)
            .map_err(|e| mig_err("failed to create v26 tables", e))?;
        tx.execute_batch(V26_JOB_DETAIL_TABLES_DDL)
            .map_err(|e| mig_err("failed to create v26 job detail tables", e))?;

        let mut seen_ids = HashSet::new();
        let mut used_name_keys = HashSet::new();

        migrate_source_layers(&tx, &mut seen_ids, &mut used_name_keys)?;
        migrate_analysis_definitions(&tx)?;
        migrate_derived_items(&tx, &mut seen_ids, &mut used_name_keys)?;
        migrate_import_jobs(&tx, &seen_ids)?;
        migrate_analysis_jobs(&tx)?;
        retarget_referencing_tables(&tx)?;
        drop_legacy_tables(&tx)?;

        tx.execute(
            "INSERT OR REPLACE INTO lidar_catalogue_meta(key, value) VALUES ('schema_version', ?1)",
            [CATALOGUE_VERSION_V26.to_string()],
        )
        .map_err(|e| mig_err("failed to update schema_version to 26", e))?;

        let fk_violation: Option<String> = tx
            .query_row("PRAGMA foreign_key_check", [], |row| {
                row.get::<_, String>(0)
            })
            .optional()
            .map_err(|e| mig_err("failed to run foreign_key_check after v25 -> v26", e))?;
        if let Some(table) = fk_violation {
            return Err(LibraryFailure::MigrationFailed {
                from: 25,
                reason: format!("foreign_key_check failed on table {table}"),
            });
        }

        tx.commit()
            .map_err(|e| mig_err("failed to commit v25 -> v26 migration", e))?;
        Ok(())
    })();

    let restore = connection
        .execute_batch("PRAGMA foreign_keys = ON;")
        .map_err(|e| mig_err("failed to re-enable foreign_keys after v25 -> v26", e));
    result?;
    restore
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
        let display_name = name_opt.as_deref().unwrap_or(&output_key);
        let name_key = allocate_unique_name_key(display_name, used_name_keys);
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
            "INSERT INTO library_analysis_details(item_id, definition_id, output_key, quantity, units, custom_name, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)",
            params![id, definition_id, output_key, quantity, units, name_opt, created_at],
        )
        .map_err(|e| mig_err("failed to insert analysis details", e))?;
    }
    Ok(())
}

fn retarget_referencing_tables(tx: &Connection) -> Result<(), LibraryFailure> {
    let rewrites: &[(&str, &str)] = &[
        (
            "lidar_layer_generations",
            "ALTER TABLE lidar_layer_generations RENAME TO _mig_lidar_layer_generations;
             CREATE TABLE lidar_layer_generations (
                 id TEXT PRIMARY KEY,
                 layer_id TEXT NOT NULL REFERENCES library_items(id),
                 created_at TEXT NOT NULL,
                 manifest_json TEXT NOT NULL,
                 coverage_cells INTEGER,
                 min_value REAL,
                 max_value REAL,
                 display_min_value REAL,
                 display_max_value REAL,
                 display_basis TEXT,
                 bounds_3857 TEXT NOT NULL,
                 crs_class TEXT NOT NULL,
                 CHECK ((display_min_value IS NULL) = (display_max_value IS NULL)),
                 CHECK (display_min_value IS NULL OR display_min_value <= display_max_value)
             );
             INSERT INTO lidar_layer_generations SELECT * FROM _mig_lidar_layer_generations;
             DROP TABLE _mig_lidar_layer_generations;
             CREATE INDEX IF NOT EXISTS idx_layer_generations_layer ON lidar_layer_generations(layer_id);",
        ),
        (
            "lidar_layer_heads",
            "ALTER TABLE lidar_layer_heads RENAME TO _mig_lidar_layer_heads;
             CREATE TABLE lidar_layer_heads (
                 layer_id TEXT PRIMARY KEY REFERENCES library_items(id),
                 generation_id TEXT NOT NULL REFERENCES lidar_layer_generations(id)
             );
             INSERT INTO lidar_layer_heads SELECT * FROM _mig_lidar_layer_heads;
             DROP TABLE _mig_lidar_layer_heads;",
        ),
        (
            "lidar_layer_lattices",
            "ALTER TABLE lidar_layer_lattices RENAME TO _mig_lidar_layer_lattices;
             CREATE TABLE lidar_layer_lattices (
                 layer_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
                 origin_x REAL NOT NULL,
                 origin_y REAL NOT NULL,
                 pixel_x REAL NOT NULL,
                 pixel_y REAL NOT NULL,
                 crs_ref TEXT NOT NULL,
                 created_at TEXT NOT NULL
             );
             INSERT INTO lidar_layer_lattices SELECT * FROM _mig_lidar_layer_lattices;
             DROP TABLE _mig_lidar_layer_lattices;",
        ),
        (
            "lidar_analysis_inputs",
            "ALTER TABLE lidar_analysis_inputs RENAME TO _mig_lidar_analysis_inputs;
             CREATE TABLE lidar_analysis_inputs (
                 definition_id TEXT NOT NULL REFERENCES library_analysis_definitions(id),
                 input_key TEXT NOT NULL,
                 item_id TEXT NOT NULL,
                 PRIMARY KEY (definition_id, input_key)
             );
             INSERT INTO lidar_analysis_inputs SELECT * FROM _mig_lidar_analysis_inputs;
             DROP TABLE _mig_lidar_analysis_inputs;
             CREATE INDEX IF NOT EXISTS idx_analysis_inputs_item ON lidar_analysis_inputs(item_id);",
        ),
        (
            "lidar_derived_generations",
            "ALTER TABLE lidar_derived_generations RENAME TO _mig_lidar_derived_generations;
             CREATE TABLE lidar_derived_generations (
                 id TEXT PRIMARY KEY,
                 item_id TEXT NOT NULL REFERENCES library_items(id),
                 job_id TEXT NOT NULL REFERENCES library_jobs(id),
                 manifest_json TEXT NOT NULL,
                 coverage_cells INTEGER,
                 min_value REAL,
                 max_value REAL,
                 bounds_3857 TEXT NOT NULL,
                 crs_class TEXT NOT NULL,
                 published_at TEXT NOT NULL
             );
             INSERT INTO lidar_derived_generations SELECT * FROM _mig_lidar_derived_generations;
             DROP TABLE _mig_lidar_derived_generations;
             CREATE INDEX IF NOT EXISTS idx_derived_generations_item ON lidar_derived_generations(item_id);
             CREATE INDEX IF NOT EXISTS idx_derived_generations_job ON lidar_derived_generations(job_id);",
        ),
        (
            "lidar_derived_heads",
            "ALTER TABLE lidar_derived_heads RENAME TO _mig_lidar_derived_heads;
             CREATE TABLE lidar_derived_heads (
                 item_id TEXT PRIMARY KEY REFERENCES library_items(id),
                 generation_id TEXT NOT NULL REFERENCES lidar_derived_generations(id)
             );
             INSERT INTO lidar_derived_heads SELECT * FROM _mig_lidar_derived_heads;
             DROP TABLE _mig_lidar_derived_heads;",
        ),
    ];
    for (name, sql) in rewrites {
        if table_exists(tx, name)? {
            tx.execute_batch(sql)
                .map_err(|e| mig_err(&format!("failed to retarget {name}"), e))?;
        }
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
        .prepare(
            "SELECT id, layer_id, state, message, created_at, updated_at, progress_phase, progress_percent, request_json
             FROM lidar_import_jobs ORDER BY id",
        )
        .map_err(|e| mig_err("failed to read lidar_import_jobs", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, Option<String>>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, String>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, Option<i64>>(7)?,
                row.get::<_, Option<String>>(8)?,
            ))
        })
        .map_err(|e| mig_err("failed to query lidar_import_jobs", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| mig_err("failed to decode lidar_import_jobs row", e))?;
    drop(stmt);

    for (
        id,
        layer_id,
        raw_state,
        message,
        created_at,
        updated_at,
        progress_phase,
        progress_percent,
        request_json,
    ) in rows
    {
        let item_id = layer_id
            .as_ref()
            .filter(|lid| seen_ids.contains(*lid))
            .cloned();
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
        if let Some(lid) = item_id {
            tx.execute(
                "INSERT INTO library_import_job_details(job_id, layer_id, state, message, created_at, updated_at, progress_phase, progress_percent, request_json)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)",
                params![
                    id,
                    lid,
                    raw_state,
                    message,
                    created_at,
                    updated_at,
                    progress_phase,
                    progress_percent,
                    request_json,
                ],
            )
            .map_err(|e| mig_err("failed to migrate import job details", e))?;
        }
    }
    Ok(())
}

fn migrate_analysis_jobs(tx: &Connection) -> Result<(), LibraryFailure> {
    if !table_exists(tx, "lidar_analysis_jobs")? {
        return Ok(());
    }
    let mut stmt = tx
        .prepare(
            "SELECT id, definition_id, state, message, recipe_version, input_generations_json, tool_provenance, created_at, finished_at, updated_at
             FROM lidar_analysis_jobs ORDER BY id",
        )
        .map_err(|e| mig_err("failed to read lidar_analysis_jobs", e))?;
    let rows = stmt
        .query_map([], |row| {
            Ok((
                row.get::<_, String>(0)?,
                row.get::<_, String>(1)?,
                row.get::<_, String>(2)?,
                row.get::<_, Option<String>>(3)?,
                row.get::<_, i64>(4)?,
                row.get::<_, String>(5)?,
                row.get::<_, Option<String>>(6)?,
                row.get::<_, String>(7)?,
                row.get::<_, Option<String>>(8)?,
                row.get::<_, String>(9)?,
            ))
        })
        .map_err(|e| mig_err("failed to query lidar_analysis_jobs", e))?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| mig_err("failed to decode lidar_analysis_jobs row", e))?;
    drop(stmt);

    for (
        id,
        definition_id,
        raw_state,
        message,
        recipe_version,
        input_generations_json,
        tool_provenance,
        created_at,
        finished_at,
        updated_at,
    ) in rows
    {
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
        tx.execute(
            "INSERT INTO library_analysis_job_details(job_id, definition_id, state, message, recipe_version, input_generations_json, tool_provenance, created_at, finished_at, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10)",
            params![
                id,
                definition_id,
                raw_state,
                message,
                recipe_version,
                input_generations_json,
                tool_provenance,
                created_at,
                finished_at,
                updated_at,
            ],
        )
        .map_err(|e| mig_err("failed to migrate analysis job details", e))?;
    }
    Ok(())
}

#[cfg(feature = "native")]
pub use super::v26_writes::migrate_file_v25_to_v26;
