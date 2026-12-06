//! Pure-Rust portable catchments engine (`canopi-5ys2.1.2`; ADR 0002, ADR 0023).
//!
//! Algorithms adapted from `opengeos/whitebox-wasm` (`wbtools_oss`: `snap_pour_points`,
//! `watershed`, `raster_to_vector_polygons`) for zero-dependency portability across
//! native Rust and `wasm32-unknown-unknown`.

use crate::engines::hydrology::{
    ConditioningMethod, D8_NODATA, HydrologyGridMeta, breach_depressions_least_cost,
    d8_code_to_offset, d8_flow_accum, d8_pointer, fill_depressions,
};
use crate::engines::whole_grid::{WholeGridBudget, admit_whole_grid};
use crate::error::LibraryFailure;

/// Maximum number of outlet pour points supported in a single Catchments run.
pub const MAX_CATCHMENT_OUTLETS: usize = 16;

/// A user-picked outlet pour point in grid CRS coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct PourPoint {
    /// Outlet identifier (e.g. `"outlet-1"`).
    pub outlet: String,
    /// X coordinate in grid CRS.
    pub x: f64,
    /// Y coordinate in grid CRS.
    pub y: f64,
}

/// Parameters for `run_catchments`.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchmentsParams {
    /// DEM conditioning strategy.
    pub conditioning: ConditioningMethod,
    /// Snap search radius in metres (default `5.0`).
    pub snap_m: f64,
    /// Outlet pour points (`1..=16`).
    pub outlets: Vec<PourPoint>,
}

impl Default for CatchmentsParams {
    fn default() -> Self {
        Self {
            conditioning: ConditioningMethod::default(),
            snap_m: 5.0,
            outlets: Vec::new(),
        }
    }
}

/// A delineated catchment polygon in grid CRS coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct WatershedPolygon {
    /// Outlet identifier.
    pub outlet: String,
    /// Catchment area in square metres (`cell_count * cell_x_m * cell_y_m`).
    pub area_m2: f64,
    /// Closed outer boundary ring `[x, y]` in grid CRS coordinates.
    pub ring: Vec<[f64; 2]>,
}

/// Result of `run_catchments`.
#[derive(Debug, Clone, PartialEq)]
pub struct CatchmentsResult {
    /// Ordered list of executed tool IDs for provenance.
    pub executed_tools: Vec<&'static str>,
    /// Delineated watershed polygons (one per outlet with non-empty catchment).
    pub watersheds: Vec<WatershedPolygon>,
}

/// Snaps each pour point to the highest-accumulation cell within `snap_m` metres (`snap_pour_points`).
#[must_use]
pub fn snap_pour_points(
    outlets: &[PourPoint],
    ca_m2: &[f32],
    meta: HydrologyGridMeta,
    snap_m: f64,
) -> Vec<Option<(usize, usize)>> {
    let w = meta.width;
    let h = meta.height;
    let radius = snap_m.max(0.0);
    let r_cells_x = (radius / meta.cell_x_m).ceil() as isize;
    let r_cells_y = (radius / meta.cell_y_m).ceil() as isize;

    outlets
        .iter()
        .map(|pt| {
            let col_f = ((pt.x - meta.origin_x) / meta.cell_x_m).round();
            let row_f = ((meta.origin_y - pt.y) / meta.cell_y_m).round();
            if !col_f.is_finite() || !row_f.is_finite() {
                return None;
            }
            let base_c = col_f as isize;
            let base_r = row_f as isize;
            if base_r < 0 || base_c < 0 || base_r >= h as isize || base_c >= w as isize {
                return None;
            }

            let mut best: Option<(usize, usize, f32, f64)> = None;
            for dr in -r_cells_y..=r_cells_y {
                let nr = base_r + dr;
                if nr < 0 || nr >= h as isize {
                    continue;
                }
                for dc in -r_cells_x..=r_cells_x {
                    let nc = base_c + dc;
                    if nc < 0 || nc >= w as isize {
                        continue;
                    }
                    let dist = ((dc as f64 * meta.cell_x_m).powi(2)
                        + (dr as f64 * meta.cell_y_m).powi(2))
                    .sqrt();
                    if dist > radius + 1e-9 {
                        continue;
                    }
                    let val = ca_m2[nr as usize * w + nc as usize];
                    if !val.is_finite() {
                        continue;
                    }
                    let better = match best {
                        None => true,
                        Some((_, _, b_val, b_dist)) => {
                            val > b_val || ((val - b_val).abs() <= f32::EPSILON && dist < b_dist)
                        }
                    };
                    if better {
                        best = Some((nr as usize, nc as usize, val, dist));
                    }
                }
            }
            best.map(|(r, c, _, _)| (r, c))
        })
        .collect()
}

/// Delineates watersheds for snapped pour points (`watershed`); returns 1-based outlet labels (`0` = outside).
pub fn watershed(
    pointer: &[i16],
    snapped: &[Option<(usize, usize)>],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<u16>>, LibraryFailure> {
    let w = meta.width;
    let h = meta.height;
    let n = w.saturating_mul(h);
    let mut labels = vec![0_u16; n];
    let mut state = vec![0_u8; n]; // 0=unvisited, 1=visiting, 2=done

    for (i, pos) in snapped.iter().enumerate() {
        if let Some((r, c)) = pos {
            let idx = r * w + c;
            if idx < n && pointer[idx] != D8_NODATA {
                labels[idx] = (i + 1) as u16;
                state[idx] = 2;
            }
        }
    }

    let mut path = Vec::new();
    for start in 0..n {
        if start.is_multiple_of(4096) && is_cancelled() {
            return Ok(None);
        }
        if state[start] != 0 || pointer[start] == D8_NODATA {
            continue;
        }
        path.clear();
        let mut cur = start;
        let resolved_label = loop {
            if state[cur] == 2 {
                break labels[cur];
            }
            if state[cur] == 1 {
                break 0;
            }
            state[cur] = 1;
            path.push(cur);
            let code = pointer[cur];
            let Some((dr, dc)) = d8_code_to_offset(code) else {
                break 0;
            };
            let r = (cur / w) as isize + dr;
            let c = (cur % w) as isize + dc;
            if r < 0 || c < 0 || r >= h as isize || c >= w as isize {
                break 0;
            }
            let next = r as usize * w + c as usize;
            if pointer[next] == D8_NODATA {
                break 0;
            }
            cur = next;
        };
        for &cell in &path {
            labels[cell] = resolved_label;
            state[cell] = 2;
        }
    }

    Ok(Some(labels))
}

/// Converts labelled watershed cells into closed grid-CRS outer boundary polygons (`raster_to_vector_polygons`).
pub fn raster_to_vector_polygons(
    labels: &[u16],
    outlets: &[PourPoint],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<WatershedPolygon>>, LibraryFailure> {
    let w = meta.width;
    let h = meta.height;
    let cell_area = meta.cell_x_m * meta.cell_y_m;
    let mut polygons = Vec::new();

    for (idx, outlet) in outlets.iter().enumerate() {
        if is_cancelled() {
            return Ok(None);
        }
        let target = (idx + 1) as u16;
        let mut cell_count = 0_u64;
        // Collect directed boundary edges on the (h+1) x (w+1) corner grid (CCW in XY space per RFC 7946 §3.1.6).
        let mut edges: Vec<CornerEdge> = Vec::new();
        for r in 0..h {
            for c in 0..w {
                if labels[r * w + c] != target {
                    continue;
                }
                cell_count += 1;
                if r == 0 || labels[(r - 1) * w + c] != target {
                    edges.push(((r, c + 1), (r, c)));
                }
                if c == 0 || labels[r * w + (c - 1)] != target {
                    edges.push(((r, c), (r + 1, c)));
                }
                if r + 1 == h || labels[(r + 1) * w + c] != target {
                    edges.push(((r + 1, c), (r + 1, c + 1)));
                }
                if c + 1 == w || labels[r * w + (c + 1)] != target {
                    edges.push(((r + 1, c + 1), (r, c + 1)));
                }
            }
        }
        if cell_count == 0 || edges.is_empty() {
            continue;
        }
        let Some(best_ring) = trace_largest_ring(&edges, meta) else {
            continue;
        };
        polygons.push(WatershedPolygon {
            outlet: outlet.outlet.clone(),
            area_m2: cell_count as f64 * cell_area,
            ring: best_ring,
        });
    }

    Ok(Some(polygons))
}

type CornerEdge = ((usize, usize), (usize, usize));

fn trace_largest_ring(edges: &[CornerEdge], meta: HydrologyGridMeta) -> Option<Vec<[f64; 2]>> {
    let mut sorted: Vec<CornerEdge> = edges.to_vec();
    sorted.sort_unstable();
    let mut used = vec![false; sorted.len()];
    let mut best: Option<Vec<[f64; 2]>> = None;

    for start_idx in 0..sorted.len() {
        if used[start_idx] {
            continue;
        }
        let mut ring = Vec::new();
        let start_node = sorted[start_idx].0;
        let mut cur_idx = start_idx;
        for _ in 0..=sorted.len() {
            used[cur_idx] = true;
            let (from, to) = sorted[cur_idx];
            ring.push(corner_to_xy(from, meta));
            if to == start_node {
                ring.push(corner_to_xy(to, meta));
                break;
            }
            let pos = sorted.partition_point(|&(a, _)| a < to);
            let mut next_idx = None;
            for j in pos..sorted.len() {
                if sorted[j].0 != to {
                    break;
                }
                if !used[j] {
                    next_idx = Some(j);
                    break;
                }
            }
            let Some(ni) = next_idx else {
                break;
            };
            cur_idx = ni;
        }
        if ring.len() >= 4 && best.as_ref().is_none_or(|b| ring.len() > b.len()) {
            best = Some(ring);
        }
    }

    best
}

fn corner_to_xy((r, c): (usize, usize), meta: HydrologyGridMeta) -> [f64; 2] {
    [
        meta.origin_x + (c as f64 - 0.5) * meta.cell_x_m,
        meta.origin_y - (r as f64 - 0.5) * meta.cell_y_m,
    ]
}

/// Runs the bounded whole-grid Catchments pipeline (`canopi-5ys2.1.2`), enforcing `1..=16`
/// outlets and `WholeGridBudget`, and recording executed tool IDs for provenance.
pub fn run_catchments(
    dem: &[f32],
    meta: HydrologyGridMeta,
    params: CatchmentsParams,
    budget: WholeGridBudget,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<CatchmentsResult>, LibraryFailure> {
    admit_whole_grid(meta.width, meta.height, budget)?;
    if params.outlets.is_empty() || params.outlets.len() > MAX_CATCHMENT_OUTLETS {
        return Err(LibraryFailure::Io {
            reason: format!(
                "catchments requires 1..={MAX_CATCHMENT_OUTLETS} outlets, got {}",
                params.outlets.len()
            ),
        });
    }

    let mut executed_tools = Vec::new();
    let conditioned = match params.conditioning {
        ConditioningMethod::BreachLeastCost {
            max_dist,
            fill_deps,
        } => {
            executed_tools.push("breach_depressions_least_cost");
            let Some(c) =
                breach_depressions_least_cost(dem, meta, max_dist, fill_deps, &mut is_cancelled)?
            else {
                return Ok(None);
            };
            c
        }
        ConditioningMethod::FillDepressions { fix_flats } => {
            executed_tools.push("fill_depressions");
            let Some(c) = fill_depressions(dem, meta, fix_flats, &mut is_cancelled)? else {
                return Ok(None);
            };
            c
        }
    };

    executed_tools.push("d8_pointer");
    let Some(ptr) = d8_pointer(&conditioned, meta, &mut is_cancelled)? else {
        return Ok(None);
    };
    executed_tools.push("d8_flow_accum");
    let Some((ca, _)) = d8_flow_accum(&ptr, meta, &mut is_cancelled)? else {
        return Ok(None);
    };
    executed_tools.push("snap_pour_points");
    let snapped = snap_pour_points(&params.outlets, &ca, meta, params.snap_m);
    executed_tools.push("watershed");
    let Some(labels) = watershed(&ptr, &snapped, meta, &mut is_cancelled)? else {
        return Ok(None);
    };
    executed_tools.push("raster_to_vector_polygons");
    let Some(watersheds) =
        raster_to_vector_polygons(&labels, &params.outlets, meta, &mut is_cancelled)?
    else {
        return Ok(None);
    };

    Ok(Some(CatchmentsResult {
        executed_tools,
        watersheds,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapped_catchment_delineates_known_draining_area() {
        // 10x10 V-valley draining south to (9, 5) with 2 m x 2 m cells (4 m² each).
        let (w, h) = (10, 10);
        let mut dem = vec![0.0_f32; w * h];
        for r in 0..h {
            for c in 0..w {
                let dist = (c as f32 - 5.0).abs();
                dem[r * w + c] = 50.0 - r as f32 * 2.0 + dist * 3.0;
            }
        }
        let meta = HydrologyGridMeta {
            width: w,
            height: h,
            origin_x: 0.0,
            origin_y: 18.0,
            cell_x_m: 2.0,
            cell_y_m: 2.0,
            nodata: None,
        };
        // Pick an outlet 1 cell off the thalweg (col 4 -> x=8.0, row 9 -> y=0.0) and snap within 5 m.
        let res = run_catchments(
            &dem,
            meta,
            CatchmentsParams {
                conditioning: ConditioningMethod::FillDepressions { fix_flats: true },
                snap_m: 5.0,
                outlets: vec![PourPoint {
                    outlet: "outlet-1".to_string(),
                    x: 8.0,
                    y: 0.0,
                }],
            },
            WholeGridBudget::desktop(),
            || false,
        )
        .expect("catchments")
        .expect("not cancelled");

        assert_eq!(res.watersheds.len(), 1);
        let ws = &res.watersheds[0];
        assert_eq!(ws.outlet, "outlet-1");
        // Total grid area is 100 * 4 = 400 m²; snapping to (9, 5) captures most of the valley.
        assert!(
            ws.area_m2 >= 200.0 && ws.area_m2 <= 400.0,
            "area_m2={}",
            ws.area_m2
        );
        assert!(ws.ring.len() >= 4);
        assert_eq!(ws.ring.first(), ws.ring.last());
        // RFC 7946 §3.1.6: exterior Polygon ring must be counter-clockwise (positive signed area).
        let signed_area2: f64 = ws
            .ring
            .windows(2)
            .map(|pair| pair[0][0] * pair[1][1] - pair[1][0] * pair[0][1])
            .sum();
        assert!(
            signed_area2 > 0.0,
            "expected CCW exterior ring (signed_area2 > 0), got {signed_area2}"
        );
        assert_eq!(
            res.executed_tools,
            vec![
                "fill_depressions",
                "d8_pointer",
                "d8_flow_accum",
                "snap_pour_points",
                "watershed",
                "raster_to_vector_polygons"
            ]
        );
    }

    #[test]
    fn catchments_refuses_empty_or_too_many_outlets_and_over_web_limit() {
        let meta = HydrologyGridMeta {
            width: 5,
            height: 5,
            origin_x: 0.0,
            origin_y: 4.0,
            cell_x_m: 1.0,
            cell_y_m: 1.0,
            nodata: None,
        };
        let dem = vec![10.0_f32; 25];
        assert!(
            run_catchments(
                &dem,
                meta,
                CatchmentsParams::default(),
                WholeGridBudget::desktop(),
                || false,
            )
            .is_err()
        );
        let err = run_catchments(
            &dem,
            meta,
            CatchmentsParams {
                outlets: vec![PourPoint {
                    outlet: "o1".to_string(),
                    x: 2.0,
                    y: 2.0,
                }],
                ..CatchmentsParams::default()
            },
            WholeGridBudget::web(10),
            || false,
        )
        .expect_err("over web limit");
        assert!(matches!(
            err,
            LibraryFailure::OverWebLimit { limit: 10, .. }
        ));
    }
}
