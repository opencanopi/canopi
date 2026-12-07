//! Managed filesystem layout for the LiDAR library.
//!
//! The library owns immutable originals, prepared numeric rasters, analysis
//! outputs and the bounded display cache under the app data directory. The
//! `.canopi` document never references these paths.
//!
//! Capacity is checked here rather than guessed: preparing a bounded raster
//! derivative and writing new numeric outputs both need measurable free space,
//! and a platform that cannot report it fails with a named reason instead of
//! risking a half-written result.

use std::path::{Path, PathBuf};

/// Catalogue file name inside the library root.
pub const CATALOGUE_FILE: &str = "lidar-library.sqlite";

/// Directory under the library root that keeps catalogues set aside (`recovery.rs`).
pub const SET_ASIDE_DIR: &str = "lidar-library.set-aside";

/// The derived record beside each original (`source_meta.rs`).
pub const META_FILE: &str = "meta.json";

/// Name prefix of an analysis job's scratch directory; the rest is its job id.
pub const ANALYSIS_SCRATCH_PREFIX: &str = "scratch-analysis-";

/// Managed library root under the app data directory.
pub fn library_root(app_data_dir: &Path) -> PathBuf {
    app_data_dir.join("lidar")
}

#[derive(Debug, Clone)]
pub struct LidarPaths {
    root: PathBuf,
}

impl LidarPaths {
    /// The layout under `app_data_dir`, creating nothing: what a library over a
    /// newer catalogue reads through, since it writes no directory (2.1-M488).
    pub fn locate(app_data_dir: &Path) -> Self {
        Self {
            root: library_root(app_data_dir),
        }
    }

    /// The layout under `app_data_dir`, every managed directory created.
    pub fn open(app_data_dir: &Path) -> Result<Self, String> {
        let root = library_root(app_data_dir);
        for dir in [
            root.clone(),
            self_sources_dir(&root),
            self_prepared_dir(&root),
            root.join("display-cog"),
            root.join("display-cog-staging"),
            root.join("display-vector"),
            root.join("assets"),
            root.join("jobs"),
            root.join("engine-logs"),
        ] {
            std::fs::create_dir_all(&dir)
                .map_err(|e| format!("Failed to create LiDAR dir {}: {e}", dir.display()))?;
        }
        Ok(Self { root })
    }

    pub fn catalogue_path(&self) -> PathBuf {
        self.root.join(CATALOGUE_FILE)
    }

    /// Library root. Catalogue asset references stay relative to it, so a
    /// moved library stays readable.
    pub fn root(&self) -> &Path {
        &self.root
    }

    pub fn display_cache_path(&self) -> PathBuf {
        self.root.join("lidar-display-cache.sqlite")
    }

    /// Content-addressed immutable resolved/quality COG assets.
    pub fn asset_dir(&self, sha256: &str) -> PathBuf {
        self.root.join("assets").join(sha256)
    }

    /// One immutable COG asset by digest: a retained source, a resolved
    /// generation chunk or an analysis quality chunk.
    pub fn asset_cog(&self, sha256: &str) -> PathBuf {
        self.asset_dir(sha256).join("cog.tif")
    }

    /// Immutable imported originals: `sources/<sha256>/original`.
    ///
    /// A retained source COG is not stored here: it is content-addressed under
    /// `assets/<sha256>/cog.tif`, so identical content is shared rather than
    /// copied beside the original.
    pub fn source_dir(&self, sha256: &str) -> PathBuf {
        self.root.join("sources").join(sha256)
    }

    pub fn source_original(&self, sha256: &str) -> PathBuf {
        self.source_dir(sha256).join("original")
    }

    /// The derived record beside an original that a catalogue rebuild reads
    /// (`source_meta.rs`).
    pub fn source_meta(&self, sha256: &str) -> PathBuf {
        self.source_dir(sha256).join(META_FILE)
    }

    /// Catalogues an older or corrupt library left behind, kept byte for byte.
    pub fn set_aside_dir(&self) -> PathBuf {
        self.root.join(SET_ASIDE_DIR)
    }

    /// Holds only per-job analysis scratch directories.
    pub fn prepared_dir(&self) -> PathBuf {
        self.root.join("prepared")
    }

    /// One analysis job's scratch; removed when the job settles and swept at
    /// startup if a crash left it.
    pub fn analysis_scratch_dir(&self, job_id: &str) -> PathBuf {
        self.prepared_dir()
            .join(format!("{ANALYSIS_SCRATCH_PREFIX}{job_id}"))
    }

    /// Captured stdout and stderr of running engine children; swept at startup.
    pub fn engine_log_dir(&self) -> PathBuf {
        self.root.join("engine-logs")
    }

    /// Published display derivatives: immutable, content-keyed tiled COGs the
    /// WebView reads through the scoped asset protocol. Regenerable, never
    /// numeric authority.
    pub fn display_cog_dir(&self) -> PathBuf {
        self.root.join("display-cog")
    }

    /// Derivatives being written; outside the asset scope so a partial file is
    /// never readable. A file is renamed into `display_cog_dir` only once complete.
    pub fn display_cog_staging_dir(&self) -> PathBuf {
        self.root.join("display-cog-staging")
    }

    /// Published canonical WGS84 GeoJSON vector display files the WebView reads
    /// through the scoped asset protocol (`$APPDATA/lidar/display-vector/<sha256>.geojson`).
    pub fn display_vector_dir(&self) -> PathBuf {
        self.root.join("display-vector")
    }

    /// One published vector display file by content digest.
    pub fn display_vector_file(&self, sha256: &str) -> PathBuf {
        self.display_vector_dir().join(format!("{sha256}.geojson"))
    }

    pub fn jobs_dir(&self) -> PathBuf {
        self.root.join("jobs")
    }

    /// Per-job scratch directory; removed when the job settles.
    pub fn job_dir(&self, job_id: &str) -> PathBuf {
        self.jobs_dir().join(job_id)
    }
}

/// Fail unless `directory` can hold `required_bytes` more data.
///
/// `what` names the work the requirement belongs to so a failed job reports
/// which output could not be safely written; the folder is never named, since
/// its path can spell out the user's name. An unreadable capacity is an
/// error, never a silent pass: guessing here is what produces truncated
/// numeric outputs.
pub(crate) fn require_free_space(
    directory: &Path,
    required_bytes: u64,
    what: &str,
) -> Result<(), String> {
    let available = available_bytes(directory)?;
    if available < required_bytes {
        return Err(format!(
            "{what} needs at least {} MiB ({required_bytes} bytes) free on the data library's disk, but only {} MiB ({available} bytes) is available",
            required_bytes / (1024 * 1024),
            available / (1024 * 1024),
        ));
    }
    Ok(())
}

/// Free bytes available to this process on the filesystem holding `directory`.
///
/// This is a measurement, not a reservation: another process can consume the
/// space immediately afterwards, so every caller still propagates ordinary
/// write errors and rechecks between bounded writes.
pub(crate) fn available_bytes(directory: &Path) -> Result<u64, String> {
    #[cfg(test)]
    {
        if let Some(available) = capacity_probe::observed() {
            return Ok(available);
        }
    }
    canopi_support::fs_space::available_space(directory)
        .map_err(|error| format!("Cannot verify free space on the data library's disk: {error}"))
}

fn self_sources_dir(root: &Path) -> PathBuf {
    root.join("sources")
}

fn self_prepared_dir(root: &Path) -> PathBuf {
    root.join("prepared")
}

/// Test-only seam for the capacity observation.
///
/// Tests that must exercise a specific budget override the observation for
/// their own thread instead of filling a real filesystem. Only the
/// observation is replaced; the budget decision under test stays production
/// code, and nothing in a production build reads this.
#[cfg(test)]
pub(crate) mod capacity_probe {
    use std::cell::Cell;

    thread_local! {
        static OBSERVED: Cell<Option<u64>> = const { Cell::new(None) };
    }

    pub(crate) fn observed() -> Option<u64> {
        OBSERVED.with(Cell::get)
    }

    pub(crate) fn set(available: Option<u64>) {
        OBSERVED.with(|slot| slot.set(available));
    }

    /// Override the observed capacity until the guard is dropped.
    pub(crate) fn override_available(available: u64) -> Guard {
        set(Some(available));
        Guard
    }

    pub(crate) struct Guard;

    impl Drop for Guard {
        fn drop(&mut self) {
            set(None);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// canopi-bkbh: a free-space refusal names the work and the sizes, never
    /// the folder, whose path can spell out the user's name.
    #[test]
    fn a_free_space_refusal_names_no_directory() {
        let _full = capacity_probe::override_available(1024);
        let directory = Path::new("/home/someone/.local/share/canopi/lidar/display-cog");
        let error = require_free_space(directory, 1 << 30, "The display derivative").unwrap_err();
        assert!(error.contains("The display derivative"), "{error}");
        assert!(!error.contains("/home/someone"), "{error}");
    }
}
