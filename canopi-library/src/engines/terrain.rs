//! Windowed terrain analysis engines: Slope, Aspect, and Frost pockets
//! (ADR 0023, contracts §7; `2.1-Q65`, `2.1-M44`, `canopi-h90p.9.4`).
//!
//! All algorithms are pure-Rust, single-threaded, and wasm32-compatible,
//! operating on row-major `f32` windows (`NaN` = nodata) with explicit halo
//! cropping so chunked execution matches whole-grid output bit-for-bit.

/// Output unit for [`slope_window`].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SlopeUnit {
    /// Slope angle in degrees (`0..90`).
    Degrees,
    /// Rise-over-run percentage (`0..inf`).
    Percent,
}

/// Flat-terrain sentinel for [`aspect_window`] (contracts §7 Display recipe).
pub const ASPECT_FLAT_SENTINEL: f32 = -1.0;

/// Stable version of the in-process windowed terrain kernels; bump only when
/// kernel outputs change.
pub const TERRAIN_KERNEL_VERSION: &str = "1";

/// Stable revision tag of the in-process windowed terrain kernels.
pub const TERRAIN_KERNEL_REVISION: &str = "windowed-v1";

/// Maximum halo supported by windowed terrain kernels (contracts §7).
pub const MAX_TERRAIN_HALO: usize = 8;

/// Computes Florinsky's (2009) 5×5 third-order polynomial gradient `(dz/dx, dz/dy)`
/// at `(x, y)` in a row-major elevation buffer (`width × height`).
///
/// Returns `None` when the center cell itself is non-finite. Missing, out-of-bounds,
/// or non-finite neighbours substitute the valid center value, matching GeoLibre's
/// 5×5 `slope` stencil and border behaviour (`canopi-yw3op`).
fn florinsky_5x5_gradient(
    dem: &[f32],
    width: usize,
    height: usize,
    x: usize,
    y: usize,
    cell_x: f64,
    cell_y: f64,
) -> Option<(f64, f64)> {
    let center = f64::from(*dem.get(y * width + x)?);
    if !center.is_finite() {
        return None;
    }
    let at = |dx: isize, dy: isize| -> f64 {
        let nx = x as isize + dx;
        let ny = y as isize + dy;
        if nx < 0 || ny < 0 || nx >= width as isize || ny >= height as isize {
            return center;
        }
        let v = f64::from(dem[ny as usize * width + nx as usize]);
        if v.is_finite() { v } else { center }
    };

    let dz_dx = (44.0 * (at(1, -2) - at(-1, -2) + at(1, 2) - at(-1, 2))
        - 31.0 * (at(2, -2) - at(-2, -2) + at(2, 2) - at(-2, 2))
        + 62.0 * (at(1, -1) - at(-1, -1) + at(1, 1) - at(-1, 1))
        + 5.0 * (at(2, -1) - at(-2, -1) + at(2, 1) - at(-2, 1))
        + 68.0 * (at(1, 0) - at(-1, 0))
        + 17.0 * (at(2, 0) - at(-2, 0)))
        / (420.0 * cell_x);

    let dz_dy = (44.0 * (at(-2, 1) - at(-2, -1) + at(2, 1) - at(2, -1))
        - 31.0 * (at(-2, 2) - at(-2, -2) + at(2, 2) - at(2, -2))
        + 62.0 * (at(-1, 1) - at(-1, -1) + at(1, 1) - at(1, -1))
        + 5.0 * (at(-1, 2) - at(-1, -2) + at(1, 2) - at(1, -2))
        + 68.0 * (at(0, 1) - at(0, -1))
        + 17.0 * (at(0, 2) - at(0, -2)))
        / (420.0 * cell_y);

    Some((dz_dx, dz_dy))
}

/// Computes terrain slope over a window (`width × height`) using Florinsky's 5×5
/// gradient (halo = 2; `canopi-yw3op`). Non-finite center cells yield `f32::NAN`;
/// missing/border neighbours substitute the valid center.
#[must_use]
pub fn slope_window(
    dem: &[f32],
    width: usize,
    height: usize,
    cell_x: f64,
    cell_y: f64,
    unit: SlopeUnit,
) -> Vec<f32> {
    let mut out = vec![f32::NAN; width * height];
    for y in 0..height {
        for x in 0..width {
            if let Some((dz_dx, dz_dy)) =
                florinsky_5x5_gradient(dem, width, height, x, y, cell_x, cell_y)
            {
                let rise_run = dz_dx.hypot(dz_dy);
                let val = match unit {
                    SlopeUnit::Degrees => rise_run.atan().to_degrees(),
                    SlopeUnit::Percent => rise_run * 100.0,
                };
                out[y * width + x] = val as f32;
            }
        }
    }
    out
}

/// Computes terrain aspect in clockwise degrees from north (`0..360`) over a
/// window (`width × height`) using Florinsky's 5×5 gradient (halo = 2;
/// `canopi-h90p.9.4`, `canopi-yw3op`).
///
/// Flat cells (`dz/dx == 0 && dz/dy == 0`) emit [`ASPECT_FLAT_SENTINEL`] (`-1.0`).
#[must_use]
pub fn aspect_window(
    dem: &[f32],
    width: usize,
    height: usize,
    cell_x: f64,
    cell_y: f64,
) -> Vec<f32> {
    let mut out = vec![f32::NAN; width * height];
    for y in 0..height {
        for x in 0..width {
            if let Some((dz_dx, dz_dy)) =
                florinsky_5x5_gradient(dem, width, height, x, y, cell_x, cell_y)
            {
                if dz_dx == 0.0 && dz_dy == 0.0 {
                    out[y * width + x] = ASPECT_FLAT_SENTINEL;
                } else {
                    let mut deg = (-dz_dx).atan2(-dz_dy).to_degrees();
                    if deg < 0.0 {
                        deg += 360.0;
                    }
                    out[y * width + x] = deg as f32;
                }
            }
        }
    }
    out
}

/// Computes a windowed frost-pocket indicator (`2.1-Q65`, `2.1-M44`): local
/// depression depth (metres below the local neighbourhood mean, clamped to
/// `>= 0.0`) over a square window of radius `radius` (`1..=MAX_TERRAIN_HALO`).
#[must_use]
pub fn frost_pockets_window(dem: &[f32], width: usize, height: usize, radius: usize) -> Vec<f32> {
    let r = radius.clamp(1, MAX_TERRAIN_HALO);
    let mut out = vec![f32::NAN; width * height];
    for y in 0..height {
        for x in 0..width {
            if x < r || y < r || x + r >= width || y + r >= height {
                continue;
            }
            let center = f64::from(dem[y * width + x]);
            if !center.is_finite() {
                continue;
            }
            let mut sum = 0.0_f64;
            let mut count = 0usize;
            for ny in (y - r)..=(y + r) {
                for nx in (x - r)..=(x + r) {
                    if nx == x && ny == y {
                        continue;
                    }
                    let v = f64::from(dem[ny * width + nx]);
                    if v.is_finite() {
                        sum += v;
                        count += 1;
                    }
                }
            }
            if count > 0 {
                let local_mean = sum / (count as f64);
                let depression = (local_mean - center).max(0.0);
                out[y * width + x] = depression as f32;
            }
        }
    }
    out
}

/// Runs a windowed kernel in horizontal strips with explicit `halo` overlap and
/// crops each strip's halo, proving chunked execution equals whole-grid output.
#[must_use]
pub fn run_chunked_rows<F>(
    dem: &[f32],
    width: usize,
    height: usize,
    chunk_rows: usize,
    halo: usize,
    kernel: F,
) -> Vec<f32>
where
    F: Fn(&[f32], usize, usize) -> Vec<f32>,
{
    let step = chunk_rows.max(1);
    let mut out = vec![f32::NAN; width * height];
    let mut y0 = 0;
    while y0 < height {
        let y1 = (y0 + step).min(height);
        let pad_top = y0.saturating_sub(halo);
        let pad_bot = (y1 + halo).min(height);
        let win_h = pad_bot - pad_top;
        let slice = &dem[pad_top * width..pad_bot * width];
        let win_out = kernel(slice, width, win_h);
        for y in y0..y1 {
            let src_y = y - pad_top;
            let src_row = &win_out[src_y * width..(src_y + 1) * width];
            let dst_row = &mut out[y * width..(y + 1) * width];
            dst_row.copy_from_slice(src_row);
        }
        y0 = y1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn assert_rasters_equal(a: &[f32], b: &[f32]) {
        assert_eq!(a.len(), b.len());
        for (idx, (&va, &vb)) in a.iter().zip(b.iter()).enumerate() {
            if va.is_nan() && vb.is_nan() {
                continue;
            }
            assert!(
                (va - vb).abs() <= 1e-5,
                "mismatch at cell {idx}: {va} vs {vb}"
            );
        }
    }

    #[test]
    fn slope_matches_45_degree_plane_and_chunked_equals_whole_grid() {
        let (w, h) = (10, 10);
        let mut dem = vec![0.0_f32; w * h];
        for y in 0..h {
            for x in 0..w {
                dem[y * w + x] = x as f32;
            }
        }
        let deg = slope_window(&dem, w, h, 1.0, 1.0, SlopeUnit::Degrees);
        let pct = slope_window(&dem, w, h, 1.0, 1.0, SlopeUnit::Percent);
        assert!((deg[5 * w + 5] - 45.0).abs() < 1e-4);
        assert!((pct[5 * w + 5] - 100.0).abs() < 1e-4);

        let chunked = run_chunked_rows(&dem, w, h, 3, 2, |s, cw, ch| {
            slope_window(s, cw, ch, 1.0, 1.0, SlopeUnit::Degrees)
        });
        assert_rasters_equal(&deg, &chunked);
        // Border cells with valid center substitute the center for missing neighbours (never NaN).
        assert!(deg[0].is_finite());
    }

    #[test]
    fn aspect_cardinal_directions_flat_sentinel_and_chunked_parity() {
        let (w, h) = (8, 8);
        let flat = vec![10.0_f32; w * h];
        let flat_aspect = aspect_window(&flat, w, h, 1.0, 1.0);
        assert_eq!(flat_aspect[4 * w + 4], ASPECT_FLAT_SENTINEL);

        let mut east = vec![0.0_f32; w * h];
        for y in 0..h {
            for x in 0..w {
                east[y * w + x] = -(x as f32);
            }
        }
        let east_aspect = aspect_window(&east, w, h, 1.0, 1.0);
        assert!((east_aspect[4 * w + 4] - 90.0).abs() < 1e-4);

        let chunked = run_chunked_rows(&east, w, h, 3, 2, |s, cw, ch| {
            aspect_window(s, cw, ch, 1.0, 1.0)
        });
        assert_rasters_equal(&east_aspect, &chunked);
    }

    #[test]
    fn frost_pockets_detects_depression_and_chunked_equals_whole_grid() {
        let (w, h) = (9, 9);
        let mut dem = vec![100.0_f32; w * h];
        dem[4 * w + 4] = 95.0;
        let whole = frost_pockets_window(&dem, w, h, 2);
        assert!((whole[4 * w + 4] - 5.0).abs() < 1e-4);
        assert_eq!(whole[2 * w + 2], 0.0);

        let chunked = run_chunked_rows(&dem, w, h, 3, 2, |s, cw, ch| {
            frost_pockets_window(s, cw, ch, 2)
        });
        assert_rasters_equal(&whole, &chunked);
    }
}
