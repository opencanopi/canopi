//! Pure-Rust portable hydrology engine (`canopi-5ys2.1.1`; ADR 0002, ADR 0023).
//!
//! Algorithms adapted from `opengeos/whitebox-wasm` (`wbtools_oss`: `breach_depressions_least_cost`,
//! `fill_depressions`, `d8_pointer`, `d8_flow_accum`, `extract_streams`, `strahler_stream_order`,
//! `raster_streams_to_vector`, `wetness_index`, `depth_in_sink`) for zero-dependency portability
//! across native Rust and `wasm32-unknown-unknown`.

use std::collections::VecDeque;

use crate::engines::terrain::{SlopeUnit, slope_window};
use crate::engines::whole_grid::{WholeGridBudget, admit_whole_grid};
use crate::error::LibraryFailure;

pub use crate::engines::hydrology_conditioning::{breach_depressions_least_cost, fill_depressions};
pub use crate::engines::hydrology_streams::{
    extract_streams, raster_streams_to_vector, strahler_stream_order,
};

/// Sentinel D8 pointer value for NoData cells (Whitebox Int16 convention).
pub const D8_NODATA: i16 = -32768;

/// D8 neighbour offsets `(dr, dc)` and corresponding bitmask codes (Whitebox convention:
/// `1=NE, 2=E, 4=SE, 8=S, 16=SW, 32=W, 64=NW, 128=N`).
pub const D8_OFFSETS: [(isize, isize, i16); 8] = [
    (-1, 1, 1),
    (0, 1, 2),
    (1, 1, 4),
    (1, 0, 8),
    (1, -1, 16),
    (0, -1, 32),
    (-1, -1, 64),
    (-1, 0, 128),
];

/// Grid metadata for whole-grid hydrology and catchment analyses.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct HydrologyGridMeta {
    /// Grid width in cells.
    pub width: usize,
    /// Grid height in cells.
    pub height: usize,
    /// Top-left cell-centre X coordinate in grid CRS.
    pub origin_x: f64,
    /// Top-left cell-centre Y coordinate in grid CRS.
    pub origin_y: f64,
    /// Positive cell width in metres (or grid units).
    pub cell_x_m: f64,
    /// Positive cell height in metres (or grid units).
    pub cell_y_m: f64,
    /// Optional explicit NoData sentinel value (in addition to non-finite values).
    pub nodata: Option<f32>,
}

impl HydrologyGridMeta {
    /// Returns true if `value` is valid (finite and not equal to `self.nodata`).
    #[must_use]
    pub fn is_valid(self, value: f32) -> bool {
        if !value.is_finite() {
            return false;
        }
        match self.nodata {
            Some(nd) if nd.is_finite() => (value - nd).abs() > f32::EPSILON,
            _ => true,
        }
    }

    /// Converts `(row, col)` cell centre to grid CRS `[x, y]`.
    #[must_use]
    pub fn cell_to_xy(self, row: usize, col: usize) -> [f64; 2] {
        [
            self.origin_x + col as f64 * self.cell_x_m,
            self.origin_y - row as f64 * self.cell_y_m,
        ]
    }
}

/// DEM depression conditioning method.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConditioningMethod {
    /// Least-cost depression breaching up to `max_dist` cells, optionally filling residual sinks.
    BreachLeastCost {
        /// Maximum breach search radius in cells.
        max_dist: usize,
        /// Fill depressions that could not be breached within `max_dist`.
        fill_deps: bool,
    },
    /// Priority-flood depression filling, optionally resolving flat areas.
    FillDepressions {
        /// Apply a tiny monotonic gradient across filled flats.
        fix_flats: bool,
    },
}

impl Default for ConditioningMethod {
    fn default() -> Self {
        Self::BreachLeastCost {
            max_dist: 50,
            fill_deps: true,
        }
    }
}

/// Which water-flow outputs to compute (only required upstream steps are executed).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WaterFlowOutputs {
    /// Compute upslope contributing area (`ca`, m²).
    pub upslope_area: bool,
    /// Extract Strahler-ordered stream network vector lines.
    pub streams: bool,
    /// Compute topographic wetness index (`ln(sca / tan(slope))`).
    pub wetness_index: bool,
    /// Compute depression ponding depth (`depth_in_sink`, metres).
    pub ponding_depth: bool,
}

impl Default for WaterFlowOutputs {
    fn default() -> Self {
        Self {
            upslope_area: true,
            streams: true,
            wetness_index: false,
            ponding_depth: false,
        }
    }
}

/// Parameters for `run_water_flow`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct WaterFlowParams {
    /// DEM conditioning strategy.
    pub conditioning: ConditioningMethod,
    /// Minimum upslope contributing area (m²) to initiate a stream channel.
    pub stream_area_m2: f64,
    /// Selected outputs to compute.
    pub outputs: WaterFlowOutputs,
}

impl Default for WaterFlowParams {
    fn default() -> Self {
        Self {
            conditioning: ConditioningMethod::default(),
            stream_area_m2: 10_000.0,
            outputs: WaterFlowOutputs::default(),
        }
    }
}

/// A single extracted stream reach in grid CRS coordinates with its Strahler order.
#[derive(Debug, Clone, PartialEq)]
pub struct StreamLine {
    /// Strahler stream order (`>= 1`).
    pub order: u32,
    /// Polyline vertices `[x, y]` in grid CRS coordinates.
    pub points: Vec<[f64; 2]>,
}

/// Result of `run_water_flow`.
#[derive(Debug, Clone, PartialEq)]
pub struct WaterFlowResult {
    /// Ordered list of executed tool IDs for provenance.
    pub executed_tools: Vec<&'static str>,
    /// Upslope contributing area in m² (`f32::NAN` for NoData), if requested.
    pub upslope_area_m2: Option<Vec<f32>>,
    /// Strahler-ordered stream network lines, if requested.
    pub streams: Option<Vec<StreamLine>>,
    /// Topographic wetness index (`f32::NAN` for flat/invalid/NoData), if requested.
    pub wetness_index: Option<Vec<f32>>,
    /// Ponding depth in metres (`f32::NAN` for non-sink/NoData), if requested.
    pub ponding_depth_m: Option<Vec<f32>>,
}

/// Maps a D8 pointer code back to its `(dr, dc)` offset, if valid and non-zero.
#[must_use]
pub fn d8_code_to_offset(code: i16) -> Option<(isize, isize)> {
    match code {
        1 => Some((-1, 1)),
        2 => Some((0, 1)),
        4 => Some((1, 1)),
        8 => Some((1, 0)),
        16 => Some((1, -1)),
        32 => Some((0, -1)),
        64 => Some((-1, -1)),
        128 => Some((-1, 0)),
        _ => None,
    }
}

pub(crate) fn validate_dem(dem: &[f32], meta: HydrologyGridMeta) -> Result<(), LibraryFailure> {
    let expected = meta.width.saturating_mul(meta.height);
    if dem.len() != expected {
        return Err(LibraryFailure::Io {
            reason: format!(
                "DEM length mismatch: expected {expected} ({}x{}), got {}",
                meta.width,
                meta.height,
                dem.len()
            ),
        });
    }
    if meta.cell_x_m <= 0.0 || meta.cell_y_m <= 0.0 {
        return Err(LibraryFailure::Io {
            reason: format!("invalid cell size: ({}, {})", meta.cell_x_m, meta.cell_y_m),
        });
    }
    Ok(())
}

/// Computes D8 flow direction pointer (`d8_pointer`, Int16, `D8_NODATA = -32768`, `0..=128`).
pub fn d8_pointer(
    conditioned: &[f32],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<i16>>, LibraryFailure> {
    validate_dem(conditioned, meta)?;
    let w = meta.width;
    let h = meta.height;
    let diag = (meta.cell_x_m * meta.cell_x_m + meta.cell_y_m * meta.cell_y_m).sqrt();
    let mut ptr = vec![D8_NODATA; conditioned.len()];

    for r in 0..h {
        if is_cancelled() {
            return Ok(None);
        }
        for c in 0..w {
            let idx = r * w + c;
            let z = conditioned[idx];
            if !meta.is_valid(z) {
                continue;
            }
            let mut best_slope = 0.0_f64;
            let mut best_code = 0_i16;
            for &(dr, dc, code) in &D8_OFFSETS {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if nr < 0 || nc < 0 || nr >= h as isize || nc >= w as isize {
                    continue;
                }
                let nz = conditioned[nr as usize * w + nc as usize];
                if !meta.is_valid(nz) {
                    continue;
                }
                let drop = f64::from(z) - f64::from(nz);
                if drop <= 0.0 {
                    continue;
                }
                let dist = if dr != 0 && dc != 0 {
                    diag
                } else if dr != 0 {
                    meta.cell_y_m
                } else {
                    meta.cell_x_m
                };
                let slope = drop / dist;
                if slope > best_slope {
                    best_slope = slope;
                    best_code = code;
                }
            }
            ptr[idx] = best_code;
        }
    }

    Ok(Some(ptr))
}

/// Pair of `(upslope_area_m2, specific_catchment_area)` grids returned by [`d8_flow_accum`].
pub type FlowAccumPair = (Vec<f32>, Vec<f32>);

/// Computes D8 flow accumulation (`d8_flow_accum`): returns `(ca_m2, sca)`.
pub fn d8_flow_accum(
    pointer: &[i16],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<FlowAccumPair>, LibraryFailure> {
    let n = meta.width.saturating_mul(meta.height);
    if pointer.len() != n {
        return Err(LibraryFailure::Io {
            reason: format!(
                "D8 pointer length mismatch: expected {n}, got {}",
                pointer.len()
            ),
        });
    }
    let w = meta.width;
    let h = meta.height;
    let mut in_degree = vec![0_u8; n];
    let mut downstream = vec![usize::MAX; n];

    for r in 0..h {
        if is_cancelled() {
            return Ok(None);
        }
        for c in 0..w {
            let idx = r * w + c;
            let code = pointer[idx];
            if code == D8_NODATA || code == 0 {
                continue;
            }
            if let Some((dr, dc)) = d8_code_to_offset(code) {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if nr >= 0 && nc >= 0 && nr < h as isize && nc < w as isize {
                    let nidx = nr as usize * w + nc as usize;
                    if pointer[nidx] != D8_NODATA {
                        downstream[idx] = nidx;
                        in_degree[nidx] = in_degree[nidx].saturating_add(1);
                    }
                }
            }
        }
    }

    let mut queue = VecDeque::new();
    let mut accum_cells = vec![0_u64; n];
    for idx in 0..n {
        if pointer[idx] != D8_NODATA {
            accum_cells[idx] = 1;
            if in_degree[idx] == 0 {
                queue.push_back(idx);
            }
        }
    }

    let mut processed = 0usize;
    while let Some(idx) = queue.pop_front() {
        if processed.is_multiple_of(4096) && is_cancelled() {
            return Ok(None);
        }
        processed = processed.wrapping_add(1);
        let next = downstream[idx];
        if next != usize::MAX {
            accum_cells[next] = accum_cells[next].saturating_add(accum_cells[idx]);
            in_degree[next] = in_degree[next].saturating_sub(1);
            if in_degree[next] == 0 {
                queue.push_back(next);
            }
        }
    }

    let cell_area = meta.cell_x_m * meta.cell_y_m;
    let cell_width = (meta.cell_x_m + meta.cell_y_m) * 0.5;
    let mut ca = vec![f32::NAN; n];
    let mut sca = vec![f32::NAN; n];
    for idx in 0..n {
        if pointer[idx] != D8_NODATA {
            let area = accum_cells[idx] as f64 * cell_area;
            ca[idx] = area as f32;
            sca[idx] = (area / cell_width) as f32;
        }
    }

    Ok(Some((ca, sca)))
}

/// Computes Topographic Wetness Index (`wetness_index`: `ln(sca / tan(slope))`, flat cells `NaN`).
pub fn wetness_index(
    sca: &[f32],
    conditioned: &[f32],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<f32>>, LibraryFailure> {
    if is_cancelled() {
        return Ok(None);
    }
    let slope_deg = slope_window(
        conditioned,
        meta.width,
        meta.height,
        meta.cell_x_m,
        meta.cell_y_m,
        SlopeUnit::Degrees,
    );
    let mut twi = vec![f32::NAN; sca.len()];
    for (idx, (&s, &sl)) in sca.iter().zip(slope_deg.iter()).enumerate() {
        if idx.is_multiple_of(4096) && is_cancelled() {
            return Ok(None);
        }
        if !s.is_finite() || s <= 0.0 || !sl.is_finite() || sl <= 0.0 {
            continue;
        }
        let tan_s = f64::from(sl).to_radians().tan();
        if tan_s > 0.0 {
            twi[idx] = (f64::from(s) / tan_s).ln() as f32;
        }
    }
    Ok(Some(twi))
}

/// Computes depression ponding depth in metres (`depth_in_sink`; non-sink cells `NaN`).
pub fn depth_in_sink(
    raw: &[f32],
    filled: &[f32],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<f32>>, LibraryFailure> {
    let mut depth = vec![f32::NAN; raw.len()];
    for (idx, (&r, &f)) in raw.iter().zip(filled.iter()).enumerate() {
        if idx.is_multiple_of(4096) && is_cancelled() {
            return Ok(None);
        }
        if meta.is_valid(r) && f.is_finite() {
            let d = f - r;
            if d > 1e-4 {
                depth[idx] = d;
            }
        }
    }
    Ok(Some(depth))
}

fn condition_dem(
    dem: &[f32],
    meta: HydrologyGridMeta,
    method: ConditioningMethod,
    executed_tools: &mut Vec<&'static str>,
    is_cancelled: &mut impl FnMut() -> bool,
) -> Result<Option<Vec<f32>>, LibraryFailure> {
    match method {
        ConditioningMethod::BreachLeastCost {
            max_dist,
            fill_deps,
        } => {
            executed_tools.push("breach_depressions_least_cost");
            breach_depressions_least_cost(dem, meta, max_dist, fill_deps, is_cancelled)
        }
        ConditioningMethod::FillDepressions { fix_flats } => {
            executed_tools.push("fill_depressions");
            fill_depressions(dem, meta, fix_flats, is_cancelled)
        }
    }
}

/// Runs the bounded whole-grid Water Flow pipeline (`canopi-5ys2.1.1`), executing only
/// the steps required by `params.outputs` and recording executed tool IDs for provenance.
pub fn run_water_flow(
    dem: &[f32],
    meta: HydrologyGridMeta,
    params: WaterFlowParams,
    budget: WholeGridBudget,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<WaterFlowResult>, LibraryFailure> {
    admit_whole_grid(meta.width, meta.height, budget)?;
    validate_dem(dem, meta)?;

    let mut executed_tools = Vec::new();
    let needs_flow =
        params.outputs.upslope_area || params.outputs.streams || params.outputs.wetness_index;
    let needs_ponding = params.outputs.ponding_depth;

    if !needs_flow && !needs_ponding {
        return Ok(Some(WaterFlowResult {
            executed_tools,
            upslope_area_m2: None,
            streams: None,
            wetness_index: None,
            ponding_depth_m: None,
        }));
    }

    let conditioned = if needs_flow {
        let Some(c) = condition_dem(
            dem,
            meta,
            params.conditioning,
            &mut executed_tools,
            &mut is_cancelled,
        )?
        else {
            return Ok(None);
        };
        Some(c)
    } else {
        None
    };

    let (upslope_area_m2, streams, twi) = if let Some(ref cond) = conditioned {
        executed_tools.push("d8_pointer");
        let Some(ptr) = d8_pointer(cond, meta, &mut is_cancelled)? else {
            return Ok(None);
        };
        executed_tools.push("d8_flow_accum");
        let Some((ca, sca)) = d8_flow_accum(&ptr, meta, &mut is_cancelled)? else {
            return Ok(None);
        };
        let streams = if params.outputs.streams {
            executed_tools.push("extract_streams");
            let mask = extract_streams(&ca, params.stream_area_m2);
            executed_tools.push("strahler_stream_order");
            let Some(order) = strahler_stream_order(&ptr, &mask, meta, &mut is_cancelled)? else {
                return Ok(None);
            };
            executed_tools.push("raster_streams_to_vector");
            let Some(lines) = raster_streams_to_vector(&ptr, &order, meta, &mut is_cancelled)?
            else {
                return Ok(None);
            };
            Some(lines)
        } else {
            None
        };
        let twi = if params.outputs.wetness_index {
            executed_tools.push("wetness_index");
            let Some(w) = wetness_index(&sca, cond, meta, &mut is_cancelled)? else {
                return Ok(None);
            };
            Some(w)
        } else {
            None
        };
        (params.outputs.upslope_area.then_some(ca), streams, twi)
    } else {
        (None, None, None)
    };

    let ponding_depth_m = if needs_ponding {
        let filled = match (params.conditioning, &conditioned) {
            (ConditioningMethod::FillDepressions { fix_flats: false }, Some(c)) => c.clone(),
            _ => {
                executed_tools.push("fill_depressions");
                let Some(f) = fill_depressions(dem, meta, false, &mut is_cancelled)? else {
                    return Ok(None);
                };
                f
            }
        };
        executed_tools.push("depth_in_sink");
        let Some(d) = depth_in_sink(dem, &filled, meta, &mut is_cancelled)? else {
            return Ok(None);
        };
        Some(d)
    } else {
        None
    };

    Ok(Some(WaterFlowResult {
        executed_tools,
        upslope_area_m2,
        streams,
        wetness_index: twi,
        ponding_depth_m,
    }))
}

#[cfg(test)]
#[path = "hydrology_tests.rs"]
mod tests;
