//! User-data store crate (`canopi-store`; ADR 0023, ADR 0026; 2.1-M21, 2.1-M52, 2.1-Q67).
//!
//! Owns the user database schema version, the frozen `v9 -> v10` migration step on a verified
//! copy, and the user-DB degraded-mode guard (`2.1-Q67`). Depends only on `canopi-types`,
//! `canopi-support`, and `rusqlite` — never on Tauri or `canopi-catalog`.

pub mod degraded;
pub mod error;
pub mod geojson;
pub mod notebook;
pub mod species_lists;
pub mod stamps;
pub mod user_db;

pub use degraded::UserDbAccess;
pub use error::StoreError;
pub use user_db::{
    CURRENT_USER_DB_VERSION, PREVIOUS_USER_DB_VERSION, migrate_file_v9_to_v10, migrate_v9_to_v10,
    read_schema_version,
};
