//! Typed failures for the Data library crate (ADR 0023, ADR 0025, ADR 0026).

use std::fmt;

/// Typed reason why an analysis parameter value is invalid (`param_invalid{key, code}`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamInvalidCode {
    /// Required parameter was not supplied.
    Missing,
    /// Numeric parameter is outside its allowed bounds.
    OutOfRange,
    /// Choice parameter is not one of the declared options.
    UnknownChoice,
    /// Parameter value has the wrong JSON type.
    InvalidType,
}

impl ParamInvalidCode {
    /// Stable wire literal for this code.
    #[must_use]
    pub const fn literal(self) -> &'static str {
        match self {
            Self::Missing => "missing",
            Self::OutOfRange => "out_of_range",
            Self::UnknownChoice => "unknown_choice",
            Self::InvalidType => "invalid_type",
        }
    }
}

/// Typed failure returned by `canopi-library` leaves and repository operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LibraryFailure {
    /// An analysis parameter failed validation (`param_invalid{key, code}`).
    ParamInvalid {
        /// Parameter key from the analysis registry.
        key: String,
        /// Typed validation failure code.
        code: ParamInvalidCode,
    },
    /// A guarded `library_jobs` transition matched 0 rows (`conflict{what: job}`).
    JobConflict {
        /// Job identifier.
        job_id: String,
        /// Expected state or conflict reason.
        reason: String,
    },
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
    /// A whole-grid analysis exceeded the Desktop cell limit (H1: ≤ 25,000,000 cells).
    OverWholeGridLimit {
        /// Total cells in the input grid.
        cells: u64,
        /// Configured maximum cell limit.
        limit: u64,
    },
    /// A whole-grid analysis exceeded the Web Edition cell limit (`over_web_limit{limit}`, ADR 0030).
    OverWebLimit {
        /// Total cells in the input grid.
        cells: u64,
        /// Configured Web maximum cell limit.
        limit: u64,
    },
    /// A canonicalised GeoJSON vector output exceeded feature count or byte size bounds.
    VectorLimitExceeded {
        /// Diagnostic reason.
        reason: String,
    },
}

impl fmt::Display for LibraryFailure {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::ParamInvalid { key, code } => {
                write!(f, "invalid parameter {key:?}: {}", code.literal())
            }
            Self::JobConflict { job_id, reason } => {
                write!(f, "library job conflict for {job_id:?}: {reason}")
            }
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
            Self::OverWholeGridLimit { cells, limit } => write!(
                f,
                "whole-grid analysis refused: grid has {cells} cells (Desktop limit {limit})"
            ),
            Self::OverWebLimit { cells, limit } => {
                write!(f, "over_web_limit{{limit={limit}}}: grid has {cells} cells")
            }
            Self::VectorLimitExceeded { reason } => {
                write!(f, "vector output limit exceeded: {reason}")
            }
        }
    }
}

impl std::error::Error for LibraryFailure {}
