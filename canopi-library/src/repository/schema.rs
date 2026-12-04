//! Catalogue v26 schema and CHECK-constraint invariants (ADR 0023, ADR 0026;
//! `2.1-M4`, `2.1-M21`, `2.1-M474`, contracts §7 & §8).
//!
//! `lidar_catalogue_meta` and the file name `lidar-library.sqlite` are kept so
//! pre-reader 2.0.x builds inspect catalogue 26 as `Newer(26)` and refuse it
//! before any sweep (`2.1-M474`).

use rusqlite::Connection;

use crate::error::LibraryFailure;

/// Catalogue schema version written by Canopi 2.0.x (floor in `canopi-types::store_chain`).
pub const CATALOGUE_VERSION_V25: i32 = 25;

/// Catalogue schema version written by Canopi 2.1 (`v25 -> v26` frozen step).
pub const CATALOGUE_VERSION_V26: i32 = 26;

/// On-disk catalogue filename kept across v25 -> v26 (`2.1-M474`).
pub const CATALOGUE_FILENAME: &str = "lidar-library.sqlite";

/// Static DDL for catalogue v26 tables.
///
/// The CHECK literals match `LibraryItemKind::ALL`, `Lineage::ALL`,
/// `LibraryJobState::ALL`, and `LibraryJobOutcome::ALL`; unit tests hold every
/// literal in this DDL equal to its enum's `ALL`.
pub const V26_TABLES_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS lidar_catalogue_meta (
    key TEXT PRIMARY KEY,
    value TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS library_items (
    id TEXT PRIMARY KEY,
    kind TEXT NOT NULL CHECK (kind IN ('raster', 'vector')),
    lineage_tag TEXT NOT NULL CHECK (lineage_tag IN ('source', 'analysis', 'external')),
    name TEXT NOT NULL,
    name_key TEXT NOT NULL UNIQUE
);

CREATE TABLE IF NOT EXISTS library_jobs (
    id TEXT PRIMARY KEY,
    item_id TEXT REFERENCES library_items(id),
    state TEXT NOT NULL CHECK (state IN ('queued', 'running', 'settling', 'settled')),
    outcome TEXT CHECK (outcome IN ('succeeded', 'failed', 'cancelled', 'interrupted')),
    failure TEXT,
    operation_id TEXT NOT NULL,
    CHECK ((state = 'settled') = (outcome IS NOT NULL)),
    CHECK ((outcome IS 'failed') = (failure IS NOT NULL)),
    CHECK (failure IS NULL OR json_valid(failure))
);

CREATE TABLE IF NOT EXISTS library_source_details (
    item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
    quantity TEXT NOT NULL,
    units TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS library_analysis_definitions (
    id TEXT PRIMARY KEY,
    analysis_id TEXT NOT NULL,
    parameters_json TEXT NOT NULL,
    outputs_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS library_analysis_details (
    item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
    definition_id TEXT NOT NULL REFERENCES library_analysis_definitions(id),
    output_key TEXT NOT NULL,
    quantity TEXT NOT NULL,
    units TEXT NOT NULL,
    custom_name TEXT,
    created_at TEXT NOT NULL,
    UNIQUE (definition_id, output_key)
);

CREATE TABLE IF NOT EXISTS library_external_details (
    item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
    tool TEXT NOT NULL,
    date TEXT,
    notes TEXT,
    links_json TEXT NOT NULL,
    created_at TEXT NOT NULL
);
"#;

/// Detail tables for import and analysis jobs backing `library_jobs` in v26.
pub const V26_JOB_DETAIL_TABLES_DDL: &str = r#"
CREATE TABLE IF NOT EXISTS library_import_job_details (
    job_id TEXT PRIMARY KEY REFERENCES library_jobs(id) ON DELETE CASCADE,
    layer_id TEXT NOT NULL REFERENCES library_items(id),
    state TEXT NOT NULL,
    message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    progress_phase TEXT,
    progress_percent INTEGER
        CHECK (progress_percent IS NULL OR progress_percent BETWEEN 0 AND 100),
    request_json TEXT
);

CREATE TABLE IF NOT EXISTS library_analysis_job_details (
    job_id TEXT PRIMARY KEY REFERENCES library_jobs(id) ON DELETE CASCADE,
    definition_id TEXT NOT NULL REFERENCES library_analysis_definitions(id),
    state TEXT NOT NULL,
    message TEXT,
    recipe_version INTEGER NOT NULL,
    input_generations_json TEXT NOT NULL,
    tool_provenance TEXT,
    created_at TEXT NOT NULL,
    finished_at TEXT,
    updated_at TEXT NOT NULL
);

CREATE INDEX IF NOT EXISTS idx_analysis_job_details_definition
    ON library_analysis_job_details(definition_id, created_at);
"#;

/// Creates a fresh v26 catalogue schema and records `schema_version = '26'`.
pub fn create_v26_schema(connection: &Connection) -> Result<(), LibraryFailure> {
    let tx = connection
        .unchecked_transaction()
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to start v26 schema transaction: {e}"),
        })?;
    tx.execute_batch(V26_TABLES_DDL)
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to create v26 schema: {e}"),
        })?;
    tx.execute(
        "INSERT OR REPLACE INTO lidar_catalogue_meta(key, value) VALUES ('schema_version', ?1)",
        [CATALOGUE_VERSION_V26.to_string()],
    )
    .map_err(|e| LibraryFailure::Sqlite {
        reason: format!("failed to record v26 schema version: {e}"),
    })?;
    tx.commit().map_err(|e| LibraryFailure::Sqlite {
        reason: format!("failed to commit v26 schema: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use canopi_types::library::{LibraryItemKind, LibraryJobOutcome, LibraryJobState, Lineage};

    use super::*;

    fn sql_in_clause<'a>(literals: impl IntoIterator<Item = &'a str>) -> String {
        literals
            .into_iter()
            .map(|lit| format!("'{lit}'"))
            .collect::<Vec<_>>()
            .join(", ")
    }

    #[test]
    fn v26_check_constraints_match_stored_enum_all_tables() {
        let kind_in = format!(
            "CHECK (kind IN ({}))",
            sql_in_clause(LibraryItemKind::ALL.iter().map(|v| v.literal()))
        );
        let lineage_in = format!(
            "CHECK (lineage_tag IN ({}))",
            sql_in_clause(Lineage::ALL.iter().map(|v| v.literal()))
        );
        let state_in = format!(
            "CHECK (state IN ({}))",
            sql_in_clause(LibraryJobState::ALL.iter().map(|v| v.literal()))
        );
        let outcome_in = format!(
            "CHECK (outcome IN ({}))",
            sql_in_clause(LibraryJobOutcome::ALL.iter().map(|v| v.literal()))
        );

        assert!(
            V26_TABLES_DDL.contains(&kind_in),
            "missing kind CHECK: {kind_in}"
        );
        assert!(
            V26_TABLES_DDL.contains(&lineage_in),
            "missing lineage_tag CHECK: {lineage_in}"
        );
        assert!(
            V26_TABLES_DDL.contains(&state_in),
            "missing state CHECK: {state_in}"
        );
        assert!(
            V26_TABLES_DDL.contains(&outcome_in),
            "missing outcome CHECK: {outcome_in}"
        );
    }
}
