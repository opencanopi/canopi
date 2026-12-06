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

/// Extract canonicalised WGS84 GeoJSON contours from a bounded DEM grid (`terrain.contours@1`).
///
/// `options` is an 11-element slice `[origin_x, origin_y, cell_x, cell_y, nodata_or_nan,
/// crs_epsg, interval_m, base_m, smooth, tolerance_deg, max_web_cells]`. Refuses grids
/// exceeding `max_web_cells` (`over_web_limit{limit}`, ADR 0030) with zero silent downsampling.
#[wasm_bindgen]
pub fn contours_whole_grid(
    elevations: &[f32],
    width: usize,
    height: usize,
    options: &[f64],
) -> Result<String, String> {
    if options.len() != 11 {
        return Err(format!(
            "invalid contour options length: expected 11, got {}",
            options.len()
        ));
    }
    let nodata = if options[4].is_finite() {
        Some(options[4] as f32)
    } else {
        None
    };
    let crs_epsg = options[5] as u32;
    let max_web_cells = options[10].max(0.0) as u64;
    canopi_library::engines::whole_grid::admit_whole_grid(
        width,
        height,
        canopi_library::engines::whole_grid::WholeGridBudget::web(max_web_cells),
    )
    .map_err(|e| e.to_string())?;
    let lines = canopi_library::engines::contours::generate_contours(
        elevations,
        canopi_library::engines::contours::ContourGridMeta {
            width,
            height,
            origin_x: options[0],
            origin_y: options[1],
            cell_x_m: options[2],
            cell_y_m: options[3],
            nodata,
        },
        canopi_library::engines::contours::ContourParams {
            interval_m: options[6],
            base_m: options[7],
            smooth: options[8].max(0.0) as usize,
            tolerance_deg: options[9],
        },
        || false,
    )
    .map_err(|e| e.to_string())?
    .unwrap_or_default();
    let project: fn(f64, f64) -> [f64; 2] = match crs_epsg {
        3857 => canopi_library::crs::web_mercator_to_lonlat,
        4326 => |x, y| [x, y],
        other => {
            return Err(format!(
                "unsupported WASM contour CRS EPSG:{other} (expected 3857 or 4326)"
            ));
        }
    };
    let bytes =
        canopi_library::vector_geojson::canonicalise_contours_geojson(&lines, project, None)
            .map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

/// Run bounded whole-grid Water Flow (`canopi-5ys2.1.1`) and return canonicalised WGS84 streams GeoJSON.
///
/// `options` is a 10-element slice `[origin_x, origin_y, cell_x, cell_y, nodata_or_nan,
/// crs_epsg, conditioning_mode (0=breach, 1=fill), max_dist, stream_area_m2, max_web_cells]`.
/// Refuses grids exceeding `max_web_cells` (`over_web_limit{limit}`, ADR 0030) with zero silent downsampling.
#[wasm_bindgen]
pub fn water_flow_whole_grid(
    elevations: &[f32],
    width: usize,
    height: usize,
    options: &[f64],
) -> Result<String, String> {
    if options.len() != 10 {
        return Err(format!(
            "invalid water_flow options length: expected 10, got {}",
            options.len()
        ));
    }
    let nodata = if options[4].is_finite() {
        Some(options[4] as f32)
    } else {
        None
    };
    let crs_epsg = options[5] as u32;
    let conditioning = if options[6] as u32 == 1 {
        canopi_library::engines::hydrology::ConditioningMethod::FillDepressions { fix_flats: true }
    } else {
        canopi_library::engines::hydrology::ConditioningMethod::BreachLeastCost {
            max_dist: options[7].max(0.0) as usize,
            fill_deps: true,
        }
    };
    let max_web_cells = options[9].max(0.0) as u64;
    let result = canopi_library::engines::hydrology::run_water_flow(
        elevations,
        canopi_library::engines::hydrology::HydrologyGridMeta {
            width,
            height,
            origin_x: options[0],
            origin_y: options[1],
            cell_x_m: options[2],
            cell_y_m: options[3],
            nodata,
        },
        canopi_library::engines::hydrology::WaterFlowParams {
            conditioning,
            stream_area_m2: options[8],
            outputs: canopi_library::engines::hydrology::WaterFlowOutputs::default(),
        },
        canopi_library::engines::whole_grid::WholeGridBudget::web(max_web_cells),
        || false,
    )
    .map_err(|e| e.to_string())?
    .unwrap_or(canopi_library::engines::hydrology::WaterFlowResult {
        executed_tools: Vec::new(),
        upslope_area_m2: None,
        streams: Some(Vec::new()),
        wetness_index: None,
        ponding_depth_m: None,
    });
    let project = project_fn_for_epsg(crs_epsg)?;
    let streams = result.streams.unwrap_or_default();
    let bytes =
        canopi_library::vector_geojson::canonicalise_streams_geojson(&streams, project, None)
            .map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

/// Run bounded whole-grid Catchments (`canopi-5ys2.1.2`) and return canonicalised WGS84 watershed polygons GeoJSON.
///
/// `options` is a 10-element slice `[origin_x, origin_y, cell_x, cell_y, nodata_or_nan,
/// crs_epsg, conditioning_mode (0=breach, 1=fill), max_dist, snap_m, max_web_cells]`.
/// `outlets_xy` is a flat `[x0, y0, x1, y1, ...]` slice of `1..=16` outlet coordinates in grid CRS.
#[wasm_bindgen]
pub fn catchments_whole_grid(
    elevations: &[f32],
    width: usize,
    height: usize,
    options: &[f64],
    outlets_xy: &[f64],
) -> Result<String, String> {
    if options.len() != 10 {
        return Err(format!(
            "invalid catchments options length: expected 10, got {}",
            options.len()
        ));
    }
    if outlets_xy.is_empty() || !outlets_xy.len().is_multiple_of(2) {
        return Err(format!(
            "invalid outlets_xy length: expected non-empty even count, got {}",
            outlets_xy.len()
        ));
    }
    let nodata = if options[4].is_finite() {
        Some(options[4] as f32)
    } else {
        None
    };
    let crs_epsg = options[5] as u32;
    let conditioning = if options[6] as u32 == 1 {
        canopi_library::engines::hydrology::ConditioningMethod::FillDepressions { fix_flats: true }
    } else {
        canopi_library::engines::hydrology::ConditioningMethod::BreachLeastCost {
            max_dist: options[7].max(0.0) as usize,
            fill_deps: true,
        }
    };
    let max_web_cells = options[9].max(0.0) as u64;
    let outlets: Vec<canopi_library::engines::catchments::PourPoint> = outlets_xy
        .chunks_exact(2)
        .enumerate()
        .map(|(i, pair)| canopi_library::engines::catchments::PourPoint {
            outlet: format!("outlet-{}", i + 1),
            x: pair[0],
            y: pair[1],
        })
        .collect();
    let result = canopi_library::engines::catchments::run_catchments(
        elevations,
        canopi_library::engines::hydrology::HydrologyGridMeta {
            width,
            height,
            origin_x: options[0],
            origin_y: options[1],
            cell_x_m: options[2],
            cell_y_m: options[3],
            nodata,
        },
        canopi_library::engines::catchments::CatchmentsParams {
            conditioning,
            snap_m: options[8],
            outlets,
        },
        canopi_library::engines::whole_grid::WholeGridBudget::web(max_web_cells),
        || false,
    )
    .map_err(|e| e.to_string())?;
    let project = project_fn_for_epsg(crs_epsg)?;
    let watersheds = result.map(|r| r.watersheds).unwrap_or_default();
    let bytes =
        canopi_library::vector_geojson::canonicalise_watersheds_geojson(&watersheds, project, None)
            .map_err(|e| e.to_string())?;
    String::from_utf8(bytes).map_err(|e| e.to_string())
}

type ProjectFn = fn(f64, f64) -> [f64; 2];

fn project_fn_for_epsg(crs_epsg: u32) -> Result<ProjectFn, String> {
    match crs_epsg {
        3857 => Ok(canopi_library::crs::web_mercator_to_lonlat),
        4326 => Ok(|x, y| [x, y]),
        other => Err(format!(
            "unsupported WASM CRS EPSG:{other} (expected 3857 or 4326)"
        )),
    }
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

    #[test]
    fn contours_whole_grid_emits_wgs84_geojson_and_enforces_web_limit() {
        let mut dem = vec![0.0_f32; 25];
        for r in 0..5 {
            for c in 0..5 {
                dem[r * 5 + c] = (c as f32) * 2.0;
            }
        }
        let json = contours_whole_grid(
            &dem,
            5,
            5,
            &[
                261_848.0,
                6_250_566.0,
                10.0,
                10.0,
                -9999.0,
                3857.0,
                2.0,
                0.0,
                1.0,
                0.0,
                100.0,
            ],
        )
        .expect("contours geojson");
        assert!(json.contains("\"FeatureCollection\""));
        assert!(json.contains("\"elevation_m\":2.0"));

        let err = contours_whole_grid(
            &dem,
            5,
            5,
            &[
                261_848.0,
                6_250_566.0,
                10.0,
                10.0,
                -9999.0,
                3857.0,
                2.0,
                0.0,
                1.0,
                0.0,
                10.0,
            ],
        )
        .expect_err("over web limit refused");
        assert!(err.contains("over_web_limit{limit=10}"));
    }

    #[test]
    fn water_flow_and_catchments_wasm_exports_emit_wgs84_geojson_and_enforce_web_limit() {
        let (w, h) = (10, 10);
        let mut dem = vec![0.0_f32; w * h];
        for r in 0..h {
            for c in 0..w {
                let dist = (c as f32 - 5.0).abs();
                dem[r * w + c] = 50.0 - r as f32 * 2.0 + dist * 3.0;
            }
        }
        let streams_json = water_flow_whole_grid(
            &dem,
            w,
            h,
            &[
                261_848.0,
                6_250_566.0,
                10.0,
                10.0,
                f64::NAN,
                3857.0,
                1.0,
                20.0,
                200.0,
                1000.0,
            ],
        )
        .expect("streams geojson");
        assert!(streams_json.contains("\"FeatureCollection\""));
        assert!(streams_json.contains("\"order\":1"));

        let ws_json = catchments_whole_grid(
            &dem,
            w,
            h,
            &[
                261_848.0,
                6_250_566.0,
                10.0,
                10.0,
                f64::NAN,
                3857.0,
                1.0,
                20.0,
                25.0,
                1000.0,
            ],
            &[261_848.0 + 50.0, 6_250_566.0 - 90.0],
        )
        .expect("catchments geojson");
        assert!(ws_json.contains("\"FeatureCollection\""));
        assert!(ws_json.contains("\"outlet\":\"outlet-1\""));
        assert!(ws_json.contains("\"area_m2\":"));

        let err = water_flow_whole_grid(
            &dem,
            w,
            h,
            &[
                261_848.0,
                6_250_566.0,
                10.0,
                10.0,
                f64::NAN,
                3857.0,
                1.0,
                20.0,
                200.0,
                50.0,
            ],
        )
        .expect_err("over web limit refused");
        assert!(err.contains("over_web_limit{limit=50}"));
    }
}
