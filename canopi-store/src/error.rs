//! Typed errors for `canopi-store`.

use std::fmt;

/// Typed failure returned by `canopi-store` operations.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// Underlying filesystem or durable-publish failure.
    Io { reason: String },
    /// SQLite operation failure.
    Sqlite { reason: String },
    /// The database's `user_version` does not match the expected migration source.
    UnsupportedVersion { found: i32, expected: i32 },
    /// Integrity or foreign-key verification failed on the migrated copy.
    IntegrityFailed { reason: String },
    /// The user-DB store is degraded (`Unavailable` or `NewerReadOnly`, `2.1-Q67`),
    /// so user-DB features are off and writes are refused.
    DegradedReadOnly { reason: String },
}

impl fmt::Display for StoreError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Io { reason } => write!(f, "store I/O error: {reason}"),
            Self::Sqlite { reason } => write!(f, "store SQLite error: {reason}"),
            Self::UnsupportedVersion { found, expected } => {
                write!(
                    f,
                    "unsupported user DB schema version {found} (expected {expected})"
                )
            }
            Self::IntegrityFailed { reason } => {
                write!(f, "user DB integrity check failed: {reason}")
            }
            Self::DegradedReadOnly { reason } => {
                write!(f, "user DB is degraded and read-only: {reason}")
            }
        }
    }
}

impl std::error::Error for StoreError {}
