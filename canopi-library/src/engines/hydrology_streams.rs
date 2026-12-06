//! Stream extraction, Strahler ordering, and raster-to-vector stream tracing.
//!
//! Adapted from `opengeos/whitebox-wasm` (`wbtools_oss`: `extract_streams`,
//! `strahler_stream_order`, `raster_streams_to_vector`; ADR 0002, ADR 0023).

use std::collections::VecDeque;

use crate::engines::hydrology::{HydrologyGridMeta, StreamLine, d8_code_to_offset};
use crate::error::LibraryFailure;

/// Extracts stream cells where upslope contributing area `>= stream_area_m2` (`extract_streams`).
#[must_use]
pub fn extract_streams(ca_m2: &[f32], stream_area_m2: f64) -> Vec<bool> {
    let thresh = stream_area_m2.max(0.0) as f32;
    ca_m2
        .iter()
        .map(|&v| v.is_finite() && v >= thresh)
        .collect()
}

/// Computes Strahler stream order (`strahler_stream_order`) for extracted stream cells (`0` = non-stream).
pub fn strahler_stream_order(
    pointer: &[i16],
    is_stream: &[bool],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<u32>>, LibraryFailure> {
    let n = meta.width.saturating_mul(meta.height);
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
            if !is_stream[idx] {
                continue;
            }
            if let Some((dr, dc)) = d8_code_to_offset(pointer[idx]) {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if nr >= 0 && nc >= 0 && nr < h as isize && nc < w as isize {
                    let nidx = nr as usize * w + nc as usize;
                    if is_stream[nidx] {
                        downstream[idx] = nidx;
                        in_degree[nidx] = in_degree[nidx].saturating_add(1);
                    }
                }
            }
        }
    }

    let mut order = vec![0_u32; n];
    let mut max_in = vec![0_u32; n];
    let mut max_in_count = vec![0_u8; n];
    let mut queue = VecDeque::new();
    for idx in 0..n {
        if is_stream[idx] && in_degree[idx] == 0 {
            order[idx] = 1;
            queue.push_back(idx);
        }
    }

    let mut processed = 0usize;
    while let Some(idx) = queue.pop_front() {
        if processed.is_multiple_of(4096) && is_cancelled() {
            return Ok(None);
        }
        processed = processed.wrapping_add(1);
        let ord = order[idx];
        let next = downstream[idx];
        if next != usize::MAX {
            if ord > max_in[next] {
                max_in[next] = ord;
                max_in_count[next] = 1;
            } else if ord == max_in[next] {
                max_in_count[next] = max_in_count[next].saturating_add(1);
            }
            in_degree[next] = in_degree[next].saturating_sub(1);
            if in_degree[next] == 0 {
                order[next] = if max_in_count[next] >= 2 {
                    max_in[next] + 1
                } else {
                    max_in[next].max(1)
                };
                queue.push_back(next);
            }
        }
    }

    Ok(Some(order))
}

/// Converts Strahler-ordered stream cells into vector reaches (`raster_streams_to_vector`).
pub fn raster_streams_to_vector(
    pointer: &[i16],
    order: &[u32],
    meta: HydrologyGridMeta,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<StreamLine>>, LibraryFailure> {
    let n = meta.width.saturating_mul(meta.height);
    let w = meta.width;
    let h = meta.height;
    let mut in_stream_deg = vec![0_u8; n];
    let mut downstream = vec![usize::MAX; n];

    for r in 0..h {
        for c in 0..w {
            let idx = r * w + c;
            if order[idx] == 0 {
                continue;
            }
            if let Some((dr, dc)) = d8_code_to_offset(pointer[idx]) {
                let nr = r as isize + dr;
                let nc = c as isize + dc;
                if nr >= 0 && nc >= 0 && nr < h as isize && nc < w as isize {
                    let nidx = nr as usize * w + nc as usize;
                    if order[nidx] > 0 {
                        downstream[idx] = nidx;
                        in_stream_deg[nidx] = in_stream_deg[nidx].saturating_add(1);
                    }
                }
            }
        }
    }

    let mut lines = Vec::new();
    for idx in 0..n {
        if idx.is_multiple_of(4096) && is_cancelled() {
            return Ok(None);
        }
        if order[idx] == 0 {
            continue;
        }
        // Start a reach at headwaters (in_stream_deg == 0) or confluences (in_stream_deg >= 2).
        if in_stream_deg[idx] == 1 {
            continue;
        }
        let reach_order = order[idx];
        let mut pts = Vec::new();
        let mut cur = idx;
        for _ in 0..n {
            pts.push(meta.cell_to_xy(cur / w, cur % w));
            let next = downstream[cur];
            if next == usize::MAX {
                break;
            }
            pts.push(meta.cell_to_xy(next / w, next % w));
            if in_stream_deg[next] >= 2 || order[next] != reach_order {
                break;
            }
            // Avoid duplicating `next` on the following iteration.
            pts.pop();
            cur = next;
        }
        if pts.len() >= 2 {
            lines.push(StreamLine {
                order: reach_order,
                points: pts,
            });
        }
    }

    Ok(Some(lines))
}
