//! Durable vector GeoJSON staging for Desktop whole-grid analyses (zero `services::lidar` imports).

use std::path::{Path, PathBuf};

use canopi_library::vector_geojson::publish_vector_geojson_asset;
use canopi_support::durable::{
    OsDurableFs, Precondition, PublishSource, TargetLocks, publish_durably,
};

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

/// Enforces both the Desktop 25M-cell cap and the recipe's `max_cells` before allocating.
pub(super) fn admit_whole_grid_dims(
    width: usize,
    height: usize,
    max_cells: u64,
) -> Result<(), String> {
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
    .map_err(|e| e.to_string())
}

pub(super) fn whole_grid_provenance(tools: Vec<&str>) -> canopi_types::library::ToolProvenance {
    canopi_types::library::ToolProvenance {
        engine: "canopi-library-whole-grid".to_string(),
        version: "2.2.0".to_string(),
        revision: "whitebox-portable-v1".to_string(),
        tools: tools.into_iter().map(str::to_string).collect(),
    }
}

pub(super) fn wg_param_number(
    params: &[canopi_types::library::AnalysisParamValue],
    key: &str,
    default: f64,
) -> f64 {
    params
        .iter()
        .find(|p| p.key == key)
        .and_then(|p| match p.value {
            canopi_types::library::ParamValue::Number(v) => Some(v),
            canopi_types::library::ParamValue::Integer(v) => Some(f64::from(v)),
            _ => None,
        })
        .unwrap_or(default)
}

pub(super) fn wg_conditioning(
    params: &[canopi_types::library::AnalysisParamValue],
    cell_x_m: f64,
) -> canopi_library::engines::hydrology::ConditioningMethod {
    let method = canopi_types::analysis_registry::choice(params, "depressions").unwrap_or("breach");
    let max_breach_m = wg_param_number(params, "max_breach_m", 50.0).max(0.0);
    if method == "fill" {
        canopi_library::engines::hydrology::ConditioningMethod::FillDepressions { fix_flats: true }
    } else {
        let max_dist = (max_breach_m / cell_x_m.max(1e-6)).round().max(1.0) as usize;
        canopi_library::engines::hydrology::ConditioningMethod::BreachLeastCost {
            max_dist,
            fill_deps: true,
        }
    }
}
