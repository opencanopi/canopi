//! Durable vector and raster chunk staging for Desktop whole-grid analyses.

use std::path::{Path, PathBuf};

use canopi_library::vector_geojson::publish_vector_geojson_asset;
use canopi_support::durable::{
    OsDurableFs, Precondition, PublishSource, TargetLocks, publish_durably,
};

use super::whole_grid::LoadedWholeGridDem;
use super::{RunContext, StagedRaster};
use crate::services::lidar::catalogue::{self, new_id};
use crate::services::lidar::{generation, raster_assets};

/// Result of publishing a canonicalised WGS84 GeoJSON asset and staging its display copy.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct StagedVectorAsset {
    /// Content-addressed SHA-256 digest of the canonical GeoJSON bytes.
    pub sha256: String,
    /// Relative library asset path (`assets/<sha256>/features.geojson`).
    pub asset_rel_path: String,
    /// Absolute path to the staged display copy (`display-vector/<sha256>.geojson`).
    pub display_path: PathBuf,
    /// Encoded byte length.
    pub byte_len: u64,
}

/// Publishes canonical WGS84 GeoJSON to `assets/<sha256>/features.geojson` and stages
/// a display copy under `display-vector/<sha256>.geojson` using the shared `TargetLocks`.
pub(crate) fn stage_display_vector(
    library_root: &Path,
    locks: &TargetLocks,
    geojson_bytes: &[u8],
) -> Result<StagedVectorAsset, String> {
    let sha256 = publish_vector_geojson_asset(library_root, locks, geojson_bytes)
        .map_err(|e| e.to_string())?;
    let asset_rel_path = format!("assets/{sha256}/features.geojson");
    let display_dir = library_root.join("display-vector");
    std::fs::create_dir_all(&display_dir)
        .map_err(|e| format!("failed to create display-vector directory: {e}"))?;
    let display_path = display_dir.join(format!("{sha256}.geojson"));
    let fs = OsDurableFs;
    publish_durably(
        &fs,
        locks,
        PublishSource::Bytes(geojson_bytes),
        &display_path,
        "display-vector",
        Precondition::Any,
    )
    .map_err(|e| format!("failed to stage display-vector GeoJSON: {e}"))?;
    Ok(StagedVectorAsset {
        sha256,
        asset_rel_path,
        display_path,
        byte_len: geojson_bytes.len() as u64,
    })
}

/// Writes a whole-grid raster output into chunk COGs and registers unpublished chunks.
pub(super) fn stage_whole_grid_raster(
    context: &RunContext<'_>,
    dem: &LoadedWholeGridDem,
    output_key: &'static str,
    values: &[f32],
) -> Result<StagedRaster, String> {
    let side = generation::CHUNK_SIDE;
    let cs = side as usize;
    let engine = context.library.inner.engine.as_ref();
    let paths = &context.library.inner.paths;
    let generation_id = new_id("dgen");
    let mut rows = Vec::new();
    let mut coverage_cells = 0_u64;
    let (mut min_value, mut max_value) = (f64::INFINITY, f64::NEG_INFINITY);

    for &(cx, cy) in &dem.blocks {
        let src_col0 = ((cx - dem.min_cx) * side) as usize;
        let src_row0 = ((cy - dem.min_cy) * side) as usize;
        let mut block = vec![f32::NAN; cs * cs];
        let mut valid_cells = 0_i64;
        let (mut bmin, mut bmax, mut bsum) = (f64::INFINITY, f64::NEG_INFINITY, 0.0_f64);
        for r in 0..cs {
            let src_start = (src_row0 + r) * dem.width + src_col0;
            let dst_start = r * cs;
            for c in 0..cs {
                let v = values[src_start + c];
                if v.is_finite() {
                    block[dst_start + c] = v;
                    valid_cells += 1;
                    bmin = bmin.min(f64::from(v));
                    bmax = bmax.max(f64::from(v));
                    bsum += f64::from(v);
                }
            }
        }
        if valid_cells == 0 {
            continue;
        }
        coverage_cells = coverage_cells.saturating_add(valid_cells as u64);
        min_value = min_value.min(bmin);
        max_value = max_value.max(bmax);
        let core_grid = generation::chunk_grid(&dem.grid, cx, cy);
        let stem = format!("{output_key}-{cx}-{cy}");
        let asset = raster_assets::write_cog_asset(
            engine,
            context.cancel,
            paths,
            context.scratch,
            &stem,
            &core_grid,
            &dem.crs_ref,
            Some(f32::NAN),
            &block,
        )?;
        let connection = context.library.catalogue()?;
        catalogue::insert_raster_asset(
            &connection,
            &generation::asset_row(paths, &asset, &dem.crs_ref)?,
        )?;
        rows.push(catalogue::GenerationChunkRow {
            role: generation::RESULT_ROLE.to_string(),
            chunk_x: cx,
            chunk_y: cy,
            asset_sha256: asset.sha256,
            valid_cells,
            min_value: bmin,
            max_value: bmax,
            sum_value: bsum,
        });
    }

    if !rows.is_empty() {
        let connection = context.library.catalogue()?;
        catalogue::insert_unpublished_chunks(&connection, &generation_id, &rows)?;
    }
    let value_range =
        (min_value.is_finite() && max_value.is_finite()).then_some((min_value, max_value));
    Ok(StagedRaster {
        output_key,
        generation_id,
        grid: dem.grid.clone(),
        crs_ref: dem.crs_ref.clone(),
        crs_class: dem.crs_class.clone(),
        bounds_3857: dem.bounds_3857.clone(),
        coverage_cells,
        value_range,
        vector_sha256: None,
    })
}
