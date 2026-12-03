//! User-DB degraded-mode guard (`2.1-Q67`, ADR 0026).
//!
//! While the user database is degraded (`Unavailable`, `NewerReadOnly`, `RefusedNewer`,
//! or not yet ready), user-DB features are off for the session and writes are refused
//! without mutating the store on disk.

use canopi_types::health::StoreOpenStatus;

use crate::error::StoreError;

/// Access policy derived from the user database's [`StoreOpenStatus`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UserDbAccess {
    status: StoreOpenStatus,
}

impl UserDbAccess {
    /// Build an access guard for the given store open status.
    #[must_use]
    pub const fn new(status: StoreOpenStatus) -> Self {
        Self { status }
    }

    /// The underlying open status.
    #[must_use]
    pub const fn status(&self) -> &StoreOpenStatus {
        &self.status
    }

    /// Whether the user DB is degraded (`2.1-Q67`).
    #[must_use]
    pub const fn is_degraded(&self) -> bool {
        matches!(
            self.status,
            StoreOpenStatus::Opening
                | StoreOpenStatus::Migrating
                | StoreOpenStatus::NewerReadOnly
                | StoreOpenStatus::RefusedNewer
                | StoreOpenStatus::Unavailable { .. }
        )
    }

    /// Whether user-DB-backed features (favorites, recently viewed, stamps, notebook writes)
    /// are enabled in this session (`2.1-Q67`).
    #[must_use]
    pub const fn features_enabled(&self) -> bool {
        !self.is_degraded()
    }

    /// Refuse writes when the store is degraded (`2.1-Q67`).
    pub fn ensure_writable(&self) -> Result<(), StoreError> {
        match &self.status {
            StoreOpenStatus::Unavailable { .. } => Err(StoreError::DegradedReadOnly {
                reason: "user database is unavailable for this session".to_string(),
            }),
            StoreOpenStatus::NewerReadOnly | StoreOpenStatus::RefusedNewer => {
                Err(StoreError::DegradedReadOnly {
                    reason: "user database was written by a newer Canopi and is read-only"
                        .to_string(),
                })
            }
            StoreOpenStatus::Opening | StoreOpenStatus::Migrating => {
                Err(StoreError::DegradedReadOnly {
                    reason: "user database is not ready yet".to_string(),
                })
            }
            StoreOpenStatus::Ready
            | StoreOpenStatus::Recovered { .. }
            | StoreOpenStatus::SetAsideDamaged { .. } => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use canopi_types::failure::FailureCode;

    use super::*;

    #[test]
    fn user_db_degraded_mode_refuses_writes_and_reports_features_off() {
        let degraded = [
            StoreOpenStatus::Opening,
            StoreOpenStatus::Migrating,
            StoreOpenStatus::NewerReadOnly,
            StoreOpenStatus::RefusedNewer,
            StoreOpenStatus::Unavailable {
                code: FailureCode::Unavailable,
            },
        ];
        for status in degraded {
            let access = UserDbAccess::new(status.clone());
            assert!(access.is_degraded(), "{status:?} must be degraded");
            assert!(
                !access.features_enabled(),
                "{status:?} must disable user-DB features (2.1-Q67)"
            );
            assert!(
                matches!(
                    access.ensure_writable(),
                    Err(StoreError::DegradedReadOnly { .. })
                ),
                "{status:?} must refuse writes"
            );
        }

        let writable = [
            StoreOpenStatus::Ready,
            StoreOpenStatus::Recovered {
                items: 2,
                generated: 0,
            },
            StoreOpenStatus::SetAsideDamaged {
                file: "user.db.damaged".to_string(),
            },
        ];
        for status in writable {
            let access = UserDbAccess::new(status.clone());
            assert!(!access.is_degraded(), "{status:?} is not degraded");
            assert!(access.features_enabled(), "{status:?} enables features");
            assert!(access.ensure_writable().is_ok(), "{status:?} allows writes");
        }
    }
}
