//! Data library crate (ADR 0023, ADR 0026; `2.1-M4`, `2.1-M21`, `2.1-M474`).
//!
//! Internal layering order (strictly acyclic):
//! `leaves` (`error`, `grid`, `kinds`, `lineage`, `names`) < `repository`.
//!
//! - `catalogue` feature: portable leaves and SQLite repository (builds for `wasm32-unknown-unknown`).
//! - `native` feature (default): adds durable copy/swap migration over `canopi-support`.
//! - No Tauri dependency; all SQL lives exclusively in [`repository`].

pub mod crs;
pub mod crs_advice;
pub mod engines;
pub mod error;
pub mod grid;
#[cfg(feature = "native")]
pub mod janitor;
#[cfg(feature = "catalogue")]
pub mod jobs;
pub mod kinds;
pub mod lineage;
pub mod names;
#[cfg(feature = "catalogue")]
pub mod repository;
pub mod vector_geojson;
