/// <reference types="vite/client" />

interface ImportMetaEnv {
}

/** The Web catalog directory relative to the base, `assets/catalog/<content id>/` (vite.config.ts `define`). */
declare const __CANOPI_WEB_CATALOG_PATH__: string

/** The Cargo workspace version (`Cargo.toml [workspace.package]`, .52.75, vite.config.ts `define`). */
declare const __CANOPI_APP_VERSION__: string

/** The same-origin gzipped DuckDB-WASM module path relative to base (vite.config.ts `define`). */
declare const __CANOPI_DUCKDB_WASM_GZ_PATH__: string

/** The same-origin DuckDB-WASM worker script path relative to base (vite.config.ts `define`). */
declare const __CANOPI_DUCKDB_WORKER_PATH__: string

/** The hashed `canopi-sw` service worker script path relative to base (vite.config.ts `define`). */
declare const __CANOPI_SW_PATH__: string
