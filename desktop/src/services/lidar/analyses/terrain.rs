//! Terrain analyses.

use super::windowed::{self, WindowedTool};
use super::{AnalysisExecutor, ExecutorOutcome, RunContext};

/// `terrain.slope@1`: projected slope using Florinsky's 5×5 stencil (two-cell
/// halo) in degrees or percent, computed on the in-process windowed engine
/// (`canopi-yw3op`). Missing neighbours substitute the valid centre, so quality
/// is 1 only where the whole 5×5 input was valid.
pub(super) struct Slope;

pub(super) static SLOPE: Slope = Slope;

fn run_slope_degrees(dem: &[f32], w: usize, h: usize, cell_x: f64, cell_y: f64) -> Vec<f32> {
    canopi_library::engines::terrain::slope_window(
        dem,
        w,
        h,
        cell_x,
        cell_y,
        canopi_library::engines::terrain::SlopeUnit::Degrees,
    )
}

fn run_slope_percent(dem: &[f32], w: usize, h: usize, cell_x: f64, cell_y: f64) -> Vec<f32> {
    canopi_library::engines::terrain::slope_window(
        dem,
        w,
        h,
        cell_x,
        cell_y,
        canopi_library::engines::terrain::SlopeUnit::Percent,
    )
}

impl AnalysisExecutor for Slope {
    fn analysis_id(&self) -> &'static str {
        "terrain.slope"
    }

    fn in_process_provenance(&self) -> Option<canopi_types::library::ToolProvenance> {
        Some(in_process_provenance("slope"))
    }

    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let unit = canopi_types::analysis_registry::choice(context.parameters, "unit")
            .ok_or_else(|| "slope needs a unit".to_string())?;
        let kernel = match unit {
            "degrees" => run_slope_degrees,
            "percent" => run_slope_percent,
            other => return Err(format!("unsupported slope unit '{other}'")),
        };
        let output = context.output("slope")?;
        let tool = WindowedTool {
            tool: "slope",
            stencil_quality: true,
            kernel,
        };
        let staged = windowed::run(context, "dem", output, &tool)?;
        Ok(ExecutorOutcome {
            outputs: vec![staged],
            tool: in_process_provenance(tool.tool),
        })
    }
}

fn in_process_provenance(tool: &str) -> canopi_types::library::ToolProvenance {
    canopi_types::library::ToolProvenance {
        engine: "canopi-library-terrain".to_string(),
        version: canopi_library::engines::terrain::TERRAIN_KERNEL_VERSION.to_string(),
        revision: canopi_library::engines::terrain::TERRAIN_KERNEL_REVISION.to_string(),
        tools: vec![tool.to_string()],
    }
}

/// Runs `aspect_window` in process, mapping flat cells (`ASPECT_FLAT_SENTINEL`)
/// to `NaN` (NoData) so flat ground never renders as a compass direction or
/// skews region aggregates.
fn run_aspect_kernel(dem: &[f32], w: usize, h: usize, cell_x: f64, cell_y: f64) -> Vec<f32> {
    canopi_library::engines::terrain::aspect_window(dem, w, h, cell_x, cell_y)
        .into_iter()
        .map(|v| {
            if v == canopi_library::engines::terrain::ASPECT_FLAT_SENTINEL {
                f32::NAN
            } else {
                v
            }
        })
        .collect()
}

/// Runs `frost_pockets_window` in process over a 1–2 cell local neighbourhood
/// (`round(2.0 / cell_size)` clamped to `1..=2`, matching the recipe's halo 2;
/// detects local hollows at the DEM's cell scale).
fn run_frost_pockets_kernel(dem: &[f32], w: usize, h: usize, cell_x: f64, cell_y: f64) -> Vec<f32> {
    let cell = cell_x.max(cell_y).max(0.1);
    let radius = (2.0 / cell).round().clamp(1.0, 2.0) as usize;
    canopi_library::engines::terrain::frost_pockets_window(dem, w, h, radius)
}

/// `terrain.aspect@1`: clockwise compass direction of steepest descent (`0–360°`,
/// flat cells NoData), computed on the in-process windowed engine (`2.1-M44`).
pub(super) struct Aspect;

pub(super) static ASPECT: Aspect = Aspect;

impl AnalysisExecutor for Aspect {
    fn analysis_id(&self) -> &'static str {
        "terrain.aspect"
    }

    fn in_process_provenance(&self) -> Option<canopi_types::library::ToolProvenance> {
        Some(in_process_provenance("aspect"))
    }

    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let output = context.output("aspect")?;
        let tool = WindowedTool {
            tool: "aspect",
            stencil_quality: true,
            kernel: run_aspect_kernel,
        };
        let staged = windowed::run(context, "dem", output, &tool)?;
        Ok(ExecutorOutcome {
            outputs: vec![staged],
            tool: in_process_provenance(tool.tool),
        })
    }
}

/// `terrain.frost-pockets@1`: local depression depth indicating cold-air pooling
/// (`>= 0 m`), computed on the in-process windowed engine (halo 2; `2.1-M44`).
pub(super) struct FrostPockets;

pub(super) static FROST_POCKETS: FrostPockets = FrostPockets;

impl AnalysisExecutor for FrostPockets {
    fn analysis_id(&self) -> &'static str {
        "terrain.frost-pockets"
    }

    fn in_process_provenance(&self) -> Option<canopi_types::library::ToolProvenance> {
        Some(in_process_provenance("frost-pockets"))
    }

    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let output = context.output("pockets")?;
        let tool = WindowedTool {
            tool: "frost-pockets",
            stencil_quality: true,
            kernel: run_frost_pockets_kernel,
        };
        let staged = windowed::run(context, "dem", output, &tool)?;
        Ok(ExecutorOutcome {
            outputs: vec![staged],
            tool: in_process_provenance(tool.tool),
        })
    }
}

/// Loads the pinned `dem` input into a bounded whole-grid buffer (enforcing Desktop 25M limit).
fn load_whole_grid_dem(context: &RunContext<'_>) -> Result<windowed::LoadedWholeGridDem, String> {
    let canopi_types::analysis_registry::AnalysisLane::WholeGrid { max_cells } =
        context.analysis.lane
    else {
        return Err(format!(
            "analysis {} is not a whole-grid recipe",
            context.analysis.id
        ));
    };
    let input = context.input("dem")?;
    let head = {
        let connection = context.library.catalogue()?;
        crate::services::lidar::catalogue::layer_generation(
            &connection,
            &input.item_id,
            &input.generation_id,
        )?
    }
    .ok_or_else(|| {
        format!(
            "input 'dem' has no published generation for {}",
            context.analysis.id
        )
    })?;
    let manifest = crate::services::lidar::import::read_generation_manifest(&head.manifest_json)?;
    let reader = crate::services::lidar::collection::load_reader(
        context.library,
        &head.id,
        &manifest,
        context.cancel,
    )?;
    let occurrences = reader.resolved().to_vec();
    let blocks = crate::services::lidar::generation::occupied_chunks(&occurrences, &manifest.grid)?;
    if blocks.is_empty() {
        return Err("input 'dem' has no occupied chunks".to_string());
    }
    let min_cx = blocks.iter().map(|&(cx, _)| cx).min().unwrap_or(0);
    let max_cx = blocks.iter().map(|&(cx, _)| cx).max().unwrap_or(0);
    let min_cy = blocks.iter().map(|&(_, cy)| cy).min().unwrap_or(0);
    let max_cy = blocks.iter().map(|&(_, cy)| cy).max().unwrap_or(0);
    let side = crate::services::lidar::generation::CHUNK_SIDE;
    let width = ((max_cx - min_cx + 1) * side) as usize;
    let height = ((max_cy - min_cy + 1) * side) as usize;
    canopi_library::engines::whole_grid::admit_whole_grid(
        width,
        height,
        canopi_library::engines::whole_grid::WholeGridBudget::desktop(),
    )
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
        let win = crate::services::lidar::generation::LatticeWindow {
            x: cx * side,
            y: cy * side,
            width: side as u32,
            height: side as u32,
        };
        let resolved = crate::services::lidar::generation::resolve_window(
            &occurrences,
            &manifest.grid,
            win,
            context.cancel,
        )?;
        let dst_col0 = ((cx - min_cx) * side) as usize;
        let dst_row0 = ((cy - min_cy) * side) as usize;
        for r in 0..cs {
            let (src_start, dst_start) = (r * cs, (dst_row0 + r) * width + dst_col0);
            for c in 0..cs {
                if resolved.valid[src_start + c] != 0 {
                    elevations[dst_start + c] = resolved.samples[src_start + c];
                }
            }
        }
    }
    let (cell_x_m, cell_y_m) = manifest.grid.pixel_size();
    let origin_x =
        manifest.grid.geotransform[0] + (min_cx * side) as f64 * cell_x_m + 0.5 * cell_x_m;
    let origin_y =
        manifest.grid.geotransform[3] - (min_cy * side) as f64 * cell_y_m - 0.5 * cell_y_m;
    Ok(windowed::LoadedWholeGridDem {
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

pub(super) struct ContoursExecutor;
pub(super) static CONTOURS: ContoursExecutor = ContoursExecutor;
pub(super) struct WaterFlowExecutor;
pub(super) static WATER_FLOW: WaterFlowExecutor = WaterFlowExecutor;
pub(super) struct CatchmentExecutor;
pub(super) static CATCHMENT: CatchmentExecutor = CatchmentExecutor;

impl AnalysisExecutor for ContoursExecutor {
    fn analysis_id(&self) -> &'static str {
        "terrain.contours"
    }
    fn in_process_provenance(&self) -> Option<canopi_types::library::ToolProvenance> {
        Some(super::whole_grid_stage::whole_grid_provenance(vec![
            "contours_from_raster",
        ]))
    }
    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let dem = load_whole_grid_dem(context)?;
        let stop_flag = context.cancel;
        let Some(lines) = canopi_library::engines::contours::generate_contours(
            &dem.elevations,
            canopi_library::engines::contours::ContourGridMeta {
                width: dem.width,
                height: dem.height,
                origin_x: dem.origin_x,
                origin_y: dem.origin_y,
                cell_x_m: dem.cell_x_m,
                cell_y_m: dem.cell_y_m,
                nodata: None,
            },
            canopi_library::engines::contours::ContourParams {
                interval_m: super::whole_grid_stage::wg_param_number(
                    context.parameters,
                    "interval",
                    1.0,
                ),
                base_m: super::whole_grid_stage::wg_param_number(context.parameters, "base", 0.0),
                smooth: super::whole_grid_stage::wg_param_number(context.parameters, "smooth", 9.0)
                    .max(0.0) as usize,
                tolerance_deg: super::whole_grid_stage::wg_param_number(
                    context.parameters,
                    "tolerance",
                    10.0,
                )
                .max(0.0),
            },
            || stop_flag.load(std::sync::atomic::Ordering::Relaxed),
        )
        .map_err(|e| e.to_string())?
        else {
            return Err("contours run stopped before completion".to_string());
        };
        let project = crate::services::lidar::rust_engine::wgs84::projector_to_wgs84(&dem.crs_ref)?;
        let geojson =
            canopi_library::vector_geojson::canonicalise_contours_geojson(&lines, project, None)
                .map_err(|e| e.to_string())?;
        let locks = crate::target_locks::temporary_target_locks();
        let staged = super::whole_grid_stage::stage_display_vector(
            context.library.inner.paths.root(),
            locks,
            &geojson,
        )?;
        Ok(ExecutorOutcome {
            outputs: vec![super::StagedRaster {
                output_key: "contours",
                generation_id: crate::services::lidar::catalogue::new_id("dgen"),
                grid: dem.grid,
                crs_ref: dem.crs_ref,
                crs_class: dem.crs_class,
                bounds_3857: dem.bounds_3857,
                coverage_cells: lines.len() as u64,
                value_range: None,
                vector_sha256: Some(staged.sha256),
            }],
            tool: super::whole_grid_stage::whole_grid_provenance(vec!["contours_from_raster"]),
        })
    }
}

impl AnalysisExecutor for WaterFlowExecutor {
    fn analysis_id(&self) -> &'static str {
        "hydrology.water-flow"
    }
    fn in_process_provenance(&self) -> Option<canopi_types::library::ToolProvenance> {
        Some(super::whole_grid_stage::whole_grid_provenance(vec![
            "breach_depressions_least_cost",
            "d8_pointer",
            "d8_flow_accum",
        ]))
    }
    fn run(&self, context: &RunContext<'_>) -> Result<ExecutorOutcome, String> {
        let dem = load_whole_grid_dem(context)?;
        let has_output = |k: &str| context.outputs.iter().any(|o| o.key == k);
        let stop_flag = context.cancel;
        let Some(res) = canopi_library::engines::hydrology::run_water_flow(
            &dem.elevations,
            canopi_library::engines::hydrology::HydrologyGridMeta {
                width: dem.width,
                height: dem.height,
                origin_x: dem.origin_x,
                origin_y: dem.origin_y,
                cell_x_m: dem.cell_x_m,
                cell_y_m: dem.cell_y_m,
                nodata: None,
            },
            canopi_library::engines::hydrology::WaterFlowParams {
                conditioning: super::whole_grid_stage::wg_conditioning(
                    context.parameters,
                    dem.cell_x_m,
                ),
                stream_area_m2: super::whole_grid_stage::wg_param_number(
                    context.parameters,
                    "stream_area_m2",
                    10_000.0,
                ),
                outputs: canopi_library::engines::hydrology::WaterFlowOutputs {
                    upslope_area: has_output("upslope_area"),
                    streams: has_output("streams"),
                    wetness_index: has_output("wetness"),
                    ponding_depth: has_output("ponding"),
                },
            },
            canopi_library::engines::whole_grid::WholeGridBudget::desktop(),
            || stop_flag.load(std::sync::atomic::Ordering::Relaxed),
        )
        .map_err(|e| e.to_string())?
        else {
            return Err("water-flow run stopped before completion".to_string());
        };
        let mut outputs = Vec::new();
        if let Some(ref ca) = res.upslope_area_m2 {
            outputs.push(windowed::stage_whole_grid_raster(
                context,
                &dem,
                "upslope_area",
                ca,
            )?);
        }
        if let Some(ref twi) = res.wetness_index {
            outputs.push(windowed::stage_whole_grid_raster(
                context, &dem, "wetness", twi,
            )?);
        }
        if let Some(ref depth) = res.ponding_depth_m {
            outputs.push(windowed::stage_whole_grid_raster(
                context, &dem, "ponding", depth,
            )?);
        }
        if let Some(ref streams) = res.streams {
            let project =
                crate::services::lidar::rust_engine::wgs84::projector_to_wgs84(&dem.crs_ref)?;
            let geojson = canopi_library::vector_geojson::canonicalise_streams_geojson(
                streams, project, None,
            )
            .map_err(|e| e.to_string())?;
            let locks = crate::target_locks::temporary_target_locks();
            let staged = super::whole_grid_stage::stage_display_vector(
                context.library.inner.paths.root(),
                locks,
                &geojson,
            )?;
            outputs.push(super::StagedRaster {
                output_key: "streams",
                generation_id: crate::services::lidar::catalogue::new_id("dgen"),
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
            tool: super::whole_grid_stage::whole_grid_provenance(res.executed_tools),
        })
    }
}

impl AnalysisExecutor for CatchmentExecutor {
    fn analysis_id(&self) -> &'static str {
        "hydrology.catchment"
    }
    fn in_process_provenance(&self) -> Option<canopi_types::library::ToolProvenance> {
        Some(super::whole_grid_stage::whole_grid_provenance(vec![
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
        let from_wgs84 =
            crate::services::lidar::rust_engine::wgs84::projector_from_wgs84(&dem.crs_ref)?;
        let raw_outlets: Vec<[f64; 2]> = context
            .parameters
            .iter()
            .find(|p| p.key == "outlets")
            .and_then(|p| match &p.value {
                canopi_types::library::ParamValue::Choice(json) => serde_json::from_str(json).ok(),
                _ => None,
            })
            .unwrap_or_default();
        let outlets = raw_outlets
            .into_iter()
            .enumerate()
            .map(|(i, [lon, lat])| {
                let [x, y] = from_wgs84(lon, lat);
                canopi_library::engines::catchments::PourPoint {
                    outlet: format!("outlet-{}", i + 1),
                    x,
                    y,
                }
            })
            .collect();
        let stop_flag = context.cancel;
        let Some(res) = canopi_library::engines::catchments::run_catchments(
            &dem.elevations,
            canopi_library::engines::hydrology::HydrologyGridMeta {
                width: dem.width,
                height: dem.height,
                origin_x: dem.origin_x,
                origin_y: dem.origin_y,
                cell_x_m: dem.cell_x_m,
                cell_y_m: dem.cell_y_m,
                nodata: None,
            },
            canopi_library::engines::catchments::CatchmentsParams {
                conditioning: super::whole_grid_stage::wg_conditioning(
                    context.parameters,
                    dem.cell_x_m,
                ),
                snap_m: super::whole_grid_stage::wg_param_number(context.parameters, "snap_m", 5.0),
                outlets,
            },
            canopi_library::engines::whole_grid::WholeGridBudget::desktop(),
            || stop_flag.load(std::sync::atomic::Ordering::Relaxed),
        )
        .map_err(|e| e.to_string())?
        else {
            return Err("catchment run stopped before completion".to_string());
        };
        let project = crate::services::lidar::rust_engine::wgs84::projector_to_wgs84(&dem.crs_ref)?;
        let geojson = canopi_library::vector_geojson::canonicalise_watersheds_geojson(
            &res.watersheds,
            project,
            None,
        )
        .map_err(|e| e.to_string())?;
        let locks = crate::target_locks::temporary_target_locks();
        let staged = super::whole_grid_stage::stage_display_vector(
            context.library.inner.paths.root(),
            locks,
            &geojson,
        )?;
        Ok(ExecutorOutcome {
            outputs: vec![super::StagedRaster {
                output_key: "catchments",
                generation_id: crate::services::lidar::catalogue::new_id("dgen"),
                grid: dem.grid,
                crs_ref: dem.crs_ref,
                crs_class: dem.crs_class,
                bounds_3857: dem.bounds_3857,
                coverage_cells: res.watersheds.len() as u64,
                value_range: None,
                vector_sha256: Some(staged.sha256),
            }],
            tool: super::whole_grid_stage::whole_grid_provenance(res.executed_tools),
        })
    }
}

#[cfg(test)]
mod tests {
    use super::{run_aspect_kernel, run_frost_pockets_kernel};
    use canopi_library::engines::terrain::run_chunked_rows;

    #[test]
    fn aspect_golden_and_chunk_seam_and_flat_nodata() {
        let (w, h) = (7usize, 9usize);
        // Flat plane: interior cells must emit NaN (NoData), never -1.0.
        let flat = vec![42.0f32; w * h];
        let flat_out = run_aspect_kernel(&flat, w, h, 1.0, 1.0);
        assert!(flat_out[3 * w + 3].is_nan());

        // East-sloping plane z = -x: steepest descent faces east (90°).
        let mut east = vec![0.0f32; w * h];
        for y in 0..h {
            for x in 0..w {
                east[y * w + x] = -(x as f32);
            }
        }
        let whole = run_aspect_kernel(&east, w, h, 1.0, 1.0);
        assert!((whole[4 * w + 3] - 90.0).abs() < 1e-3);
        let chunked = run_chunked_rows(&east, w, h, 3, 2, |s, cw, ch| {
            run_aspect_kernel(s, cw, ch, 1.0, 1.0)
        });
        assert!((whole[4 * w + 3] - chunked[4 * w + 3]).abs() < 1e-6);
    }

    #[test]
    fn frost_pockets_golden_and_chunk_seam() {
        let (w, h) = (9usize, 11usize);
        let mut bowl = vec![10.0f32; w * h];
        bowl[5 * w + 4] = 4.0; // 6 m depression below surrounding 10 m
        let whole = run_frost_pockets_kernel(&bowl, w, h, 1.0, 1.0);
        assert!((whole[5 * w + 4] - 6.0).abs() < 1e-3);
        let chunked = run_chunked_rows(&bowl, w, h, 4, 2, |s, cw, ch| {
            run_frost_pockets_kernel(s, cw, ch, 1.0, 1.0)
        });
        assert!((whole[5 * w + 4] - chunked[5 * w + 4]).abs() < 1e-6);
    }
}
