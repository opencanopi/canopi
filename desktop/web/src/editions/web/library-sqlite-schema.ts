// editions/web/library-sqlite-schema.ts: Exact canopi-library v26 SQLite schema & helpers
// shared between the lazy OPFS SQLite worker and real @sqlite.org/sqlite-wasm unit tests (2.1.5 Stream 4).
// Canonical v26 DDL is loaded directly from `canopi-library/sql/` (single source of truth with Desktop).

import v26TablesSql from '../../../../../canopi-library/sql/v26_tables.sql?raw'
import v26JobDetailTablesSql from '../../../../../canopi-library/sql/v26_job_detail_tables.sql?raw'

const CATALOGUE_VERSION_V26 = 26
export const CATALOGUE_FILENAME = 'lidar-library.sqlite'

const WEB_LIBRARY_ITEM_SUMMARIES_DDL = `
CREATE TABLE IF NOT EXISTS web_library_item_summaries (
  item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
  summary_json TEXT NOT NULL,
  byte_length INTEGER NOT NULL
);
`

const V26_TABLES_DDL = `PRAGMA foreign_keys = ON;\n${v26TablesSql}\n${v26JobDetailTablesSql}\n${WEB_LIBRARY_ITEM_SUMMARIES_DDL}`

export interface SqliteDbLike {
  exec(sql: string, opts?: { readonly bind?: readonly unknown[]; readonly rowMode?: 'array' | 'object'; readonly returnValue?: 'resultRows' }): unknown
  selectValue?(sql: string): unknown
  close?(): void
}

interface PersistedLibraryEntry {
  readonly item: {
    readonly id: string
    readonly name: string
    readonly provenance?: unknown
    readonly [key: string]: unknown
  }
  readonly byteLength: number
}

export function initV26Catalogue(db: SqliteDbLike): void {
  const rows = db.exec('PRAGMA user_version;', { rowMode: 'array', returnValue: 'resultRows' }) as unknown[][]
  const currentVersion = Number(rows?.[0]?.[0] ?? 0)
  if (currentVersion > CATALOGUE_VERSION_V26) {
    throw new Error(`Newer Data library catalogue version ${currentVersion} is not supported by this Canopi build (max v${CATALOGUE_VERSION_V26}).`)
  }
  db.exec(V26_TABLES_DDL)
  db.exec(`PRAGMA user_version = ${CATALOGUE_VERSION_V26};`)
  db.exec(
    "INSERT OR REPLACE INTO lidar_catalogue_meta (key, value) VALUES ('schema_version', ?);",
    { bind: [String(CATALOGUE_VERSION_V26)] },
  )
}

export function readV26ItemEntries<T>(db: SqliteDbLike): T | null {
  const rows = db.exec(
    'SELECT summary_json, byte_length FROM web_library_item_summaries ORDER BY rowid ASC;',
    { rowMode: 'array', returnValue: 'resultRows' },
  ) as unknown[][]
  if (!Array.isArray(rows) || rows.length === 0) return [] as unknown as T
  return rows.map((row) => ({
    item: JSON.parse(String(row[0])) as Record<string, unknown>,
    byteLength: Number(row[1] ?? 0),
  })) as unknown as T
}

export function writeV26ItemEntries(db: SqliteDbLike, value: unknown): void {
  const entries = Array.isArray(value) ? (value as PersistedLibraryEntry[]) : []
  db.exec('BEGIN IMMEDIATE;')
  try {
    db.exec('DELETE FROM web_library_item_summaries;')
    db.exec('DELETE FROM library_items;')
    for (const entry of entries) {
      if (!entry?.item?.id) continue
      const id = String(entry.item.id)
      const name = String(entry.item.name ?? id)
      const lineageTag = entry.item.provenance ? 'analysis' : 'source'
      const nameKey = `${name.trim().toLowerCase()}::${id}`
      db.exec(
        'INSERT INTO library_items (id, kind, lineage_tag, name, name_key) VALUES (?, ?, ?, ?, ?);',
        { bind: [id, 'raster', lineageTag, name, nameKey] },
      )
      db.exec(
        'INSERT INTO web_library_item_summaries (item_id, summary_json, byte_length) VALUES (?, ?, ?);',
        { bind: [id, JSON.stringify(entry.item), Math.max(0, Math.trunc(Number(entry.byteLength ?? 0)))] },
      )
    }
    db.exec('COMMIT;')
  } catch (error) {
    db.exec('ROLLBACK;')
    throw error
  }
}
