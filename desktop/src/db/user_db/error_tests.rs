//! What a failed user DB open tells its reader (mutation exit, canopi-tnfd): the startup log and an internal startup
//! failure read `UserDbInitError` through `Display`, and its cause through `std::error::Error::source`.

use super::{CURRENT_USER_DB_VERSION, UserDbInitError};
use crate::db::UserDb;
use crate::test_scratch::TestScratch;
use rusqlite::Connection;
use std::error::Error;

#[test]
fn a_user_db_that_cannot_be_opened_says_so_and_keeps_its_sqlite_cause() {
    let scratch = TestScratch::new("user-db-open-error");
    let path = scratch.join("missing-folder").join("user.db");

    let Err(error) = UserDb::open(&path) else {
        panic!("a user DB in a missing folder cannot open");
    };

    assert!(matches!(error, UserDbInitError::Open(_)), "{error:?}");
    let message = error.to_string();
    assert!(
        message.starts_with("failed to open user database: "),
        "{message}"
    );
    let cause = error.source().expect("the SQLite failure is the cause");
    assert!(message.ends_with(&cause.to_string()), "{message}");
}

#[test]
fn a_newer_user_db_refused_read_write_names_both_versions_and_has_no_cause() {
    let conn = Connection::open_in_memory().unwrap();
    conn.pragma_update(None, "user_version", CURRENT_USER_DB_VERSION + 1)
        .unwrap();

    let Err(error) = UserDb::initialize(conn) else {
        panic!("a newer user DB is refused read-write");
    };

    assert_eq!(
        error.to_string(),
        format!(
            "user database schema version {} was written by a newer Canopi (this version reads {}); open it with that newer Canopi",
            CURRENT_USER_DB_VERSION + 1,
            CURRENT_USER_DB_VERSION
        )
    );
    assert!(error.source().is_none());
}

/// A Canopi 2.0 (v9) user database migrates durably to v10 via `canopi-store`,
/// preserving all v9 rows and adding `design_notebook_home_keys` without setting aside.
#[test]
fn a_v9_user_db_migrates_durably_to_v10_via_canopi_store() {
    let scratch = crate::test_scratch::TestScratch::new("user-db-v9-migrates-to-v10");
    let path = scratch.join("v9_to_v10.db");
    {
        let conn = rusqlite::Connection::open(&path).unwrap();
        conn.execute_batch(super::SCHEMA).unwrap();
        conn.execute_batch("DROP TABLE IF EXISTS design_notebook_home_keys;")
            .unwrap();
        conn.execute(
            "INSERT INTO favorites (canonical_name, added_at) VALUES ('Malus domestica', '2026-05-01T10:00:00Z')",
            [],
        )
        .unwrap();
        conn.pragma_update(None, "user_version", canopi_store::PREVIOUS_USER_DB_VERSION)
            .unwrap();
    }

    let (user_db, opened) = crate::db::UserDb::open(&path).unwrap();
    assert_eq!(
        (opened.status, opened.notice),
        (canopi_types::health::StoreOpenStatus::Ready, None)
    );
    {
        let conn = user_db.acquire();
        assert_eq!(
            super::schema_version(&conn).unwrap(),
            super::CURRENT_USER_DB_VERSION
        );
        assert_eq!(
            super::get_favorite_names(&conn).unwrap(),
            vec!["Malus domestica".to_string()]
        );
        let has_home_keys: bool = conn
            .query_row(
                "SELECT EXISTS(SELECT 1 FROM sqlite_master WHERE type = 'table' AND name = 'design_notebook_home_keys')",
                [],
                |row| row.get(0),
            )
            .unwrap();
        assert!(has_home_keys);
    }
    drop(user_db);
    let _ = std::fs::remove_dir_all(&scratch);
}

#[test]
fn initialization_enables_foreign_keys_on_a_new_database() {
    let user_db =
        crate::db::UserDb::initialize(rusqlite::Connection::open_in_memory().unwrap()).unwrap();
    let conn = user_db.acquire();

    let enabled: i32 = conn
        .pragma_query_value(None, "foreign_keys", |row| row.get(0))
        .unwrap();

    assert_eq!(enabled, 1);
}
