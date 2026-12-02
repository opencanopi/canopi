//! Typed failures for the Data library crate (ADR 0023, ADR 0025, ADR 0026).

use std::fmt;

/// Typed failure returned by `canopi-library` leaves and repository operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryFailure {
    /// Stored `library_items.kind` literal is unknown to this build.
    UnknownKind {
        /// The unrecognised stored literal.
        literal: String,
    },
    /// Stored `library_items.lineage_tag` literal is unknown to this build.
    UnknownLineage {
        /// The unrecognised stored literal.
        literal: String,
    },
    /// Stored `library_jobs.state` or `outcome` literal is unknown to this build.
    UnknownJobLiteral {
        /// Column name (`state` or `outcome`).
        column: &'static str,
        /// The unrecognised stored literal.
        literal: String,
    },
    /// A catalogue v25 -> v26 migration found the same item id in both `lidar_source_layers`
    /// and `lidar_derived_items` (contracts §7 Identity).
    DuplicateItemId {
        /// The colliding item id.
        id: String,
    },
    /// The catalogue schema version is outside this build's supported range.
    UnsupportedSchemaVersion {
        /// The version found in `lidar_catalogue_meta`.
        found: i32,
        /// The current version this build writes.
        current: i32,
    },
    /// The catalogue database is damaged or failed integrity verification.
    Damaged {
        /// Diagnostic reason.
        reason: String,
    },
    /// A migration step failed; the original file is left untouched.
    MigrationFailed {
        /// Schema version being migrated from.
        from: u32,
        /// Diagnostic reason.
        reason: String,
    },
    /// A SQLite operation failed.
    Sqlite {
        /// Diagnostic reason.
        reason: String,
    },
    /// A filesystem or durable-publish operation failed.
    Io {
        /// Diagnostic reason.
        reason: String,
    },
}

impl fmt::Display for LibraryFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::UnknownKind { literal } => {
                write!(f, "unknown library item kind literal: {literal:?}")
            }
            Self::UnknownLineage { literal } => {
                write!(f, "unknown library item lineage literal: {literal:?}")
            }
            Self::UnknownJobLiteral { column, literal } => {
                write!(f, "unknown library job {column} literal: {literal:?}")
            }
            Self::DuplicateItemId { id } => {
                write!(
                    f,
                    "catalogue migration refused: item id {id:?} exists in both source and derived tables"
                )
            }
            Self::UnsupportedSchemaVersion { found, current } => {
                write!(
                    f,
                    "library catalogue schema version {found} is not supported (expected {current})"
                )
            }
            Self::Damaged { reason } => write!(f, "damaged library catalogue: {reason}"),
            Self::MigrationFailed { from, reason } => {
                write!(f, "catalogue migration from v{from} failed: {reason}")
            }
            Self::Sqlite { reason } => write!(f, "library catalogue SQLite error: {reason}"),
            Self::Io { reason } => write!(f, "library catalogue I/O error: {reason}"),
        }
    }
}

impl std::error::Error for LibraryFailure {}
