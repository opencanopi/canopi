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
