//! Species user lists (`favorites` and `recently_viewed`; `2.1-Q131`, `2.1-Q102`).

use rusqlite::{Connection, OptionalExtension, params};

use crate::error::StoreError;

/// Toggle a species in `favorites`. Returns `true` if now favorited, `false` if removed.
pub fn toggle_favorite(
    conn: &Connection,
    canonical_name: &str,
    now: &str,
) -> Result<bool, StoreError> {
    let exists: Option<i64> = conn
        .query_row(
            "SELECT 1 FROM favorites WHERE canonical_name = ?1",
            params![canonical_name],
            |row| row.get(0),
        )
        .optional()
        .map_err(|e| StoreError::Sqlite {
            reason: format!("check favorite: {e}"),
        })?;
    if exists.is_some() {
        conn.execute(
            "DELETE FROM favorites WHERE canonical_name = ?1",
            params![canonical_name],
        )
        .map_err(|e| StoreError::Sqlite {
            reason: format!("remove favorite: {e}"),
        })?;
        Ok(false)
    } else {
        conn.execute(
            "INSERT INTO favorites (canonical_name, added_at) VALUES (?1, ?2)",
            params![canonical_name, now],
        )
        .map_err(|e| StoreError::Sqlite {
            reason: format!("add favorite: {e}"),
        })?;
        Ok(true)
    }
}

/// List favorite canonical names, most recently added first.
pub fn list_favorites(conn: &Connection) -> Result<Vec<String>, StoreError> {
    let mut stmt = conn
        .prepare("SELECT canonical_name FROM favorites ORDER BY added_at DESC, canonical_name ASC")
        .map_err(|e| StoreError::Sqlite {
            reason: format!("prepare list_favorites: {e}"),
        })?;
    let rows = stmt
        .query_map([], |row| row.get(0))
        .map_err(|e| StoreError::Sqlite {
            reason: format!("query list_favorites: {e}"),
        })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| StoreError::Sqlite {
            reason: format!("read favorite: {e}"),
        })?);
    }
    Ok(out)
}

/// Record a species detail view (`2.1-Q102`), keeping the list bounded to `max_entries`.
pub fn record_recently_viewed(
    conn: &Connection,
    canonical_name: &str,
    now: &str,
    max_entries: usize,
) -> Result<(), StoreError> {
    conn.execute(
        "INSERT INTO recently_viewed (canonical_name, viewed_at)
         VALUES (?1, ?2)
         ON CONFLICT(canonical_name) DO UPDATE SET viewed_at = excluded.viewed_at",
        params![canonical_name, now],
    )
    .map_err(|e| StoreError::Sqlite {
        reason: format!("record recently_viewed: {e}"),
    })?;
    let limit = i64::try_from(max_entries).unwrap_or(50);
    conn.execute(
        "DELETE FROM recently_viewed WHERE canonical_name NOT IN (
            SELECT canonical_name FROM recently_viewed ORDER BY viewed_at DESC, canonical_name ASC LIMIT ?1
        )",
        params![limit],
    )
    .map_err(|e| StoreError::Sqlite {
        reason: format!("trim recently_viewed: {e}"),
    })?;
    Ok(())
}

/// List recently viewed canonical names, most recent first, up to `limit`.
pub fn list_recently_viewed(conn: &Connection, limit: usize) -> Result<Vec<String>, StoreError> {
    let limit = i64::try_from(limit).unwrap_or(50);
    let mut stmt = conn
        .prepare(
            "SELECT canonical_name FROM recently_viewed
             ORDER BY viewed_at DESC, canonical_name ASC
             LIMIT ?1",
        )
        .map_err(|e| StoreError::Sqlite {
            reason: format!("prepare list_recently_viewed: {e}"),
        })?;
    let rows = stmt
        .query_map(params![limit], |row| row.get(0))
        .map_err(|e| StoreError::Sqlite {
            reason: format!("query list_recently_viewed: {e}"),
        })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| StoreError::Sqlite {
            reason: format!("read recently_viewed: {e}"),
        })?);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_lists_db() -> Connection {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(
            "CREATE TABLE favorites (canonical_name TEXT PRIMARY KEY, added_at TEXT NOT NULL);
             CREATE TABLE recently_viewed (canonical_name TEXT PRIMARY KEY, viewed_at TEXT NOT NULL);",
        )
        .expect("schema");
        conn
    }

    #[test]
    fn species_user_lists_toggle_favorites_and_cap_recently_viewed() {
        let conn = open_lists_db();
        assert!(toggle_favorite(&conn, "Malus domestica", "2026-01-01T00:00:00Z").unwrap());
        assert!(toggle_favorite(&conn, "Pyrus communis", "2026-01-01T00:01:00Z").unwrap());
        assert_eq!(
            list_favorites(&conn).unwrap(),
            vec!["Pyrus communis", "Malus domestica"]
        );
        assert!(!toggle_favorite(&conn, "Pyrus communis", "2026-01-01T00:02:00Z").unwrap());
        assert_eq!(list_favorites(&conn).unwrap(), vec!["Malus domestica"]);

        record_recently_viewed(&conn, "Species A", "2026-01-01T00:00:00Z", 2).unwrap();
        record_recently_viewed(&conn, "Species B", "2026-01-01T00:01:00Z", 2).unwrap();
        record_recently_viewed(&conn, "Species C", "2026-01-01T00:02:00Z", 2).unwrap();
        assert_eq!(
            list_recently_viewed(&conn, 10).unwrap(),
            vec!["Species C", "Species B"]
        );
    }
}
