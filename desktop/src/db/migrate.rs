//! User database file migration runner (`2.1-M21`, ADR 0026).

use std::path::{Path, PathBuf};

use canopi_types::health::StoreId;
use canopi_types::store_chain::{
    Admission, Chain, Step, USER_DB_CHAIN, USER_DB_FLOOR, admit_version,
};

use super::user_db::{self, UserDbInitError};

const FILE_STEPS: &[Step<PathBuf, canopi_store::StoreError>] = &[Step {
    from: 9,
    run: |p| canopi_store::migrate_file_v9_to_v10(&p).map(|()| p),
}];

const FILE_CHAIN: Chain<'static, PathBuf, canopi_store::StoreError> = Chain {
    store: StoreId::UserDb,
    floor: USER_DB_FLOOR.min_readable,
    steps: FILE_STEPS,
    reads_newer_up_to: USER_DB_FLOOR.max_readable,
};

const _: () = {
    assert!(
        FILE_CHAIN.floor == USER_DB_CHAIN.floor,
        "USER_DB_CHAIN floor drift"
    );
    assert!(
        FILE_CHAIN.steps.len() == USER_DB_CHAIN.steps.len(),
        "USER_DB_CHAIN step count drift"
    );
    let mut i = 0;
    while i < FILE_CHAIN.steps.len() {
        assert!(
            FILE_CHAIN.steps[i].from == USER_DB_CHAIN.steps[i].from,
            "USER_DB_CHAIN step version drift"
        );
        i += 1;
    }
};

/// Migrates `path` durably if its header version is within `[floor, current)`.
pub(super) fn migrate_if_needed(path: &Path) -> Result<(), UserDbInitError> {
    if let Some(found) = user_db::header_user_version(path)
        && found > 0
        && matches!(
            admit_version(USER_DB_FLOOR, Some(found as u32)),
            Admission::Migratable { .. }
        )
    {
        FILE_CHAIN
            .run(Some(found as u32), path.to_path_buf())
            .map_err(|e| UserDbInitError::MigrationFailed(format!("{e:?}")))?;
    }
    Ok(())
}
