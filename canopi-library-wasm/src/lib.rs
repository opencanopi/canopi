//! Data library WASM module (`canopi-library-wasm`; ADR 0023, N5, `2.1-M151`).
//!
//! Exports the portable `canopi-library` leaves and windowed terrain engines
//! (`slope_window`, `aspect_window`, `frost_pockets_window`, `allocate_unique_name`,
//! `advise_supported_crs`) behind `wasm-bindgen`.

#![deny(missing_docs)]

use std::collections::HashSet;

use canopi_library::engines::terrain::{
    SlopeUnit, aspect_window as engine_aspect, frost_pockets_window as engine_frost_pockets,
    slope_window as engine_slope,
};
use wasm_bindgen::prelude::wasm_bindgen;

/// Compute windowed terrain slope in degrees over a `width x height` row-major DEM grid.
#[wasm_bindgen]
pub fn slope_window(
    elevations: &[f32],
    width: usize,
    height: usize,
    cell_x_m: f64,
    cell_y_m: f64,
) -> Vec<f32> {
    engine_slope(
        elevations,
        width,
        height,
        cell_x_m,
        cell_y_m,
        SlopeUnit::Degrees,
    )
}

/// Compute windowed terrain aspect in degrees (`-1.0` for flat cells) over a DEM grid.
#[wasm_bindgen]
pub fn aspect_window(
    elevations: &[f32],
    width: usize,
    height: usize,
    cell_x_m: f64,
    cell_y_m: f64,
) -> Vec<f32> {
    engine_aspect(elevations, width, height, cell_x_m, cell_y_m)
}

/// Compute windowed frost-pocket depression depth in metres over a DEM grid.
#[wasm_bindgen]
pub fn frost_pockets_window(
    elevations: &[f32],
    width: usize,
    height: usize,
    radius_cells: usize,
) -> Vec<f32> {
    engine_frost_pockets(elevations, width, height, radius_cells)
}

/// Allocate a unique library item name against a JSON array of existing normalised keys (`2.1-Q58`).
#[wasm_bindgen]
pub fn allocate_unique_name(desired: &str, existing_json: &str) -> String {
    let existing: Vec<String> = serde_json::from_str(existing_json).unwrap_or_default();
    let keys: HashSet<String> = existing
        .iter()
        .map(|name| canopi_library::names::normalize_name_key(name))
        .collect();
    canopi_library::names::allocate_unique_name(desired, &keys).0
}

/// Return a JSON array of recommended supported CRSs for an optional WGS84 `[min_lon, min_lat, max_lon, max_lat]` extent (`2.1-Q98`).
#[wasm_bindgen]
pub fn advise_supported_crs(extent_json: &str) -> String {
    let extent: Option<[f64; 4]> = serde_json::from_str(extent_json).ok();
    let recs = canopi_library::crs_advice::advise_supported_crs(extent);
    serde_json::to_string(&recs).unwrap_or_else(|_| "[]".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn terrain_window_exports_produce_expected_slope_aspect_and_frost_pockets() {
        // 5x5 plane dipping east by 1 m per 1 m cell => 45 deg slope, 90 deg aspect (Florinsky 5x5).
        let dem = [
            12.0_f32, 11.0, 10.0, 9.0, 8.0, //
            12.0, 11.0, 10.0, 9.0, 8.0, //
            12.0, 11.0, 10.0, 9.0, 8.0, //
            12.0, 11.0, 10.0, 9.0, 8.0, //
            12.0, 11.0, 10.0, 9.0, 8.0,
        ];
        let slope = slope_window(&dem, 5, 5, 1.0, 1.0);
        assert!((slope[12] - 45.0).abs() < 0.01, "slope={}", slope[12]);

        let aspect = aspect_window(&dem, 5, 5, 1.0, 1.0);
        assert!((aspect[12] - 90.0).abs() < 0.01, "aspect={}", aspect[12]);

        // 3x3 basin with centre 2 m lower than rim.
        let basin = [
            10.0_f32, 10.0, 10.0, //
            10.0, 8.0, 10.0, //
            10.0, 10.0, 10.0,
        ];
        let frost = frost_pockets_window(&basin, 3, 3, 1);
        assert!((frost[4] - 2.0).abs() < 0.01, "frost={}", frost[4]);
    }

    #[test]
    fn name_allocator_and_crs_advice_exports_round_trip() {
        let name = allocate_unique_name("Parcel DEM", r#"["Parcel DEM","Parcel DEM (2)"]"#);
        assert_eq!(name, "Parcel DEM (3)");

        let recs: serde_json::Value =
            serde_json::from_str(&advise_supported_crs("[2.0, 48.0, 3.0, 49.0]")).expect("json");
        assert!(
            recs.as_array().is_some_and(|arr| !arr.is_empty()),
            "expected CRS recommendations for France extent"
        );
    }
}
