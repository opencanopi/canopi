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

/// Static DDL for catalogue v26 tables (single-source SQL shared with Web Edition).
///
/// The CHECK literals match `LibraryItemKind::ALL`, `Lineage::ALL`,
/// `LibraryJobState::ALL`, and `LibraryJobOutcome::ALL`; unit tests hold every
/// literal in this DDL equal to its enum's `ALL`.
pub const V26_TABLES_DDL: &str = include_str!("../../sql/v26_tables.sql");

/// Detail tables for import and analysis jobs backing `library_jobs` in v26
/// (single-source SQL shared with Web Edition).
pub const V26_JOB_DETAIL_TABLES_DDL: &str = include_str!("../../sql/v26_job_detail_tables.sql");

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

    #[test]
    fn shared_v26_sql_executes_and_creates_all_canonical_tables_and_indexes() {
        let conn = Connection::open_in_memory().expect("open in-memory sqlite");
        conn.execute_batch("PRAGMA foreign_keys = ON;")
            .expect("enable foreign keys");
        conn.execute_batch(V26_TABLES_DDL)
            .expect("execute shared v26_tables.sql");
        conn.execute_batch(V26_JOB_DETAIL_TABLES_DDL)
            .expect("execute shared v26_job_detail_tables.sql");

        let mut stmt = conn
            .prepare(
                "SELECT type, name FROM sqlite_master WHERE type IN ('table', 'index') AND name NOT LIKE 'sqlite_%' ORDER BY type, name",
            )
            .expect("prepare sqlite_master query");
        let objects: Vec<(String, String)> = stmt
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))
            .expect("query sqlite_master")
            .map(|r| r.expect("row"))
            .collect();

        assert_eq!(
            objects,
            vec![
                (
                    "index".to_string(),
                    "idx_analysis_job_details_definition".to_string()
                ),
                (
                    "table".to_string(),
                    "library_analysis_definitions".to_string()
                ),
                ("table".to_string(), "library_analysis_details".to_string()),
                (
                    "table".to_string(),
                    "library_analysis_job_details".to_string()
                ),
                ("table".to_string(), "library_external_details".to_string()),
                (
                    "table".to_string(),
                    "library_import_job_details".to_string()
                ),
                ("table".to_string(), "library_items".to_string()),
                ("table".to_string(), "library_jobs".to_string()),
                ("table".to_string(), "library_source_details".to_string()),
                ("table".to_string(), "lidar_catalogue_meta".to_string()),
            ]
        );
    }
}
