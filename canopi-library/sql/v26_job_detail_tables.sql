CREATE TABLE IF NOT EXISTS library_import_job_details (
    job_id TEXT PRIMARY KEY REFERENCES library_jobs(id) ON DELETE CASCADE,
    layer_id TEXT NOT NULL REFERENCES library_items(id),
    state TEXT NOT NULL,
    message TEXT,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL,
    progress_phase TEXT,
    progress_percent INTEGER
        CHECK (progress_percent IS NULL OR progress_percent BETWEEN 0 AND 100),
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
