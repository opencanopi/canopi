//! Pure-Rust portable engines layer (ADR 0023; `2.1-Q65`, `2.1-M44`).
//!
//! No `Path`, `std::fs`, or Tauri dependency; builds for both native and
//! `wasm32-unknown-unknown`.

pub mod contours;
pub mod terrain;
pub mod whole_grid;
