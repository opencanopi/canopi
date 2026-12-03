//! Saved object stamps store (`2.1-M88`, contracts §11).
//!
//! Owns the library order (`sort_order` contiguous `0..n-1`), `create_stamp` (appends at
//! `max + 1`), `reorder_stamps`, `delete_stamp`, and `restore_stamp(row, before_id)` so the
//! panel order after create, import, reorder, or undo-delete equals the order after a reload.

use rusqlite::{Connection, params};

use crate::error::StoreError;

/// One persisted saved-object stamp row.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StampRow {
    /// Stable stamp identifier.
    pub id: String,
    /// User-facing stamp name.
    pub name: String,
    /// Serialised `SavedObjectStampPayload` JSON.
    pub payload_json: String,
    /// Zero-based library display order.
    pub sort_order: i64,
    /// ISO-8601 creation timestamp.
    pub created_at: String,
    /// ISO-8601 last-modified timestamp.
    pub updated_at: String,
}

/// List all stamps in their persisted library order (`sort_order ASC, created_at ASC, id ASC`).
pub fn list_stamps(conn: &Connection) -> Result<Vec<StampRow>, StoreError> {
    let mut stmt = conn
        .prepare(
            "SELECT id, name, payload_json, sort_order, created_at, updated_at
             FROM saved_object_stamps
             ORDER BY sort_order ASC, created_at ASC, id ASC",
        )
        .map_err(|e| StoreError::Sqlite {
            reason: format!("prepare list_stamps: {e}"),
        })?;
    let rows = stmt
        .query_map([], |row| {
            Ok(StampRow {
                id: row.get(0)?,
                name: row.get(1)?,
                payload_json: row.get(2)?,
                sort_order: row.get(3)?,
                created_at: row.get(4)?,
                updated_at: row.get(5)?,
            })
        })
        .map_err(|e| StoreError::Sqlite {
            reason: format!("query list_stamps: {e}"),
        })?;
    let mut out = Vec::new();
    for row in rows {
        out.push(row.map_err(|e| StoreError::Sqlite {
            reason: format!("read stamp row: {e}"),
        })?);
    }
    Ok(out)
}

/// Insert a new stamp at `max(sort_order) + 1` (or `0` when empty).
pub fn create_stamp(
    conn: &Connection,
    id: &str,
    name: &str,
    payload_json: &str,
    now: &str,
) -> Result<StampRow, StoreError> {
    let next_order: i64 = conn
        .query_row(
            "SELECT COALESCE(MAX(sort_order) + 1, 0) FROM saved_object_stamps",
            [],
            |row| row.get(0),
        )
        .map_err(|e| StoreError::Sqlite {
            reason: format!("next sort_order: {e}"),
        })?;
    conn.execute(
        "INSERT INTO saved_object_stamps (id, name, payload_json, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?5)",
        params![id, name, payload_json, next_order, now],
    )
    .map_err(|e| StoreError::Sqlite {
        reason: format!("insert stamp: {e}"),
    })?;
    Ok(StampRow {
        id: id.to_string(),
        name: name.to_string(),
        payload_json: payload_json.to_string(),
        sort_order: next_order,
        created_at: now.to_string(),
        updated_at: now.to_string(),
    })
}

/// Delete a stamp by id, returning whether a row was removed.
pub fn delete_stamp(conn: &Connection, id: &str) -> Result<bool, StoreError> {
    let removed = conn
        .execute("DELETE FROM saved_object_stamps WHERE id = ?1", params![id])
        .map_err(|e| StoreError::Sqlite {
            reason: format!("delete stamp: {e}"),
        })?;
    Ok(removed > 0)
}

/// Reorder stamps to match `ordered_ids` (writing contiguous `0..n-1` `sort_order`).
pub fn reorder_stamps(
    conn: &Connection,
    ordered_ids: &[&str],
) -> Result<Vec<StampRow>, StoreError> {
    let existing = list_stamps(conn)?;
    let mut final_ids: Vec<String> = Vec::with_capacity(existing.len());
    for id in ordered_ids {
        if existing.iter().any(|row| row.id == *id) && !final_ids.iter().any(|seen| seen == id) {
            final_ids.push((*id).to_string());
        }
    }
    for row in &existing {
        if !final_ids.iter().any(|seen| seen == &row.id) {
            final_ids.push(row.id.clone());
        }
    }
    for (idx, id) in final_ids.iter().enumerate() {
        let order = i64::try_from(idx).unwrap_or(i64::MAX);
        conn.execute(
            "UPDATE saved_object_stamps SET sort_order = ?1 WHERE id = ?2",
            params![order, id],
        )
        .map_err(|e| StoreError::Sqlite {
            reason: format!("reorder stamp {id}: {e}"),
        })?;
    }
    list_stamps(conn)
}

/// Restore a previously deleted stamp whole, placing it before `before_id` if present
/// (or at the end when `before_id` is `None` or no longer exists).
pub fn restore_stamp(
    conn: &Connection,
    row: &StampRow,
    before_id: Option<&str>,
) -> Result<Vec<StampRow>, StoreError> {
    let current = list_stamps(conn)?;
    let mut ids: Vec<String> = current
        .into_iter()
        .filter(|item| item.id != row.id)
        .map(|item| item.id)
        .collect();

    let insert_at = before_id
        .and_then(|target| ids.iter().position(|id| id == target))
        .unwrap_or(ids.len());
    ids.insert(insert_at, row.id.clone());

    conn.execute(
        "INSERT OR REPLACE INTO saved_object_stamps (id, name, payload_json, sort_order, created_at, updated_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
        params![
            row.id,
            row.name,
            row.payload_json,
            row.sort_order,
            row.created_at,
            row.updated_at
        ],
    )
    .map_err(|e| StoreError::Sqlite {
        reason: format!("restore stamp {}: {e}", row.id),
    })?;

    let id_refs: Vec<&str> = ids.iter().map(String::as_str).collect();
    reorder_stamps(conn, &id_refs)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn open_stamps_db() -> Connection {
        let conn = Connection::open_in_memory().expect("open");
        conn.execute_batch(
            "CREATE TABLE saved_object_stamps (
                id TEXT PRIMARY KEY,
                name TEXT NOT NULL,
                payload_json TEXT NOT NULL,
                sort_order INTEGER NOT NULL,
                created_at TEXT NOT NULL,
                updated_at TEXT NOT NULL
            );",
        )
        .expect("schema");
        conn
    }

    #[test]
    fn stamp_order_after_create_import_reorder_and_restore_survives_reload() {
        let conn = open_stamps_db();
        let a = create_stamp(&conn, "s-a", "Guild A", "{}", "2026-01-01T00:00:00Z").unwrap();
        let b = create_stamp(&conn, "s-b", "Guild B", "{}", "2026-01-01T00:01:00Z").unwrap();
        let c = create_stamp(&conn, "s-c", "Guild C", "{}", "2026-01-01T00:02:00Z").unwrap();
        assert_eq!([a.sort_order, b.sort_order, c.sort_order], [0, 1, 2]);

        let reordered = reorder_stamps(&conn, &["s-c", "s-a", "s-b"]).unwrap();
        let ids: Vec<&str> = reordered.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids, vec!["s-c", "s-a", "s-b"]);

        // Delete middle item and restore before its former successor ("s-b").
        assert!(delete_stamp(&conn, "s-a").unwrap());
        let restored = restore_stamp(&conn, &a, Some("s-b")).unwrap();
        let ids_after_restore: Vec<&str> = restored.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids_after_restore, vec!["s-c", "s-a", "s-b"]);

        // Reloading from SQLite yields the exact same order.
        let reloaded = list_stamps(&conn).unwrap();
        let ids_reloaded: Vec<&str> = reloaded.iter().map(|r| r.id.as_str()).collect();
        assert_eq!(ids_reloaded, vec!["s-c", "s-a", "s-b"]);
    }
}
