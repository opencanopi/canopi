//! Design Notebook home-key mapping (`ED-06`, user DB v10 `design_notebook_home_keys`).

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::StoreError;

/// Bind a Design Notebook entry `path` to its stable Design `home_key` (`ED-06`).
pub fn bind_notebook_home_key(
    conn: &Connection,
    path: &str,
    home_key: &str,
    now: &str,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO design_notebook_home_keys (path, home_key, updated_at)
         VALUES (?1, ?2, ?3)
         ON CONFLICT(path) DO UPDATE SET home_key = excluded.home_key, updated_at = excluded.updated_at",
        params![path, home_key, now],
    )
    .map_err(|e| StoreError::Sqlite {
        reason: format!("bind notebook home key: {e}"),
    })?;
    Ok(())
}

/// Resolve the Notebook entry `path` registered for `home_key`, if any.
pub fn find_notebook_path_by_home_key(
    conn: &Connection,
    home_key: &str,
) -> Result<Option<String>, StoreError> {
    conn.query_row(
        "SELECT path FROM design_notebook_home_keys WHERE home_key = ?1 ORDER BY updated_at DESC LIMIT 1",
        params![home_key],
        |row| row.get(0),
    )
    .optional()
    .map_err(|e| StoreError::Sqlite {
        reason: format!("find notebook path by home key: {e}"),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::user_db::migrate_v9_to_v10;

    #[test]
    fn notebook_home_key_round_trips_and_cascades_on_entry_delete() {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(
            "PRAGMA user_version = 9;
             PRAGMA foreign_keys = ON;
             CREATE TABLE design_notebook_entries (
                path TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                updated_at TEXT NOT NULL,
                plant_count INTEGER NOT NULL DEFAULT 0,
                sort_order INTEGER NOT NULL DEFAULT 0,
                created_at TEXT NOT NULL,
                last_opened TEXT NOT NULL
             );",
        )
        .expect("seed v9");
        migrate_v9_to_v10(&conn).expect("migrate v10");

        conn.execute(
            "INSERT INTO design_notebook_entries (path, name, updated_at, created_at, last_opened)
             VALUES ('/designs/orchard.canopi', 'Orchard', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
            [],
        )
        .expect("insert entry");

        bind_notebook_home_key(
            &conn,
            "/designs/orchard.canopi",
            "home:draft-1",
            "2026-01-01T00:00:00Z",
        )
        .expect("bind");
        assert_eq!(
            find_notebook_path_by_home_key(&conn, "home:draft-1").expect("find"),
            Some("/designs/orchard.canopi".to_string())
        );

        // Deleting the Notebook entry cascades to remove its home-key row.
        conn.execute(
            "DELETE FROM design_notebook_entries WHERE path = '/designs/orchard.canopi'",
            [],
        )
        .expect("delete entry");
        assert_eq!(
            find_notebook_path_by_home_key(&conn, "home:draft-1").expect("find after delete"),
            None
        );
    }
}
