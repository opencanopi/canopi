//! Data library file janitor (ADR 0023, ADR 0024, contracts §9; `2.1-M4`).
//!
//! The janitor is the only module in `canopi-library` that deletes managed
//! library files (`rasters/`, `vectors/`, `staging/`). A sweep marks the live
//! set from claimed prefixes (existing items, generations, active jobs, and
//! `writing` claims) and deletes only unclaimed entries.

use std::collections::HashSet;
use std::path::Path;

use crate::error::LibraryFailure;

/// Managed subdirectories under the library root that the janitor sweeps.
pub const MANAGED_DIRS: &[&str] = &["rasters", "vectors", "staging"];

/// Summary of one janitor sweep.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SweepReport {
    /// Number of unclaimed files or directories deleted.
    pub deleted_entries: usize,
    /// Number of claimed entries preserved.
    pub kept_entries: usize,
}

/// Sweeps managed directories under `library_root`, deleting any direct child
/// whose relative path `<dir>/<name>` is not in `claimed_prefixes`.
///
/// Safe to repeat if interrupted at any point; never walks outside
/// [`MANAGED_DIRS`].
pub fn sweep(
    library_root: &Path,
    claimed_prefixes: &HashSet<String>,
) -> Result<SweepReport, LibraryFailure> {
    let mut report = SweepReport::default();

    for dir_name in MANAGED_DIRS {
        let dir_path = library_root.join(dir_name);
        if !dir_path.exists() {
            continue;
        }
        let entries = std::fs::read_dir(&dir_path).map_err(|e| LibraryFailure::Io {
            reason: format!("janitor failed to read {dir_name}: {e}"),
        })?;
        for entry_res in entries {
            let entry = entry_res.map_err(|e| LibraryFailure::Io {
                reason: format!("janitor failed to iterate {dir_name}: {e}"),
            })?;
            let file_name = entry.file_name();
            let rel = format!("{dir_name}/{}", file_name.to_string_lossy());
            if claimed_prefixes.contains(&rel) {
                report.kept_entries += 1;
                continue;
            }
            let path = entry.path();
            if path.is_dir() {
                std::fs::remove_dir_all(&path).map_err(|e| LibraryFailure::Io {
                    reason: format!("janitor failed to remove directory {rel}: {e}"),
                })?;
            } else {
                std::fs::remove_file(&path).map_err(|e| LibraryFailure::Io {
                    reason: format!("janitor failed to remove file {rel}: {e}"),
                })?;
            }
            report.deleted_entries += 1;
        }
    }

    Ok(report)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sweep_interleaved_with_writers_keeps_claimed_and_deletes_orphans() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();

        // Simulate active writers: one live raster, one writing staging dir, one orphan raster, one orphan vector.
        std::fs::create_dir_all(root.join("rasters/lyr-live")).unwrap();
        std::fs::write(root.join("rasters/lyr-live/data.tif"), b"live").unwrap();
        std::fs::create_dir_all(root.join("rasters/lyr-orphan")).unwrap();
        std::fs::write(root.join("rasters/lyr-orphan/data.tif"), b"orphan").unwrap();
        std::fs::create_dir_all(root.join("staging/job-writing")).unwrap();
        std::fs::write(root.join("staging/job-writing/part.tmp"), b"writing").unwrap();
        std::fs::create_dir_all(root.join("vectors")).unwrap();
        std::fs::write(root.join("vectors/vec-orphan.geojson"), b"{}").unwrap();

        let mut claimed = HashSet::new();
        claimed.insert("rasters/lyr-live".to_string());
        claimed.insert("staging/job-writing".to_string());

        let first = sweep(root, &claimed).unwrap();
        assert_eq!(first.kept_entries, 2);
        assert_eq!(first.deleted_entries, 2);
        assert!(root.join("rasters/lyr-live/data.tif").exists());
        assert!(root.join("staging/job-writing/part.tmp").exists());
        assert!(!root.join("rasters/lyr-orphan").exists());
        assert!(!root.join("vectors/vec-orphan.geojson").exists());

        // Post-crash recovery drops the writing claim; second sweep cleans it up.
        claimed.remove("staging/job-writing");
        let second = sweep(root, &claimed).unwrap();
        assert_eq!(second.kept_entries, 1);
        assert_eq!(second.deleted_entries, 1);
        assert!(!root.join("staging/job-writing").exists());
    }
}
