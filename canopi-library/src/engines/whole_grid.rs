//! Bounded whole-grid lane admission, explicit job state machine, and
//! window-by-window scratch staging (ADR 0023, ADR 0030, H1).
//!
//! No `std::fs` or Tauri dependency; builds for both native and
//! `wasm32-unknown-unknown`.

use canopi_types::analysis_registry::DESKTOP_MAX_WHOLE_GRID_CELLS;

use crate::error::LibraryFailure;

/// Default Web Edition whole-grid cell budget (configurable per ADR 0030).
pub const DEFAULT_WEB_MAX_WHOLE_GRID_CELLS: u64 = 4_000_000;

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

/// Explicit state machine for a bounded whole-grid analysis job.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WholeGridStage {
    /// Grid admitted within cell budget; no scratch written yet.
    Admitted,
    /// Staging input windows into scratch storage.
    Staging {
        /// Rows staged so far.
        rows_staged: usize,
        /// Total rows expected.
        total_rows: usize,
    },
    /// Running the whole-grid algorithm.
    Running,
    /// Canonicalising and validating output geometry/properties.
    Canonicalising,
    /// Published atomically to `assets/<sha256>/`.
    Published,
    /// Failed; scratch must be cleaned up.
    Failed,
    /// Cancelled via caller abort; scratch must be cleaned up.
    Cancelled,
}

/// Sink for window-by-window scratch staging so callers never buffer a full raster in RAM.
pub trait WindowedScratchSink {
    /// Writes a contiguous strip of `row_count` rows starting at `row_offset`.
    fn write_row_window(
        &mut self,
        row_offset: usize,
        row_count: usize,
        values: &[f32],
    ) -> Result<(), LibraryFailure>;

    /// Cleans up scratch storage on failure, cancellation, or completion.
    fn cleanup(&mut self) -> Result<(), LibraryFailure>;
}

/// Grid dimensions, strip height, and cell budget for windowed whole-grid staging.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct WholeGridWindowSpec {
    /// Grid width in cells.
    pub width: usize,
    /// Grid height in cells.
    pub height: usize,
    /// Number of rows staged per window (`>= 1`).
    pub window_rows: usize,
    /// Desktop or Web cell budget.
    pub budget: WholeGridBudget,
}

/// Stages a grid into `sink` one row-window at a time, driving [`WholeGridStage`]
/// transitions through `on_stage` and cleaning up scratch on any error or cancellation.
pub fn stage_windows<F>(
    spec: WholeGridWindowSpec,
    sink: &mut dyn WindowedScratchSink,
    mut read_window: F,
    mut is_cancelled: impl FnMut() -> bool,
    mut on_stage: impl FnMut(WholeGridStage),
) -> Result<WholeGridStage, LibraryFailure>
where
    F: FnMut(usize, usize) -> Result<Vec<f32>, LibraryFailure>,
{
    let WholeGridWindowSpec {
        width,
        height,
        window_rows,
        budget,
    } = spec;
    if let Err(err) = admit_whole_grid(width, height, budget) {
        on_stage(WholeGridStage::Failed);
        return Err(err);
    }
    on_stage(WholeGridStage::Admitted);
    let step = window_rows.max(1);
    let mut row = 0;
    while row < height {
        if is_cancelled() {
            let _ = sink.cleanup();
            on_stage(WholeGridStage::Cancelled);
            return Ok(WholeGridStage::Cancelled);
        }
        let count = step.min(height - row);
        let values = match read_window(row, count) {
            Ok(v) => v,
            Err(err) => {
                let _ = sink.cleanup();
                on_stage(WholeGridStage::Failed);
                return Err(err);
            }
        };
        if values.len() != width.saturating_mul(count) {
            let _ = sink.cleanup();
            on_stage(WholeGridStage::Failed);
            return Err(LibraryFailure::Io {
                reason: format!(
                    "window length mismatch at row {row}: expected {}, got {}",
                    width.saturating_mul(count),
                    values.len()
                ),
            });
        }
        if let Err(err) = sink.write_row_window(row, count, &values) {
            let _ = sink.cleanup();
            on_stage(WholeGridStage::Failed);
            return Err(err);
        }
        row += count;
        on_stage(WholeGridStage::Staging {
            rows_staged: row,
            total_rows: height,
        });
    }
    on_stage(WholeGridStage::Running);
    Ok(WholeGridStage::Running)
}

/// Runs a complete bounded whole-grid lifecycle (`Admitted -> Staging -> Running ->
/// Canonicalising -> Published | Cancelled | Failed`), notifying `on_stage` on every step.
pub fn run_whole_grid_lifecycle<T, S, R, C, P>(
    spec: WholeGridWindowSpec,
    sink: &mut dyn WindowedScratchSink,
    read_window: S,
    mut is_cancelled: impl FnMut() -> bool,
    mut on_stage: impl FnMut(WholeGridStage),
    run_engine: R,
    canonicalise_and_publish: (C, P),
) -> Result<Option<T>, LibraryFailure>
where
    S: FnMut(usize, usize) -> Result<Vec<f32>, LibraryFailure>,
    R: FnOnce() -> Result<Option<Vec<u8>>, LibraryFailure>,
    C: FnOnce(Vec<u8>) -> Result<Vec<u8>, LibraryFailure>,
    P: FnOnce(&[u8]) -> Result<T, LibraryFailure>,
{
    let (canonicalise, publish) = canonicalise_and_publish;
    let stage = stage_windows(spec, sink, read_window, &mut is_cancelled, &mut on_stage)?;
    if stage == WholeGridStage::Cancelled {
        return Ok(None);
    }
    let raw = match run_engine() {
        Ok(Some(data)) => data,
        Ok(None) => {
            let _ = sink.cleanup();
            on_stage(WholeGridStage::Cancelled);
            return Ok(None);
        }
        Err(err) => {
            let _ = sink.cleanup();
            on_stage(WholeGridStage::Failed);
            return Err(err);
        }
    };
    on_stage(WholeGridStage::Canonicalising);
    let canonical = match canonicalise(raw) {
        Ok(bytes) => bytes,
        Err(err) => {
            let _ = sink.cleanup();
            on_stage(WholeGridStage::Failed);
            return Err(err);
        }
    };
    let published = match publish(&canonical) {
        Ok(out) => out,
        Err(err) => {
            let _ = sink.cleanup();
            on_stage(WholeGridStage::Failed);
            return Err(err);
        }
    };
    let _ = sink.cleanup();
    on_stage(WholeGridStage::Published);
    Ok(Some(published))
}

#[cfg(test)]
mod tests {
    use super::*;

    struct CountingSink {
        windows: usize,
        cleaned: bool,
    }

    impl WindowedScratchSink for CountingSink {
        fn write_row_window(
            &mut self,
            _row_offset: usize,
            _row_count: usize,
            _values: &[f32],
        ) -> Result<(), LibraryFailure> {
            self.windows += 1;
            Ok(())
        }

        fn cleanup(&mut self) -> Result<(), LibraryFailure> {
            self.cleaned = true;
            Ok(())
        }
    }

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

    #[test]
    fn windowed_staging_cleans_up_on_cancellation() {
        let mut sink = CountingSink {
            windows: 0,
            cleaned: false,
        };
        let mut stages = Vec::new();
        let reads = std::cell::Cell::new(0usize);
        let stage = stage_windows(
            WholeGridWindowSpec {
                width: 4,
                height: 6,
                window_rows: 2,
                budget: WholeGridBudget::desktop(),
            },
            &mut sink,
            |_row, count| {
                reads.set(reads.get() + 1);
                Ok(vec![0.0; 4 * count])
            },
            || reads.get() >= 1,
            |s| stages.push(s),
        )
        .expect("cancellation returns Cancelled stage");
        assert_eq!(stage, WholeGridStage::Cancelled);
        assert_eq!(sink.windows, 1);
        assert!(sink.cleaned);
        assert_eq!(
            stages,
            vec![
                WholeGridStage::Admitted,
                WholeGridStage::Staging {
                    rows_staged: 2,
                    total_rows: 6
                },
                WholeGridStage::Cancelled
            ]
        );
    }

    #[test]
    fn lifecycle_drives_all_stages_to_published() {
        let mut sink = CountingSink {
            windows: 0,
            cleaned: false,
        };
        let mut stages = Vec::new();
        let out = run_whole_grid_lifecycle(
            WholeGridWindowSpec {
                width: 2,
                height: 4,
                window_rows: 2,
                budget: WholeGridBudget::desktop(),
            },
            &mut sink,
            |_row, count| Ok(vec![1.0; 2 * count]),
            || false,
            |s| stages.push(s),
            || Ok(Some(b"raw".to_vec())),
            (Ok, |bytes: &[u8]| Ok(bytes.len())),
        )
        .expect("lifecycle ok");
        assert_eq!(out, Some(3));
        assert!(sink.cleaned);
        assert_eq!(
            stages,
            vec![
                WholeGridStage::Admitted,
                WholeGridStage::Staging {
                    rows_staged: 2,
                    total_rows: 4
                },
                WholeGridStage::Staging {
                    rows_staged: 4,
                    total_rows: 4
                },
                WholeGridStage::Running,
                WholeGridStage::Canonicalising,
                WholeGridStage::Published,
            ]
        );
    }
}
