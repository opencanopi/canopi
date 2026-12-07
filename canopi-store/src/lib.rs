//! User-data store crate (`canopi-store`; ADR 0023, ADR 0026; 2.1-M21, 2.1-M52).
//!
//! Owns the user database schema version and the frozen `v9 -> v10` migration step on a verified
//! copy. Depends only on `canopi-support` and `rusqlite` — never on Tauri or `canopi-catalog`.

pub mod error;
pub mod user_db;

pub use error::StoreError;
pub use user_db::{
    CURRENT_USER_DB_VERSION, PREVIOUS_USER_DB_VERSION, migrate_file_v9_to_v10, migrate_v9_to_v10,
    read_schema_version,
};
