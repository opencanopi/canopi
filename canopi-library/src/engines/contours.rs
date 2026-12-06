//! Pure-Rust portable `terrain.contours@1` engine (adapted from
//! `opengeos/whitebox-wasm` `wbtools_oss` `contours_from_raster` semantics,
//! ADR 0002 / ADR 0023).
//!
//! Uses a **single streaming row-pair pass** (`O(width)` DEM memory, `O(W × H)`
//! time) with marching squares, polyline chaining, ring-aware moving-average
//! smoothing (`smooth=9`), and angular deflection simplification (`tolerance_deg=10.0°`).
//! Compiles identically for native Rust and `wasm32-unknown-unknown`.

use crate::error::{LibraryFailure, ParamInvalidCode};

/// Parameters for `terrain.contours@1` (matching `contours_from_raster` defaults).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ContourParams {
    /// Vertical contour interval in metres (default `1.0`, must be finite and `> 0.0`).
    pub interval_m: f64,
    /// Base elevation datum in metres (default `0.0`).
    pub base_m: f64,
    /// Moving-average smoothing window size (odd integer, default `9`; `<= 1` disables).
    pub smooth: usize,
    /// Angular simplification tolerance in degrees (default `10.0°`; `<= 0.0` disables).
    pub tolerance_deg: f64,
}

impl Default for ContourParams {
    fn default() -> Self {
        Self {
            interval_m: 1.0,
            base_m: 0.0,
            smooth: 9,
            tolerance_deg: 10.0,
        }
    }
}

/// Grid georeferencing metadata for streaming contour extraction.
#[derive(Debug, Clone, Copy)]
pub struct ContourGridMeta {
    /// Grid width in cells.
    pub width: usize,
    /// Grid height in cells.
    pub height: usize,
    /// Projected X coordinate of cell `(0, 0)` centre.
    pub origin_x: f64,
    /// Projected Y coordinate of cell `(0, 0)` centre.
    pub origin_y: f64,
    /// Horizontal cell spacing in metres (`> 0.0`).
    pub cell_x_m: f64,
    /// Vertical cell spacing in metres (`> 0.0`; rows step southward by `-cell_y_m`).
    pub cell_y_m: f64,
    /// Optional nodata sentinel value.
    pub nodata: Option<f32>,
}

/// A single extracted contour polyline in projected coordinates.
#[derive(Debug, Clone, PartialEq)]
pub struct ContourLine {
    /// Contour elevation in metres.
    pub elevation_m: f64,
    /// Ordered `[x, y]` vertices in the input grid's projected CRS.
    pub points: Vec<[f64; 2]>,
}

type Segment2D = ([f64; 2], [f64; 2]);

/// Streaming single-pass (`O(width)` RAM, `O(W × H)` time) marching-squares extractor.
pub struct StreamingContourExtractor {
    meta: ContourGridMeta,
    params: ContourParams,
    prev_row: Option<Vec<f32>>,
    segments: Vec<(i64, Segment2D)>,
}

impl StreamingContourExtractor {
    /// Creates a new streaming contour extractor after validating `params`.
    pub fn new(meta: ContourGridMeta, params: ContourParams) -> Result<Self, LibraryFailure> {
        if !params.interval_m.is_finite() || params.interval_m <= 0.0 {
            return Err(LibraryFailure::ParamInvalid {
                key: "interval".to_owned(),
                code: ParamInvalidCode::OutOfRange,
            });
        }
        if !params.base_m.is_finite() {
            return Err(LibraryFailure::ParamInvalid {
                key: "base".to_owned(),
                code: ParamInvalidCode::OutOfRange,
            });
        }
        Ok(Self {
            meta,
            params,
            prev_row: None,
            segments: Vec::new(),
        })
    }

    /// Processes one DEM row (`row_index` in `0..height`) in `O(width)` memory.
    /// Returns `Ok(false)` if cancelled via `is_cancelled`.
    pub fn push_row(
        &mut self,
        row_index: usize,
        row: &[f32],
        mut is_cancelled: impl FnMut() -> bool,
    ) -> Result<bool, LibraryFailure> {
        if is_cancelled() {
            return Ok(false);
        }
        if row.len() != self.meta.width {
            return Err(LibraryFailure::Io {
                reason: format!(
                    "contour row {row_index} length mismatch: expected {}, got {}",
                    self.meta.width,
                    row.len()
                ),
            });
        }
        if self.meta.width < 2 || self.meta.height < 2 {
            return Ok(true);
        }
        if let Some(prev) = &self.prev_row {
            let r = row_index.saturating_sub(1);
            let y0 = self.meta.origin_y - (r as f64) * self.meta.cell_y_m;
            let y1 = y0 - self.meta.cell_y_m;
            for c in 0..(self.meta.width - 1) {
                let (z00, z10, z11, z01) = (prev[c], prev[c + 1], row[c + 1], row[c]);
                if !is_valid(z00, self.meta.nodata)
                    || !is_valid(z10, self.meta.nodata)
                    || !is_valid(z11, self.meta.nodata)
                    || !is_valid(z01, self.meta.nodata)
                {
                    continue;
                }
                let (v0, v1, v2, v3) = (
                    f64::from(z00),
                    f64::from(z10),
                    f64::from(z11),
                    f64::from(z01),
                );
                let cell_min = v0.min(v1).min(v2).min(v3);
                let cell_max = v0.max(v1).max(v2).max(v3);
                if cell_max <= cell_min {
                    continue;
                }
                let k_start =
                    ((cell_min - self.params.base_m) / self.params.interval_m).ceil() as i64;
                let k_end =
                    ((cell_max - self.params.base_m) / self.params.interval_m).floor() as i64;
                if k_start > k_end {
                    continue;
                }
                let x0 = self.meta.origin_x + (c as f64) * self.meta.cell_x_m;
                let x1 = x0 + self.meta.cell_x_m;
                for k in k_start..=k_end {
                    let level = self.params.base_m + (k as f64) * self.params.interval_m;
                    let mask = (u8::from(v0 >= level))
                        | (u8::from(v1 >= level) << 1)
                        | (u8::from(v2 >= level) << 2)
                        | (u8::from(v3 >= level) << 3);
                    if mask == 0 || mask == 15 {
                        continue;
                    }
                    let top = [interp(x0, x1, v0, v1, level), y0];
                    let right = [x1, interp(y0, y1, v1, v2, level)];
                    let bottom = [interp(x0, x1, v3, v2, level), y1];
                    let left = [x0, interp(y0, y1, v0, v3, level)];
                    let push = |out: &mut Vec<(i64, Segment2D)>, a: [f64; 2], b: [f64; 2]| {
                        out.push((k, (a, b)));
                    };
                    match mask {
                        1 | 14 => push(&mut self.segments, left, top),
                        2 | 13 => push(&mut self.segments, top, right),
                        3 | 12 => push(&mut self.segments, left, right),
                        4 | 11 => push(&mut self.segments, right, bottom),
                        6 | 9 => push(&mut self.segments, top, bottom),
                        7 | 8 => push(&mut self.segments, left, bottom),
                        5 => {
                            let center = 0.25 * (v0 + v1 + v2 + v3);
                            if center >= level {
                                push(&mut self.segments, left, bottom);
                                push(&mut self.segments, top, right);
                            } else {
                                push(&mut self.segments, left, top);
                                push(&mut self.segments, right, bottom);
                            }
                        }
                        10 => {
                            let center = 0.25 * (v0 + v1 + v2 + v3);
                            if center >= level {
                                push(&mut self.segments, left, top);
                                push(&mut self.segments, right, bottom);
                            } else {
                                push(&mut self.segments, left, bottom);
                                push(&mut self.segments, top, right);
                            }
                        }
                        _ => {}
                    }
                }
            }
        }
        self.prev_row = Some(row.to_vec());
        Ok(true)
    }

    /// Finishes extraction by chaining, ring-aware smoothing, and angular simplification.
    /// Returns `Ok(None)` if cancelled via `is_cancelled`.
    pub fn finish(
        mut self,
        mut is_cancelled: impl FnMut() -> bool,
    ) -> Result<Option<Vec<ContourLine>>, LibraryFailure> {
        self.segments.sort_unstable_by_key(|(k, _)| *k);
        let mut out = Vec::new();
        let mut start = 0;
        while start < self.segments.len() {
            if is_cancelled() {
                return Ok(None);
            }
            let k = self.segments[start].0;
            let mut end = start + 1;
            while end < self.segments.len() && self.segments[end].0 == k {
                end += 1;
            }
            let level = self.params.base_m + (k as f64) * self.params.interval_m;
            let level_segs: Vec<Segment2D> =
                self.segments[start..end].iter().map(|(_, s)| *s).collect();
            for chain in chain_segments(level_segs) {
                let closed = is_closed_ring(&chain);
                let smoothed = smooth_polyline(&chain, self.params.smooth, closed);
                let simplified = simplify_angular(&smoothed, self.params.tolerance_deg, closed);
                let min_len = if closed { 4 } else { 2 };
                if simplified.len() >= min_len {
                    out.push(ContourLine {
                        elevation_m: level,
                        points: simplified,
                    });
                }
            }
            start = end;
        }
        Ok(Some(out))
    }
}

/// Convenience helper for in-memory grids (streams row-by-row through [`StreamingContourExtractor`]).
pub fn generate_contours(
    elevations: &[f32],
    meta: ContourGridMeta,
    params: ContourParams,
    mut is_cancelled: impl FnMut() -> bool,
) -> Result<Option<Vec<ContourLine>>, LibraryFailure> {
    let mut extractor = StreamingContourExtractor::new(meta, params)?;
    if meta.width < 2
        || meta.height < 2
        || elevations.len() != meta.width.saturating_mul(meta.height)
    {
        return Ok(Some(Vec::new()));
    }
    for r in 0..meta.height {
        let row = &elevations[r * meta.width..(r + 1) * meta.width];
        if !extractor.push_row(r, row, &mut is_cancelled)? {
            return Ok(None);
        }
    }
    extractor.finish(is_cancelled)
}

fn is_valid(z: f32, nodata: Option<f32>) -> bool {
    z.is_finite() && nodata.is_none_or(|nd| (z - nd).abs() > 1e-6)
}

fn interp(a: f64, b: f64, va: f64, vb: f64, level: f64) -> f64 {
    let denom = vb - va;
    if denom.abs() < 1e-12 {
        0.5 * (a + b)
    } else {
        a + ((level - va) / denom).clamp(0.0, 1.0) * (b - a)
    }
}

fn quantize_pt(p: [f64; 2]) -> (i64, i64) {
    (
        (p[0] * 1_000.0).round() as i64,
        (p[1] * 1_000.0).round() as i64,
    )
}

fn is_closed_ring(points: &[[f64; 2]]) -> bool {
    points.len() >= 4 && quantize_pt(points[0]) == quantize_pt(points[points.len() - 1])
}

fn chain_segments(segments: Vec<Segment2D>) -> Vec<Vec<[f64; 2]>> {
    let mut adj: Vec<((i64, i64), usize)> = Vec::with_capacity(segments.len() * 2);
    for (idx, &(a, b)) in segments.iter().enumerate() {
        adj.push((quantize_pt(a), idx));
        adj.push((quantize_pt(b), idx));
    }
    adj.sort_unstable();
    let mut used = vec![false; segments.len()];
    let mut chains = Vec::new();
    for start in 0..segments.len() {
        if used[start] {
            continue;
        }
        used[start] = true;
        let (a, b) = segments[start];
        let mut chain = vec![a, b];
        extend_end(&mut chain, &segments, &adj, &mut used);
        if !is_closed_ring(&chain) {
            chain.reverse();
            extend_end(&mut chain, &segments, &adj, &mut used);
        }
        chains.push(chain);
    }
    chains
}

fn extend_end(
    chain: &mut Vec<[f64; 2]>,
    segments: &[Segment2D],
    adj: &[((i64, i64), usize)],
    used: &mut [bool],
) {
    while let Some(&tip) = chain.last() {
        let key = quantize_pt(tip);
        let pos = adj.partition_point(|(k, _)| *k < key);
        let mut advanced = false;
        let mut i = pos;
        while i < adj.len() && adj[i].0 == key {
            let idx = adj[i].1;
            i += 1;
            if used[idx] {
                continue;
            }
            used[idx] = true;
            let (a, b) = segments[idx];
            let next = if quantize_pt(a) == key { b } else { a };
            chain.push(next);
            advanced = true;
            break;
        }
        if !advanced {
            break;
        }
    }
}

fn smooth_polyline(points: &[[f64; 2]], window: usize, closed: bool) -> Vec<[f64; 2]> {
    if window <= 1 || points.len() < 3 {
        return points.to_vec();
    }
    let half = window / 2;
    if closed {
        let ring = &points[..points.len() - 1];
        let n = ring.len();
        if n < 3 {
            return points.to_vec();
        }
        let mut out = Vec::with_capacity(n + 1);
        let win_count = (2 * half + 1) as f64;
        for i in 0..n {
            let (mut sx, mut sy) = (0.0, 0.0);
            for offset in -(half as isize)..=(half as isize) {
                let idx = (i as isize + offset).rem_euclid(n as isize) as usize;
                sx += ring[idx][0];
                sy += ring[idx][1];
            }
            out.push([sx / win_count, sy / win_count]);
        }
        out.push(out[0]);
        return out;
    }
    let n = points.len();
    let mut out = Vec::with_capacity(n);
    for i in 0..n {
        if i == 0 || i + 1 == n {
            out.push(points[i]);
            continue;
        }
        let lo = i.saturating_sub(half);
        let hi = (i + half).min(n - 1);
        let count = (hi - lo + 1) as f64;
        let (mut sx, mut sy) = (0.0, 0.0);
        for p in &points[lo..=hi] {
            sx += p[0];
            sy += p[1];
        }
        out.push([sx / count, sy / count]);
    }
    out
}

/// Angular deflection simplification (`tolerance_deg` in degrees, matching `contours_from_raster`).
/// Preserves closed rings (never collapses a closed loop below 4 vertices).
fn simplify_angular(points: &[[f64; 2]], tolerance_deg: f64, closed: bool) -> Vec<[f64; 2]> {
    if tolerance_deg <= 0.0 || points.len() <= if closed { 4 } else { 2 } {
        return points.to_vec();
    }
    let cos_thresh = tolerance_deg.to_radians().cos();
    let mut out = vec![points[0]];
    for i in 1..(points.len() - 1) {
        let Some(&prev) = out.last() else {
            continue;
        };
        let curr = points[i];
        let next = points[i + 1];
        let v1 = [curr[0] - prev[0], curr[1] - prev[1]];
        let v2 = [next[0] - curr[0], next[1] - curr[1]];
        let len1 = (v1[0] * v1[0] + v1[1] * v1[1]).sqrt();
        let len2 = (v2[0] * v2[0] + v2[1] * v2[1]).sqrt();
        if len1 < 1e-12 || len2 < 1e-12 {
            continue;
        }
        let cos_angle = ((v1[0] * v2[0] + v1[1] * v2[1]) / (len1 * len2)).clamp(-1.0, 1.0);
        if cos_angle < cos_thresh {
            out.push(curr);
        }
    }
    out.push(points[points.len() - 1]);
    if closed && out.len() < 4 {
        return points.to_vec();
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn analytical_sloped_plane_produces_exact_contour_elevations() {
        let mut dem = vec![0.0_f32; 100];
        for r in 0..10 {
            for c in 0..10 {
                dem[r * 10 + c] = c as f32;
            }
        }
        let lines = generate_contours(
            &dem,
            ContourGridMeta {
                width: 10,
                height: 10,
                origin_x: 0.0,
                origin_y: 9.0,
                cell_x_m: 1.0,
                cell_y_m: 1.0,
                nodata: None,
            },
            ContourParams {
                interval_m: 2.0,
                base_m: 0.0,
                smooth: 1,
                tolerance_deg: 0.0,
            },
            || false,
        )
        .expect("contours")
        .expect("not cancelled");
        let levels: Vec<f64> = lines.iter().map(|l| l.elevation_m).collect();
        assert_eq!(levels, vec![2.0, 4.0, 6.0, 8.0]);
        for line in &lines {
            for pt in &line.points {
                assert!((pt[0] - line.elevation_m).abs() < 1e-6);
            }
        }
    }

    #[test]
    fn hilltop_closed_contour_rings_survive_default_smoothing_and_angular_tolerance() {
        // 21x21 Gaussian-like cone hilltop: z(r, c) = 10 - dist_from_center (max 10 m, min 0 m).
        let (w, h) = (21, 21);
        let mut dem = vec![0.0_f32; w * h];
        for r in 0..h {
            for c in 0..w {
                let dx = c as f64 - 10.0;
                let dy = r as f64 - 10.0;
                dem[r * w + c] = (10.0 - (dx * dx + dy * dy).sqrt()).max(0.0) as f32;
            }
        }
        let lines = generate_contours(
            &dem,
            ContourGridMeta {
                width: w,
                height: h,
                origin_x: 0.0,
                origin_y: 20.0,
                cell_x_m: 1.0,
                cell_y_m: 1.0,
                nodata: None,
            },
            ContourParams::default(), // interval=1.0, base=0.0, smooth=9, tolerance_deg=10.0
            || false,
        )
        .expect("contours")
        .expect("not cancelled");
        assert!(!lines.is_empty(), "expected closed hilltop contour rings");
        let ring_5m = lines
            .iter()
            .find(|l| (l.elevation_m - 5.0).abs() < 1e-6)
            .expect("5m contour ring");
        assert!(
            ring_5m.points.len() >= 8,
            "closed ring must not collapse: len={}",
            ring_5m.points.len()
        );
        assert_eq!(
            quantize_pt(ring_5m.points[0]),
            quantize_pt(*ring_5m.points.last().unwrap()),
            "5m contour must remain a closed ring"
        );
    }
}
