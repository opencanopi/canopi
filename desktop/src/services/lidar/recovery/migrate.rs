//! Library catalogue file migration runner (`2.1-M21`, ADR 0026).

use std::path::{Path, PathBuf};

use canopi_types::health::StoreId;
use canopi_types::store_chain::{Chain, LIBRARY_CATALOGUE_CHAIN, LIBRARY_CATALOGUE_FLOOR, Step};

fn migrate_v25_to_v26(path: PathBuf) -> Result<PathBuf, String> {
    canopi_library::repository::migrate::migrate_file_v25_to_v26(&path)
        .map_err(|e| format!("Failed to migrate library catalogue v25 -> v26: {e}"))?;
    Ok(path)
}

const FILE_STEPS: &[Step<PathBuf, String>] = &[Step {
    from: 25,
    run: migrate_v25_to_v26,
}];

const FILE_CHAIN: Chain<'static, PathBuf, String> = Chain {
    store: StoreId::LibraryCatalogue,
    floor: LIBRARY_CATALOGUE_FLOOR.min_readable,
    steps: FILE_STEPS,
    reads_newer_up_to: LIBRARY_CATALOGUE_FLOOR.max_readable,
};

const _: () = {
    assert!(
        FILE_CHAIN.floor == LIBRARY_CATALOGUE_CHAIN.floor,
        "LIBRARY_CATALOGUE_CHAIN floor drift"
    );
    assert!(
        FILE_CHAIN.steps.len() == LIBRARY_CATALOGUE_CHAIN.steps.len(),
        "LIBRARY_CATALOGUE_CHAIN step count drift"
    );
    let mut i = 0;
    while i < FILE_CHAIN.steps.len() {
        assert!(
            FILE_CHAIN.steps[i].from == LIBRARY_CATALOGUE_CHAIN.steps[i].from,
            "LIBRARY_CATALOGUE_CHAIN step version drift"
        );
        i += 1;
    }
};

/// Migrates `path` durably from `from_version` to `LIBRARY_CATALOGUE_FLOOR.current`.
pub(crate) fn migrate_catalogue(path: &Path, from_version: i32) -> Result<(), String> {
    FILE_CHAIN
        .run(Some(from_version as u32), path.to_path_buf())
        .map(|_| ())
        .map_err(|e| format!("Library catalogue migration failed: {e:?}"))
}

#[cfg(test)]
mod tests {
    use super::super::*;

    #[test]
    fn opening_a_v25_catalogue_migrates_durably_to_v26_and_drops_legacy_tables() {
        let root = crate::test_scratch::TestScratch::new("lidar-migrate-v25-v26");
        let paths = LidarPaths::open(&root).unwrap();
        let fixture = include_str!("../../../test_fixtures/frozen/catalogue-25-probe.sql");
        {
            let conn = Connection::open(paths.catalogue_path()).unwrap();
            conn.execute_batch(fixture).unwrap();
        }
        assert_eq!(
            inspect(&paths.catalogue_path()),
            CatalogueState::Migratable(25)
        );

        let library = super::super::super::LidarLibrary::open(&root).unwrap();
        assert_eq!(library.open_status(), &LibraryOpenStatus::Ready);
        assert_eq!(
            catalogue::stored_version(&paths.catalogue_path()).unwrap(),
            Some(26)
        );
        let conn = library.catalogue().unwrap();
        let item_count: i64 = conn
            .query_row("SELECT COUNT(*) FROM library_items", [], |r| r.get(0))
            .unwrap();
        assert!(item_count >= 1, "migrated items live in library_items");
        let legacy_tables: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sqlite_master WHERE type = 'table' AND name IN (
                    'lidar_source_layers', 'lidar_import_jobs', 'lidar_analysis_definitions',
                    'lidar_derived_items', 'lidar_analysis_jobs'
                )",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            legacy_tables, 0,
            "legacy v25 tables are dropped after v26 migration"
        );
    }

    #[test]
    fn just_imported_item_survives_restart_without_being_swept_while_unclaimed_staging_is_swept() {
        let root = crate::test_scratch::TestScratch::new("lidar-janitor-survives-restart");
        let library = super::super::super::LidarLibrary::open(&root).unwrap();
        let layer_id = library
            .create_layer(
                "Orchard DEM",
                super::super::super::RasterQuantity::GroundElevation,
                None,
                false,
            )
            .unwrap();
        let library_root = library.inner.paths.root().to_path_buf();
        let claimed_dir = library_root.join("rasters").join(&layer_id);
        let unclaimed_raster = library_root.join("rasters").join("lyr-orphan");
        let unclaimed_staging = library_root.join("staging").join("job-orphan");
        std::fs::create_dir_all(&claimed_dir).unwrap();
        std::fs::write(claimed_dir.join("data.tif"), b"dem").unwrap();
        std::fs::create_dir_all(&unclaimed_raster).unwrap();
        std::fs::write(unclaimed_raster.join("orphan.tif"), b"junk").unwrap();
        std::fs::create_dir_all(&unclaimed_staging).unwrap();
        std::fs::write(unclaimed_staging.join("tmp.tif"), b"tmp").unwrap();
        drop(library);

        let reopened = super::super::super::LidarLibrary::open(&root).unwrap();
        assert_eq!(reopened.open_status(), &LibraryOpenStatus::Ready);
        assert!(
            claimed_dir.exists(),
            "claimed item dir survives restart sweep"
        );
        assert!(!unclaimed_raster.exists(), "unclaimed raster dir is swept");
        assert!(
            !unclaimed_staging.exists(),
            "unclaimed staging dir is swept"
        );
    }
}
