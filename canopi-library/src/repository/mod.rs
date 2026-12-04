//! Data library SQLite repository (ADR 0023, ADR 0026; `2.1-M4`, `2.1-M21`, `2.1-M474`).
//!
//! All SQL in `canopi-library` lives exclusively in this module.
//! [`decode`] is the single row decoder calling [`crate::kinds::parse_kind`] and
//! [`crate::lineage::parse_lineage`]; unknown literals are refused with a typed
//! [`LibraryFailure`].

pub mod jobs_repo;
pub mod migrate;
pub mod schema;
pub mod v26_writes;

use canopi_types::library::{LibraryItemKind, LibraryJobOutcome, LibraryJobState, Lineage};
use rusqlite::{Connection, OptionalExtension as _};

use crate::error::LibraryFailure;
use crate::kinds::parse_kind;
use crate::lineage::parse_lineage;
use crate::repository::schema::{CATALOGUE_VERSION_V26, create_v26_schema};

/// Raw row from `library_items(id, kind, lineage_tag, name, name_key)`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ItemRow {
    /// Opaque item identifier (`lyr-...`, `item-...`, `vec-...`).
    pub id: String,
    /// Stored `LibraryItemKind` literal.
    pub kind: String,
    /// Stored `Lineage` literal.
    pub lineage_tag: String,
    /// User-facing item display name.
    pub name: String,
    /// Normalized unique name key.
    pub name_key: String,
}

/// Decoded Data library item with domain types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Item {
    /// Opaque item identifier.
    pub id: String,
    /// Validated item kind.
    pub kind: LibraryItemKind,
    /// Validated item lineage tag.
    pub lineage: Lineage,
    /// User-facing item display name.
    pub name: String,
    /// Normalized unique name key.
    pub name_key: String,
}

/// A relative managed path claimed by an item for the janitor (contracts §7 & §9).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LibraryPath(pub String);

/// Decoded row from `library_jobs` (contracts §8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JobRow {
    /// Job identifier.
    pub id: String,
    /// Associated library item id, if any.
    pub item_id: Option<String>,
    /// Validated job state.
    pub state: LibraryJobState,
    /// Validated job outcome (present iff `state == Settled`).
    pub outcome: Option<LibraryJobOutcome>,
    /// Optional failure JSON payload (present iff `outcome == Some(Failed)`).
    pub failure: Option<String>,
    /// Operation identifier (`u-...` or `s-...`).
    pub operation_id: String,
}

/// The single row decoder for `library_items` (contracts §7).
///
/// Calls [`parse_kind`] and [`parse_lineage`]; refuses any unknown literal.
pub fn decode(row: &ItemRow) -> Result<Item, LibraryFailure> {
    let kind = parse_kind(&row.kind)?;
    let lineage = parse_lineage(&row.lineage_tag)?;
    Ok(Item {
        id: row.id.clone(),
        kind,
        lineage,
        name: row.name.clone(),
        name_key: row.name_key.clone(),
    })
}

/// Returns the managed relative path prefixes claimed by an item (contracts §7).
///
/// Exhaustive match on [`LibraryItemKind`] with no wildcard arm so adding a
/// future `PointCloud` variant produces a compiler checklist.
#[must_use]
pub fn claims(item: &Item) -> Vec<LibraryPath> {
    match item.kind {
        LibraryItemKind::Raster => vec![LibraryPath(format!("rasters/{}", item.id))],
        LibraryItemKind::Vector => vec![LibraryPath(format!("vectors/{}", item.id))],
    }
}

/// Collects all managed relative path prefixes claimed by live items and
/// active jobs in `conn`, for [`crate::janitor::sweep`].
pub fn claimed_managed_prefixes(
    conn: &Connection,
) -> Result<std::collections::HashSet<String>, LibraryFailure> {
    let mut claimed = std::collections::HashSet::new();
    for item in list_items(conn)? {
        for LibraryPath(path) in claims(&item) {
            claimed.insert(path);
        }
    }
    let mut stmt = conn
        .prepare("SELECT id FROM library_jobs WHERE state IN ('queued', 'running')")
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to prepare active jobs query: {e}"),
        })?;
    let rows = stmt
        .query_map([], |row| row.get::<_, String>(0))
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to query active jobs: {e}"),
        })?;
    for row in rows {
        let id = row.map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to decode active job id: {e}"),
        })?;
        claimed.insert(format!("staging/{id}"));
    }
    Ok(claimed)
}

/// Parses a stored `library_jobs.state` literal.
pub fn parse_job_state(literal: &str) -> Result<LibraryJobState, LibraryFailure> {
    for state in LibraryJobState::ALL {
        if state.literal() == literal {
            return Ok(state);
        }
    }
    Err(LibraryFailure::UnknownJobLiteral {
        column: "state",
        literal: literal.to_string(),
    })
}

/// Parses a stored `library_jobs.outcome` literal.
pub fn parse_job_outcome(literal: &str) -> Result<LibraryJobOutcome, LibraryFailure> {
    for outcome in LibraryJobOutcome::ALL {
        if outcome.literal() == literal {
            return Ok(outcome);
        }
    }
    Err(LibraryFailure::UnknownJobLiteral {
        column: "outcome",
        literal: literal.to_string(),
    })
}

/// Reads `schema_version` from `lidar_catalogue_meta`, or `None` if uninitialised.
pub fn stored_version(connection: &Connection) -> Result<Option<i32>, LibraryFailure> {
    let has_meta: bool = connection
        .query_row(
            "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'lidar_catalogue_meta')",
            [],
            |row| row.get(0),
        )
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to inspect lidar_catalogue_meta: {e}"),
        })?;
    if !has_meta {
        return Ok(None);
    }
    connection
        .query_row(
            "SELECT value FROM lidar_catalogue_meta WHERE key = 'schema_version'",
            [],
            |row| row.get::<_, String>(0),
        )
        .optional()
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to read schema_version: {e}"),
        })?
        .map(|value| {
            value.parse::<i32>().map_err(|_| LibraryFailure::Damaged {
                reason: format!("unreadable catalogue schema_version {value:?}"),
            })
        })
        .transpose()
}

/// Opens a fresh in-memory v26 catalogue.
pub fn open_in_memory() -> Result<Connection, LibraryFailure> {
    let connection = Connection::open_in_memory().map_err(|e| LibraryFailure::Sqlite {
        reason: format!("failed to open in-memory catalogue: {e}"),
    })?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to enable foreign_keys: {e}"),
        })?;
    create_v26_schema(&connection)?;
    Ok(connection)
}

/// Resolves a single item by its opaque `LibraryItemId` (`repository::resolve`, contracts §7).
pub fn resolve(connection: &Connection, id: &str) -> Result<Option<Item>, LibraryFailure> {
    let row = connection
        .query_row(
            "SELECT id, kind, lineage_tag, name, name_key FROM library_items WHERE id = ?1",
            [id],
            |r| {
                Ok(ItemRow {
                    id: r.get(0)?,
                    kind: r.get(1)?,
                    lineage_tag: r.get(2)?,
                    name: r.get(3)?,
                    name_key: r.get(4)?,
                })
            },
        )
        .optional()
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to resolve item {id}: {e}"),
        })?;
    row.as_ref().map(decode).transpose()
}

/// Lists every item in `library_items`, decoded through [`decode`].
pub fn list_items(connection: &Connection) -> Result<Vec<Item>, LibraryFailure> {
    let mut stmt = connection
        .prepare("SELECT id, kind, lineage_tag, name, name_key FROM library_items ORDER BY id")
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to prepare list_items: {e}"),
        })?;
    let rows = stmt
        .query_map([], |r| {
            Ok(ItemRow {
                id: r.get(0)?,
                kind: r.get(1)?,
                lineage_tag: r.get(2)?,
                name: r.get(3)?,
                name_key: r.get(4)?,
            })
        })
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to query library_items: {e}"),
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to read library_items row: {e}"),
        })?;
    rows.iter().map(decode).collect()
}

/// Lists every job in `library_jobs`, validating stored `state` and `outcome` literals.
pub fn list_jobs(connection: &Connection) -> Result<Vec<JobRow>, LibraryFailure> {
    let mut stmt = connection
        .prepare(
            "SELECT id, item_id, state, outcome, failure, operation_id FROM library_jobs ORDER BY id",
        )
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to prepare list_jobs: {e}"),
        })?;
    let raw_rows = stmt
        .query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
                r.get::<_, Option<String>>(4)?,
                r.get::<_, String>(5)?,
            ))
        })
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to query library_jobs: {e}"),
        })?
        .collect::<Result<Vec<_>, _>>()
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to read library_jobs row: {e}"),
        })?;

    let mut out = Vec::with_capacity(raw_rows.len());
    for (id, item_id, state_raw, outcome_raw, failure, operation_id) in raw_rows {
        let state = parse_job_state(&state_raw)?;
        let outcome = outcome_raw.as_deref().map(parse_job_outcome).transpose()?;
        out.push(JobRow {
            id,
            item_id,
            state,
            outcome,
            failure,
            operation_id,
        });
    }
    Ok(out)
}

/// Opens (or creates) a v26 catalogue on disk, refusing any version other than 26.
#[cfg(feature = "native")]
pub fn open_v26(path: &std::path::Path) -> Result<Connection, LibraryFailure> {
    let connection = Connection::open(path).map_err(|e| LibraryFailure::Sqlite {
        reason: format!("failed to open catalogue: {e}"),
    })?;
    connection
        .pragma_update(None, "journal_mode", "WAL")
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to enable WAL: {e}"),
        })?;
    connection
        .pragma_update(None, "foreign_keys", "ON")
        .map_err(|e| LibraryFailure::Sqlite {
            reason: format!("failed to enable foreign_keys: {e}"),
        })?;
    match stored_version(&connection)? {
        None => create_v26_schema(&connection)?,
        Some(CATALOGUE_VERSION_V26) => {}
        Some(found) => {
            return Err(LibraryFailure::UnsupportedSchemaVersion {
                found,
                current: CATALOGUE_VERSION_V26,
            });
        }
    }
    Ok(connection)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::repository::migrate::migrate_v25_to_v26_in_connection;

    const FROZEN_V25_FIXTURE: &str =
        include_str!("../../../desktop/src/test_fixtures/frozen/catalogue-25-probe.sql");
    const FROZEN_V26_FIXTURE: &str =
        include_str!("../../../desktop/src/test_fixtures/frozen/catalogue-26.sql");

    #[test]
    fn decode_reads_frozen_catalogue_26_items_and_jobs() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(FROZEN_V26_FIXTURE).unwrap();

        assert_eq!(stored_version(&conn), Ok(Some(26)));
        let items = list_items(&conn).unwrap();
        assert_eq!(items.len(), 4);
        assert_eq!(
            resolve(&conn, "vec-0000018f2a3b4c5d0004")
                .unwrap()
                .unwrap()
                .kind,
            LibraryItemKind::Vector
        );
        assert_eq!(
            resolve(&conn, "lyr-0000018f2a3b4c5d0005")
                .unwrap()
                .unwrap()
                .lineage,
            Lineage::External
        );

        let jobs = list_jobs(&conn).unwrap();
        assert_eq!(jobs.len(), 7);
        assert_eq!(jobs[0].state, LibraryJobState::Settled);
        assert_eq!(jobs[0].outcome, Some(LibraryJobOutcome::Succeeded));
    }

    #[test]
    fn decode_refuses_unknown_kind_and_never_defaults_to_raster() {
        let bad = ItemRow {
            id: "pc-1".to_string(),
            kind: "point_cloud".to_string(),
            lineage_tag: "source".to_string(),
            name: "Cloud".to_string(),
            name_key: "cloud".to_string(),
        };
        assert_eq!(
            decode(&bad),
            Err(LibraryFailure::UnknownKind {
                literal: "point_cloud".to_string()
            })
        );
    }

    #[test]
    fn v25_to_v26_migrates_frozen_v25_fixture_keeping_ids_and_meta() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(FROZEN_V25_FIXTURE).unwrap();

        assert_eq!(stored_version(&conn), Ok(Some(25)));
        migrate_v25_to_v26_in_connection(&mut conn).unwrap();
        assert_eq!(stored_version(&conn), Ok(Some(26)));

        let items = list_items(&conn).unwrap();
        assert_eq!(items.len(), 2);

        let source = resolve(&conn, "lyr-0000018f2a3b4c5d0001").unwrap().unwrap();
        assert_eq!(source.kind, LibraryItemKind::Raster);
        assert_eq!(source.lineage, Lineage::Source);
        assert_eq!(source.name, "Orchard terrain");
        assert_eq!(source.name_key, "orchard terrain");
        assert_eq!(
            claims(&source),
            vec![LibraryPath("rasters/lyr-0000018f2a3b4c5d0001".to_string())]
        );

        let derived = resolve(&conn, "item-0000018f2a3b4c5d0003")
            .unwrap()
            .unwrap();
        assert_eq!(derived.kind, LibraryItemKind::Raster);
        assert_eq!(derived.lineage, Lineage::Analysis);
        assert_eq!(derived.name, "Orchard slope");
        assert_eq!(derived.name_key, "orchard slope");
    }

    #[test]
    fn v25_to_v26_refuses_duplicate_id_across_source_and_derived_tables() {
        let mut conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(FROZEN_V25_FIXTURE).unwrap();
        conn.execute(
            "INSERT INTO lidar_derived_items(id, definition_id, output_key, item_kind, quantity, units, name, created_at)
             VALUES ('lyr-0000018f2a3b4c5d0001', 'adef-0000018f2a3b4c5d0002', 'dup', 'raster', 'slope', '°', 'Dup', '1790000000003')",
            [],
        )
        .unwrap();

        let err = migrate_v25_to_v26_in_connection(&mut conn).unwrap_err();
        assert_eq!(
            err,
            LibraryFailure::DuplicateItemId {
                id: "lyr-0000018f2a3b4c5d0001".to_string()
            }
        );
        // Transaction rolled back: schema_version stays 25.
        assert_eq!(stored_version(&conn), Ok(Some(25)));
    }

    #[cfg(feature = "native")]
    #[test]
    fn migrate_file_v25_to_v26_swaps_verified_copy_and_leaves_original_on_failure() {
        let dir = tempfile::tempdir().unwrap();
        let db_path = dir.path().join(schema::CATALOGUE_FILENAME);

        // 1. Valid v25 fixture migrates in place on a verified copy to v26.
        {
            let conn = Connection::open(&db_path).unwrap();
            conn.execute_batch(FROZEN_V25_FIXTURE).unwrap();
        }
        migrate::migrate_file_v25_to_v26(&db_path).unwrap();
        let conn = open_v26(&db_path).unwrap();
        assert_eq!(stored_version(&conn), Ok(Some(26)));
        assert_eq!(list_items(&conn).unwrap().len(), 2);
        drop(conn);

        // 2. Duplicate-id v25 fixture fails without modifying the original file.
        let bad_path = dir.path().join("bad-v25.sqlite");
        {
            let conn = Connection::open(&bad_path).unwrap();
            conn.execute_batch(FROZEN_V25_FIXTURE).unwrap();
            conn.execute(
                "INSERT INTO lidar_derived_items(id, definition_id, output_key, item_kind, quantity, units, name, created_at)
                 VALUES ('lyr-0000018f2a3b4c5d0001', 'adef-0000018f2a3b4c5d0002', 'dup', 'raster', 'slope', '°', 'Dup', '1790000000003')",
                [],
            )
            .unwrap();
        }
        let before = std::fs::read(&bad_path).unwrap();
        let err = migrate::migrate_file_v25_to_v26(&bad_path).unwrap_err();
        assert!(matches!(err, LibraryFailure::DuplicateItemId { .. }));
        assert_eq!(std::fs::read(&bad_path).unwrap(), before);
    }
}
