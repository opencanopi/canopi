//! Desktop whole-grid analysis executor (`terrain.contours@1`, `hydrology.water-flow@1`,
//! `hydrology.catchment@1`; ADR 0023, `canopi-h90p.9.3`, `canopi-5ys2.1.1`, `canopi-5ys2.1.2`).
//!
//! Runs `canopi-library`'s portable whole-grid engines in process, enforces the 25M-cell
//! Desktop budget before allocating, writes chunk COGs for raster outputs (`upslope_area`,
//! `wetness`, `ponding`), publishes canonicalised WGS84 GeoJSON to
//! `assets/<sha256>/features.geojson` + stages `display-vector/<sha256>.geojson`,
//! and records full `ToolProvenance`.

use std::sync::atomic::Ordering;

use canopi_library::engines::catchments::{CatchmentsParams, PourPoint, run_catchments};
use canopi_library::engines::contours::{ContourGridMeta, ContourParams, generate_contours};
use canopi_library::engines::hydrology::{
    ConditioningMethod, HydrologyGridMeta, WaterFlowOutputs, WaterFlowParams, run_water_flow,
};
use canopi_library::engines::whole_grid::{WholeGridBudget, admit_whole_grid};
use canopi_library::vector_geojson::{
    canonicalise_contours_geojson, canonicalise_streams_geojson, canonicalise_watersheds_geojson,
};
use canopi_types::analysis_registry::AnalysisLane;
use canopi_types::library::{AnalysisParamValue, ParamValue, ToolProvenance};

use super::whole_grid_stage::{stage_display_vector, stage_whole_grid_raster};
use super::{AnalysisExecutor, ExecutorOutcome, RunContext, StagedRaster};
use crate::services::lidar::catalogue::{self, new_id};
use crate::services::lidar::rust_engine::wgs84::{projector_from_wgs84, projector_to_wgs84};
use crate::services::lidar::{collection, generation, import};

/// Whole-grid engine provenance identifier.
pub(crate) const WHOLE_GRID_ENGINE_NAME: &str = "canopi-library-whole-grid";
/// Whole-grid engine provenance version.
pub(crate) const WHOLE_GRID_ENGINE_VERSION: &str = "2.2.0";
/// Whole-grid engine provenance revision.
pub(crate) const WHOLE_GRID_ENGINE_REVISION: &str = "whitebox-portable-v1";

/// `terrain.contours@1` Desktop executor.
pub(super) struct ContoursExecutor;
pub(super) static CONTOURS: ContoursExecutor = ContoursExecutor;

/// `hydrology.water-flow@1` Desktop executor.
pub(super) struct WaterFlowExecutor;
pub(super) static WATER_FLOW: WaterFlowExecutor = WaterFlowExecutor;

/// `hydrology.catchment@1` Desktop executor.
pub(super) struct CatchmentExecutor;
pub(super) static CATCHMENT: CatchmentExecutor = CatchmentExecutor;

fn provenance(tools: Vec<&str>) -> ToolProvenance {
    ToolProvenance {
        engine: WHOLE_GRID_ENGINE_NAME.to_string(),
        version: WHOLE_GRID_ENGINE_VERSION.to_string(),
        revision: WHOLE_GRID_ENGINE_REVISION.to_string(),
        tools: tools.into_iter().map(str::to_string).collect(),
    }
}

pub(super) struct LoadedWholeGridDem {
    pub(super) elevations: Vec<f32>,
    pub(super) width: usize,
    pub(super) height: usize,
    pub(super) min_cx: i64,
    pub(super) min_cy: i64,
    pub(super) blocks: Vec<(i64, i64)>,
    pub(super) origin_x: f64,
    pub(super) origin_y: f64,
    pub(super) cell_x_m: f64,
    pub(super) cell_y_m: f64,
    pub(super) crs_ref: String,
    pub(super) crs_class: String,
    pub(super) bounds_3857: String,
    pub(super) grid: crate::services::lidar::grid::RasterGrid,
}

fn load_whole_grid_dem(context: &RunContext<'_>) -> Result<LoadedWholeGridDem, String> {
    let AnalysisLane::WholeGrid { max_cells } = context.analysis.lane else {
        return Err(format!(
            "analysis {} is not a whole-grid recipe",
            context.analysis.id
        ));
    };
    let input = context.input("dem")?;
    let head = {
        let connection = context.library.catalogue()?;
        catalogue::layer_generation(&connection, &input.item_id, &input.generation_id)?
    }
    .ok_or_else(|| {
        format!(
            "input 'dem' has no published generation for {}",
            context.analysis.id
        )
    })?;
    let manifest = import::read_generation_manifest(&head.manifest_json)?;
    let reader = collection::load_reader(context.library, &head.id, &manifest, context.cancel)?;
    let occurrences = reader.resolved().to_vec();
    let blocks = generation::occupied_chunks(&occurrences, &manifest.grid)?;
    if blocks.is_empty() {
        return Err("input 'dem' has no occupied chunks".to_string());
    }

    let min_cx = blocks.iter().map(|&(cx, _)| cx).min().unwrap_or(0);
    let max_cx = blocks.iter().map(|&(cx, _)| cx).max().unwrap_or(0);
    let min_cy = blocks.iter().map(|&(_, cy)| cy).min().unwrap_or(0);
    let max_cy = blocks.iter().map(|&(_, cy)| cy).max().unwrap_or(0);
    let side = generation::CHUNK_SIDE;
    let width = ((max_cx - min_cx + 1) * side) as usize;
    let height = ((max_cy - min_cy + 1) * side) as usize;

    // Enforce bounded whole-grid budget before allocating (zero silent downsampling).
    admit_whole_grid(width, height, WholeGridBudget::desktop())
        .and_then(|_| {
            let cells = (width as u64).saturating_mul(height as u64);
            if cells > max_cells {
                Err(canopi_library::error::LibraryFailure::OverWholeGridLimit {
                    cells,
                    limit: max_cells,
                })
            } else {
                Ok(())
            }
        })
        .map_err(|e| e.to_string())?;

    let mut elevations = vec![f32::NAN; width.saturating_mul(height)];
    let cs = side as usize;
    for &(cx, cy) in &blocks {
        let win = generation::LatticeWindow {
            x: cx * side,
            y: cy * side,
            width: side as u32,
            height: side as u32,
        };
        let resolved =
            generation::resolve_window(&occurrences, &manifest.grid, win, context.cancel)?;
        let dst_col0 = ((cx - min_cx) * side) as usize;
        let dst_row0 = ((cy - min_cy) * side) as usize;
        for r in 0..cs {
            let src_start = r * cs;
            let dst_start = (dst_row0 + r) * width + dst_col0;
            for c in 0..cs {
                if resolved.valid[src_start + c] != 0 {
                    elevations[dst_start + c] = resolved.samples[src_start + c];
                }
            }
        }
    }

    let (cell_x_m, cell_y_m) = manifest.grid.pixel_size();
    // GeoTransform [0]/[3] are top-left pixel corners; portable engines expect top-left cell centres.
    let origin_x =
        manifest.grid.geotransform[0] + (min_cx * side) as f64 * cell_x_m + 0.5 * cell_x_m;
    let origin_y =
        manifest.grid.geotransform[3] - (min_cy * side) as f64 * cell_y_m - 0.5 * cell_y_m;
    Ok(LoadedWholeGridDem {
        elevations,
        width,
        height,
        min_cx,
        min_cy,
        blocks,
        origin_x,
        origin_y,
        cell_x_m,
        cell_y_m,
        crs_ref: manifest.crs_ref,
        crs_class: head.crs_class,
        bounds_3857: head.bounds_3857,
        grid: manifest.grid,
    })
}

fn param_number(params: &[AnalysisParamValue], key: &str, default: f64) -> f64 {
    params
        .iter()
        .find(|p| p.key == key)
        .and_then(|p| match p.value {
            ParamValue::Number(v) => Some(v),
            ParamValue::Integer(v) => Some(f64::from(v)),
            _ => None,
        })
        .unwrap_or(default)
}

fn param_choice<'a>(params: &'a [AnalysisParamValue], key: &str, default: &'a str) -> &'a str {
    canopi_types::analysis_registry::choice(params, key).unwrap_or(default)
}

fn param_points(params: &[AnalysisParamValue], key: &str) -> Vec<[f64; 2]> {
    params
        .iter()
        .find(|p| p.key == key)
        .and_then(|p| match &p.value {
            ParamValue::Choice(json) => serde_json::from_str::<Vec<[f64; 2]>>(json).ok(),
            _ => None,
        })
        .unwrap_or_default()
}

fn conditioning_from_params(params: &[AnalysisParamValue], cell_x_m: f64) -> ConditioningMethod {
    let method = param_choice(params, "depressions", "breach");
    let max_breach_m = param_number(params, "max_breach_m", 50.0).max(0.0);
    if method == "fill" {
        ConditioningMethod::FillDepressions { fix_flats: true }
    } else {
        let max_dist = (max_breach_m / cell_x_m.max(1e-6)).round().max(1.0) as usize;
        ConditioningMethod::BreachLeastCost {
            max_dist,
            fill_deps: true,
        }
    }
}

impl AnalysisExecutor for ContoursExecutor {
    fn analysis_id(&self) -> &'static str {
        "terrain.contours"
    }

    fn in_process_provenance(&self) -> Option<ToolProvenance> {
        Some(provenance(vec!["contours_from_raster"]))
    }

    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let dem = load_whole_grid_dem(context)?;
        let interval_m = param_number(context.parameters, "interval", 1.0);
        let base_m = param_number(context.parameters, "base", 0.0);
        let smooth = param_number(context.parameters, "smooth", 9.0).max(0.0) as usize;
        let tolerance_deg = param_number(context.parameters, "tolerance", 10.0).max(0.0);
        let stop_flag = context.cancel;
        let Some(lines) = generate_contours(
            &dem.elevations,
            ContourGridMeta {
                width: dem.width,
                height: dem.height,
                origin_x: dem.origin_x,
                origin_y: dem.origin_y,
                cell_x_m: dem.cell_x_m,
                cell_y_m: dem.cell_y_m,
                nodata: None,
            },
            ContourParams {
                interval_m,
                base_m,
                smooth,
                tolerance_deg,
            },
            || stop_flag.load(Ordering::Relaxed),
        )
        .map_err(|e| e.to_string())?
        else {
            return Err("contours run stopped before completion".to_string());
        };

        let project = projector_to_wgs84(&dem.crs_ref)?;
        let geojson =
            canonicalise_contours_geojson(&lines, project, None).map_err(|e| e.to_string())?;
        let locks = crate::target_locks::temporary_target_locks();
        let staged = stage_display_vector(context.library.inner.paths.root(), locks, &geojson)?;

        Ok(ExecutorOutcome {
            outputs: vec![StagedRaster {
                output_key: "contours",
                generation_id: new_id("dgen"),
                grid: dem.grid,
                crs_ref: dem.crs_ref,
                crs_class: dem.crs_class,
                bounds_3857: dem.bounds_3857,
                coverage_cells: lines.len() as u64,
                value_range: None,
                vector_sha256: Some(staged.sha256),
            }],
            tool: provenance(vec!["contours_from_raster"]),
        })
    }
}

impl AnalysisExecutor for WaterFlowExecutor {
    fn analysis_id(&self) -> &'static str {
        "hydrology.water-flow"
    }

    fn in_process_provenance(&self) -> Option<ToolProvenance> {
        Some(provenance(vec![
            "breach_depressions_least_cost",
            "d8_pointer",
            "d8_flow_accum",
        ]))
    }

    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let dem = load_whole_grid_dem(context)?;
        let conditioning = conditioning_from_params(context.parameters, dem.cell_x_m);
        let stream_area_m2 = param_number(context.parameters, "stream_area_m2", 10_000.0);
        let has_output = |k: &str| context.outputs.iter().any(|o| o.key == k);
        let stop_flag = context.cancel;
        let Some(res) = run_water_flow(
            &dem.elevations,
            HydrologyGridMeta {
                width: dem.width,
                height: dem.height,
                origin_x: dem.origin_x,
                origin_y: dem.origin_y,
                cell_x_m: dem.cell_x_m,
                cell_y_m: dem.cell_y_m,
                nodata: None,
            },
            WaterFlowParams {
                conditioning,
                stream_area_m2,
                outputs: WaterFlowOutputs {
                    upslope_area: has_output("upslope_area"),
                    streams: has_output("streams"),
                    wetness_index: has_output("wetness"),
                    ponding_depth: has_output("ponding"),
                },
            },
            WholeGridBudget::desktop(),
            || stop_flag.load(Ordering::Relaxed),
        )
        .map_err(|e| e.to_string())?
        else {
            return Err("water-flow run stopped before completion".to_string());
        };

        let mut outputs = Vec::new();
        if let Some(ref ca) = res.upslope_area_m2 {
            outputs.push(stage_whole_grid_raster(context, &dem, "upslope_area", ca)?);
        }
        if let Some(ref twi) = res.wetness_index {
            outputs.push(stage_whole_grid_raster(context, &dem, "wetness", twi)?);
        }
        if let Some(ref depth) = res.ponding_depth_m {
            outputs.push(stage_whole_grid_raster(context, &dem, "ponding", depth)?);
        }
        if let Some(ref streams) = res.streams {
            let project = projector_to_wgs84(&dem.crs_ref)?;
            let geojson =
                canonicalise_streams_geojson(streams, project, None).map_err(|e| e.to_string())?;
            let locks = crate::target_locks::temporary_target_locks();
            let staged = stage_display_vector(context.library.inner.paths.root(), locks, &geojson)?;
            outputs.push(StagedRaster {
                output_key: "streams",
                generation_id: new_id("dgen"),
                grid: dem.grid.clone(),
                crs_ref: dem.crs_ref.clone(),
                crs_class: dem.crs_class.clone(),
                bounds_3857: dem.bounds_3857.clone(),
                coverage_cells: streams.len() as u64,
                value_range: None,
                vector_sha256: Some(staged.sha256),
            });
        }

        Ok(ExecutorOutcome {
            outputs,
            tool: provenance(res.executed_tools),
        })
    }
}

impl AnalysisExecutor for CatchmentExecutor {
    fn analysis_id(&self) -> &'static str {
        "hydrology.catchment"
    }

    fn in_process_provenance(&self) -> Option<ToolProvenance> {
        Some(provenance(vec![
            "breach_depressions_least_cost",
            "d8_pointer",
            "d8_flow_accum",
            "snap_pour_points",
            "watershed",
            "raster_to_vector_polygons",
        ]))
    }

    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let dem = load_whole_grid_dem(context)?;
        let conditioning = conditioning_from_params(context.parameters, dem.cell_x_m);
        let snap_m = param_number(context.parameters, "snap_m", 5.0);
        let from_wgs84 = projector_from_wgs84(&dem.crs_ref)?;
        let raw_outlets = param_points(context.parameters, "outlets");
        let outlets: Vec<PourPoint> = raw_outlets
            .into_iter()
            .enumerate()
            .map(|(i, [lon, lat])| {
                let [x, y] = from_wgs84(lon, lat);
                PourPoint {
                    outlet: format!("outlet-{}", i + 1),
                    x,
                    y,
                }
            })
            .collect();
        let stop_flag = context.cancel;
        let Some(res) = run_catchments(
            &dem.elevations,
            HydrologyGridMeta {
                width: dem.width,
                height: dem.height,
                origin_x: dem.origin_x,
                origin_y: dem.origin_y,
                cell_x_m: dem.cell_x_m,
                cell_y_m: dem.cell_y_m,
                nodata: None,
            },
            CatchmentsParams {
                conditioning,
                snap_m,
                outlets,
            },
            WholeGridBudget::desktop(),
            || stop_flag.load(Ordering::Relaxed),
        )
        .map_err(|e| e.to_string())?
        else {
            return Err("catchment run stopped before completion".to_string());
        };

        let project = projector_to_wgs84(&dem.crs_ref)?;
        let geojson = canonicalise_watersheds_geojson(&res.watersheds, project, None)
            .map_err(|e| e.to_string())?;
        let locks = crate::target_locks::temporary_target_locks();
        let staged = stage_display_vector(context.library.inner.paths.root(), locks, &geojson)?;

        Ok(ExecutorOutcome {
            outputs: vec![StagedRaster {
                output_key: "catchments",
                generation_id: new_id("dgen"),
                grid: dem.grid,
                crs_ref: dem.crs_ref,
                crs_class: dem.crs_class,
                bounds_3857: dem.bounds_3857,
                coverage_cells: res.watersheds.len() as u64,
                value_range: None,
                vector_sha256: Some(staged.sha256),
            }],
            tool: provenance(res.executed_tools),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stage_display_vector_publishes_asset_and_display_copy() {
        let scratch = crate::test_scratch::TestScratch::new("stage-display-vector");
        let locks = crate::target_locks::temporary_target_locks();
        let geojson = br#"{"type":"FeatureCollection","features":[]}"#;
        let staged = stage_display_vector(scratch.path(), locks, geojson).expect("staged");
        assert_eq!(staged.byte_len, geojson.len() as u64);
        assert!(scratch.path().join(&staged.asset_rel_path).is_file());
        assert!(staged.display_path.is_file());
        assert_eq!(
            std::fs::read(&staged.display_path).expect("read display"),
            geojson
        );
    }

    #[test]
    fn epsg_2154_projector_maps_lambert93_coords_to_france_wgs84() {
        let project = projector_to_wgs84("EPSG:2154").expect("EPSG:2154 projector");
        // Paris Notre-Dame in Lambert-93 (~652469, 6862035) -> (~2.35°E, 48.85°N)
        let [lon, lat] = project(652_469.0, 6_862_035.0);
        assert!((lon - 2.35).abs() < 0.05, "lon={lon}");
        assert!((lat - 48.85).abs() < 0.05, "lat={lat}");
    }

    #[test]
    fn whole_grid_param_parsers_match_registry_keys_and_types() {
        let params = vec![
            AnalysisParamValue {
                key: "smooth".to_string(),
                value: ParamValue::Integer(5),
            },
            AnalysisParamValue {
                key: "depressions".to_string(),
                value: ParamValue::Choice("fill".to_string()),
            },
            AnalysisParamValue {
                key: "max_breach_m".to_string(),
                value: ParamValue::Number(20.0),
            },
        ];
        assert_eq!(param_number(&params, "smooth", 9.0), 5.0);
        assert_eq!(
            conditioning_from_params(&params, 2.0),
            ConditioningMethod::FillDepressions { fix_flats: true }
        );
        assert_eq!(
            conditioning_from_params(&params[2..], 2.0),
            ConditioningMethod::BreachLeastCost {
                max_dist: 10,
                fill_deps: true,
            }
        );
        assert_eq!(CONTOURS.analysis_id(), "terrain.contours");
        assert_eq!(WATER_FLOW.analysis_id(), "hydrology.water-flow");
        assert_eq!(CATCHMENT.analysis_id(), "hydrology.catchment");
    }
}
