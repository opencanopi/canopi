//! Bounded whole-grid lane admission and shared grid metadata (ADR 0023, ADR 0030, H1).
//!
//! No `std::fs` or Tauri dependency; builds for both native and
//! `wasm32-unknown-unknown`.

use canopi_types::analysis_registry::DESKTOP_MAX_WHOLE_GRID_CELLS;

use crate::error::LibraryFailure;

/// Default Web Edition whole-grid cell budget (configurable per ADR 0030).
pub const DEFAULT_WEB_MAX_WHOLE_GRID_CELLS: u64 = 4_000_000;

/// Grid geometry and NoData metadata shared by whole-grid contour and hydrology engines.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GridMeta {
    /// Grid width in cells.
    pub width: usize,
    /// Grid height in cells.
    pub height: usize,
    /// X coordinate of cell centre `(0, 0)` in the grid's CRS.
    pub origin_x: f64,
    /// Y coordinate of cell centre `(0, 0)` in the grid's CRS (north-up: row increases southward).
    pub origin_y: f64,
    /// Positive cell spacing along X in CRS units (metres for projected grids).
    pub cell_x_m: f64,
    /// Positive cell spacing along Y in CRS units (metres for projected grids).
    pub cell_y_m: f64,
    /// Optional NoData sentinel value (non-finite values are always treated as NoData).
    pub nodata: Option<f32>,
}

impl GridMeta {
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

/// Explicit cell budget for bounded whole-grid execution (zero silent downsampling).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WholeGridBudget {
    /// Maximum admitted cells (`width * height`).
    pub max_cells: u64,
    /// When true, exceeding `max_cells` returns [`LibraryFailure::OverWebLimit`].
    pub is_web: bool,
}

impl WholeGridBudget {
    /// Desktop whole-grid budget (H1: ≤ 25,000,000 cells).
    #[must_use]
    pub const fn desktop() -> Self {
        Self {
            max_cells: DESKTOP_MAX_WHOLE_GRID_CELLS,
            is_web: false,
        }
    }

    /// Web Edition whole-grid budget (ADR 0030: configurable `over_web_limit{limit}`).
    #[must_use]
    pub const fn web(max_cells: u64) -> Self {
        Self {
            max_cells,
            is_web: true,
        }
    }
}

/// Admits a `width x height` grid against `budget` without ever downsampling.
pub fn admit_whole_grid(
    width: usize,
    height: usize,
    budget: WholeGridBudget,
) -> Result<u64, LibraryFailure> {
    let cells = (width as u64).saturating_mul(height as u64);
    if cells > budget.max_cells {
        return Err(if budget.is_web {
            LibraryFailure::OverWebLimit {
                cells,
                limit: budget.max_cells,
            }
        } else {
            LibraryFailure::OverWholeGridLimit {
                cells,
                limit: budget.max_cells,
            }
        });
    }
    Ok(cells)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn desktop_and_web_limits_refuse_without_downsampling() {
        assert_eq!(
            admit_whole_grid(5_000, 5_000, WholeGridBudget::desktop()),
            Ok(25_000_000)
        );
        assert_eq!(
            admit_whole_grid(5_001, 5_000, WholeGridBudget::desktop()),
            Err(LibraryFailure::OverWholeGridLimit {
                cells: 25_005_000,
                limit: 25_000_000,
            })
        );
        assert_eq!(
            admit_whole_grid(
                2_001,
                2_000,
                WholeGridBudget::web(DEFAULT_WEB_MAX_WHOLE_GRID_CELLS)
            ),
            Err(LibraryFailure::OverWebLimit {
                cells: 4_002_000,
                limit: 4_000_000,
            })
        );
    }
}
