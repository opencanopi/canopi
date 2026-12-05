// editions/web/library-sqlite-schema.ts: Exact canopi-library v26 SQLite schema & helpers
// shared between the lazy OPFS SQLite worker and real @sqlite.org/sqlite-wasm unit tests (2.1.5 Stream 4).

const CATALOGUE_VERSION_V26 = 26
export const CATALOGUE_FILENAME = 'lidar-library.sqlite'

const V26_TABLES_DDL = `
PRAGMA foreign_keys = ON;
CREATE TABLE IF NOT EXISTS lidar_catalogue_meta (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS library_items (
  id TEXT PRIMARY KEY,
  kind TEXT NOT NULL CHECK (kind IN ('raster', 'vector')),
  lineage_tag TEXT NOT NULL CHECK (lineage_tag IN ('source', 'analysis', 'external')),
  name TEXT NOT NULL,
  name_key TEXT NOT NULL UNIQUE
);
CREATE TABLE IF NOT EXISTS library_jobs (
  id TEXT PRIMARY KEY,
  item_id TEXT REFERENCES library_items(id),
  state TEXT NOT NULL CHECK (state IN ('queued', 'running', 'settling', 'settled')),
  outcome TEXT CHECK (outcome IN ('succeeded', 'failed', 'cancelled', 'interrupted')),
  failure TEXT,
  operation_id TEXT NOT NULL,
  CHECK ((state = 'settled') = (outcome IS NOT NULL)),
  CHECK ((outcome IS 'failed') = (failure IS NOT NULL)),
  CHECK (failure IS NULL OR json_valid(failure))
);
CREATE TABLE IF NOT EXISTS library_source_details (
  item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
  quantity TEXT NOT NULL,
  units TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS library_analysis_definitions (
  id TEXT PRIMARY KEY,
  analysis_id TEXT NOT NULL,
  parameters_json TEXT NOT NULL,
  outputs_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS library_analysis_details (
  item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
  definition_id TEXT NOT NULL REFERENCES library_analysis_definitions(id),
  output_key TEXT NOT NULL,
  quantity TEXT NOT NULL,
  units TEXT NOT NULL,
  custom_name TEXT,
  created_at TEXT NOT NULL,
  UNIQUE (definition_id, output_key)
);
CREATE TABLE IF NOT EXISTS library_external_details (
  item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
  tool TEXT NOT NULL,
  date TEXT,
  notes TEXT,
  links_json TEXT NOT NULL,
  created_at TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS library_import_job_details (
  job_id TEXT PRIMARY KEY REFERENCES library_jobs(id) ON DELETE CASCADE,
  layer_id TEXT NOT NULL REFERENCES library_items(id),
  state TEXT NOT NULL,
  message TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  progress_phase TEXT,
  progress_percent INTEGER CHECK (progress_percent IS NULL OR progress_percent BETWEEN 0 AND 100),
  request_json TEXT
);
CREATE TABLE IF NOT EXISTS library_analysis_job_details (
  job_id TEXT PRIMARY KEY REFERENCES library_jobs(id) ON DELETE CASCADE,
  definition_id TEXT NOT NULL REFERENCES library_analysis_definitions(id),
  state TEXT NOT NULL,
  message TEXT,
  recipe_version INTEGER NOT NULL,
  input_generations_json TEXT NOT NULL,
  tool_provenance TEXT,
  created_at TEXT NOT NULL,
  finished_at TEXT,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_analysis_job_details_definition
  ON library_analysis_job_details(definition_id, created_at);
CREATE TABLE IF NOT EXISTS web_library_item_summaries (
  item_id TEXT PRIMARY KEY REFERENCES library_items(id) ON DELETE CASCADE,
  summary_json TEXT NOT NULL,
  byte_length INTEGER NOT NULL
);
`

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
