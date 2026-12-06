//! DEM depression conditioning algorithms (`fill_depressions`, `breach_depressions_least_cost`).
//!
//! Adapted from `opengeos/whitebox-wasm` (`wbtools_oss`; ADR 0002, ADR 0023).

use std::cmp::Ordering;
use std::collections::BinaryHeap;

use crate::engines::hydrology::{D8_OFFSETS, HydrologyGridMeta, validate_dem};
use crate::error::LibraryFailure;

#[derive(Debug, Clone, Copy)]
struct HeapCell {
    elev: f32,
    idx: usize,
}

impl PartialEq for HeapCell {
    fn eq(&self, other: &Self) -> bool {
        self.elev.to_bits() == other.elev.to_bits() && self.idx == other.idx
    }
}

impl Eq for HeapCell {}

impl Ord for HeapCell {
    fn cmp(&self, other: &Self) -> Ordering {
        // Min-heap: lower elevation pops first.
        other
            .elev
            .total_cmp(&self.elev)
            .then_with(|| other.idx.cmp(&self.idx))
    }
}

impl PartialOrd for HeapCell {
    fn partial_cmp(&self, other: &Self) -> Option<Ordering> {
        Some(self.cmp(other))
    }
}

/// Priority-flood depression filling (`fill_depressions`, Barnes et al. 2014 / Whitebox).
pub fn fill_depressions(
    dem: &[f32],
    meta: HydrologyGridMeta,
    fix_flats: bool,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<f32>>, LibraryFailure> {
    validate_dem(dem, meta)?;
    let n = dem.len();
    let mut out = vec![f32::NAN; n];
    let mut visited = vec![false; n];
    let mut heap = BinaryHeap::new();

    for r in 0..meta.height {
        if is_cancelled() {
            return Ok(None);
        }
        for c in 0..meta.width {
            let idx = r * meta.width + c;
            if !meta.is_valid(dem[idx]) {
                visited[idx] = true;
                continue;
            }
            let on_edge = r == 0 || c == 0 || r + 1 == meta.height || c + 1 == meta.width;
            let touches_nodata = !on_edge
                && D8_OFFSETS.iter().any(|&(dr, dc, _)| {
                    let nr = (r as isize + dr) as usize;
                    let nc = (c as isize + dc) as usize;
                    !meta.is_valid(dem[nr * meta.width + nc])
                });
            if on_edge || touches_nodata {
                visited[idx] = true;
                out[idx] = dem[idx];
                heap.push(HeapCell {
                    elev: dem[idx],
                    idx,
                });
            }
        }
    }

    let eps = if fix_flats { 1e-4_f32 } else { 0.0_f32 };
    let mut processed = 0usize;
    while let Some(cell) = heap.pop() {
        processed += 1;
        if processed.is_multiple_of(4096) && is_cancelled() {
            return Ok(None);
        }
        let r = cell.idx / meta.width;
        let c = cell.idx % meta.width;
        for &(dr, dc, _) in &D8_OFFSETS {
            let nr = r as isize + dr;
            let nc = c as isize + dc;
            if nr < 0 || nc < 0 || nr >= meta.height as isize || nc >= meta.width as isize {
                continue;
            }
            let nidx = nr as usize * meta.width + nc as usize;
            if visited[nidx] {
                continue;
            }
            visited[nidx] = true;
            let raw = dem[nidx];
            let filled = if raw <= cell.elev {
                cell.elev + eps
            } else {
                raw
            };
            out[nidx] = filled;
            heap.push(HeapCell {
                elev: filled,
                idx: nidx,
            });
        }
    }

    Ok(Some(out))
}

/// Least-cost depression breaching (`breach_depressions_least_cost`, Whitebox).
pub fn breach_depressions_least_cost(
    dem: &[f32],
    meta: HydrologyGridMeta,
    max_dist: usize,
    fill_deps: bool,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<f32>>, LibraryFailure> {
    validate_dem(dem, meta)?;
    let mut out: Vec<f32> = dem
        .iter()
        .map(|&v| if meta.is_valid(v) { v } else { f32::NAN })
        .collect();
    let w = meta.width;
    let h = meta.height;

    if max_dist > 0 && w > 2 && h > 2 {
        for r in 1..(h - 1) {
            if is_cancelled() {
                return Ok(None);
            }
            for c in 1..(w - 1) {
                let idx = r * w + c;
                let z = out[idx];
                if !meta.is_valid(z) {
                    continue;
                }
                let is_pit = D8_OFFSETS.iter().all(|&(dr, dc, _)| {
                    let nidx = (r as isize + dr) as usize * w + (c as isize + dc) as usize;
                    let nz = out[nidx];
                    !meta.is_valid(nz) || nz >= z
                });
                if !is_pit {
                    continue;
                }
                breach_single_pit(&mut out, meta, r, c, max_dist);
            }
        }
    }

    if fill_deps {
        fill_depressions(&out, meta, true, is_cancelled)
    } else {
        Ok(Some(out))
    }
}

fn breach_single_pit(
    dem: &mut [f32],
    meta: HydrologyGridMeta,
    pit_r: usize,
    pit_c: usize,
    max_dist: usize,
) {
    let w = meta.width;
    let h = meta.height;
    let pit_idx = pit_r * w + pit_c;
    let pit_z = dem[pit_idx];

    let r_min = pit_r.saturating_sub(max_dist);
    let r_max = (pit_r + max_dist).min(h - 1);
    let c_min = pit_c.saturating_sub(max_dist);
    let c_max = (pit_c + max_dist).min(w - 1);
    let sub_w = c_max - c_min + 1;
    let sub_h = r_max - r_min + 1;
    let sub_n = sub_w * sub_h;

    let mut cost = vec![f32::INFINITY; sub_n];
    let mut parent = vec![usize::MAX; sub_n];
    let mut heap = BinaryHeap::new();

    let start_local = (pit_r - r_min) * sub_w + (pit_c - c_min);
    cost[start_local] = 0.0;
    heap.push(HeapCell {
        elev: 0.0,
        idx: start_local,
    });

    let mut target_local = None;
    while let Some(cur) = heap.pop() {
        if cur.elev > cost[cur.idx] {
            continue;
        }
        let lr = cur.idx / sub_w;
        let lc = cur.idx % sub_w;
        let gr = r_min + lr;
        let gc = c_min + lc;
        let gidx = gr * w + gc;
        if cur.idx != start_local
            && (dem[gidx] < pit_z || gr == 0 || gc == 0 || gr + 1 == h || gc + 1 == w)
        {
            target_local = Some(cur.idx);
            break;
        }
        for &(dr, dc, _) in &D8_OFFSETS {
            let nlr = lr as isize + dr;
            let nlc = lc as isize + dc;
            if nlr < 0 || nlc < 0 || nlr >= sub_h as isize || nlc >= sub_w as isize {
                continue;
            }
            let ngr = r_min + nlr as usize;
            let ngc = c_min + nlc as usize;
            let ngidx = ngr * w + ngc;
            let nz = dem[ngidx];
            if !meta.is_valid(nz) {
                continue;
            }
            let step_cost = (nz - pit_z).max(0.0) + 1e-4;
            let ncost = cur.elev + step_cost;
            let nlocal = nlr as usize * sub_w + nlc as usize;
            if ncost < cost[nlocal] {
                cost[nlocal] = ncost;
                parent[nlocal] = cur.idx;
                heap.push(HeapCell {
                    elev: ncost,
                    idx: nlocal,
                });
            }
        }
    }

    let Some(end_local) = target_local else {
        return;
    };
    let mut path = Vec::new();
    let mut cur = end_local;
    for _ in 0..=sub_n {
        let lr = cur / sub_w;
        let lc = cur % sub_w;
        path.push((r_min + lr) * w + (c_min + lc));
        if cur == start_local || parent[cur] == usize::MAX {
            break;
        }
        cur = parent[cur];
    }
    if path.len() < 2 {
        return;
    }
    path.reverse();
    let end_z = dem[*path.last().unwrap_or(&pit_idx)].min(pit_z - 1e-4);
    let denom = (path.len() - 1) as f32;
    for (step, &gidx) in path.iter().enumerate() {
        let interp = pit_z + (end_z - pit_z) * (step as f32 / denom);
        if dem[gidx] > interp {
            dem[gidx] = interp;
        }
    }
}
