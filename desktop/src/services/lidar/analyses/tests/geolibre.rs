//! The lidar-native lane: the pinned GeoLibre CLI on Rust-engine fixtures
//! (ignored unless `CANOPI_GEOLIBRE_BIN` is set).

use super::*;

/// A published slope is readable through the sampler in the units it was
/// computed in. The plane rises one metre per metre, so its slope is 45° and
/// 100 % wherever it has neighbours.
#[test]
fn the_sampler_reads_a_published_slope_in_both_units() {
    let root = scratch_root("inspection");
    let library = LidarLibrary::open(&root).unwrap();
    let layer_id = plane_layer(&library, &root, 16, 16);
    let mut observed = Vec::new();
    for (unit, expected) in [("degrees", 45.0_f64), ("percent", 100.0_f64)] {
        let receipt = run_slope(&library, &layer_id, unit, None);
        let item_id = &receipt.item_ids[0];
        let generation_id = catalogue::derived_head(&library.catalogue().unwrap(), item_id)
            .unwrap()
            .unwrap()
            .id;
        let read = values(
            &sample(
                &library,
                vec![target(LibraryItemRole::Derived, item_id, &generation_id)],
                vec![point(5.5, 16.0 - 5.5)],
            )[0],
        );
        let value = read[0].unwrap_or_else(|| panic!("cell (5, 5) must hold a slope"));
        assert!((value - expected).abs() < 0.5, "{unit}: {value}");
        observed.push(value);
    }
    assert!((observed[1] - 100.0 * observed[0].to_radians().tan()).abs() < 0.5);
    drop(library);
    let _ = std::fs::remove_dir_all(root);
}

/// `terrain.slope@1` runs the pinned CLI window by window: it matches the
/// analytic surface on both sides of a 1024-cell chunk seam, keeps NoData
/// centres invalid, marks quality only where the whole 5×5 input was valid,
/// records what ran, and a second analysis is a separate result.
#[test]
#[expect(
    clippy::too_many_lines,
    reason = "ratcheted before 2.1-M188; split when this function next changes"
)]
fn geolibre_slope_matches_the_analytic_surface_across_a_chunk_seam() {
    let root = scratch_root("seam");
    let library = LidarLibrary::open(&root).unwrap();
    let (width, height) = (1040u32, 12u32);
    let layer_id = import_layer(&library, &[curved_member(&root, width, height, 600..603)]);
    let degrees = run_slope(&library, &layer_id, "degrees", Some("Steepness"));
    let read = |item: &str| {
        let half = width / 2;
        let left = result_window(
            &library,
            item,
            generation::LatticeWindow {
                x: 0,
                y: 0,
                width: half,
                height,
            },
        );
        let right = result_window(
            &library,
            item,
            generation::LatticeWindow {
                x: i64::from(half),
                y: 0,
                width: half,
                height,
            },
        );
        let join = |l: &[u8], r: &[u8]| -> Vec<u8> {
            (0..height as usize)
                .flat_map(|row| {
                    let span = row * half as usize..(row + 1) * half as usize;
                    l[span.clone()]
                        .iter()
                        .chain(&r[span])
                        .copied()
                        .collect::<Vec<_>>()
                })
                .collect()
        };
        let values: Vec<f32> = (0..height as usize)
            .flat_map(|row| {
                let span = row * half as usize..(row + 1) * half as usize;
                left.0[span.clone()]
                    .iter()
                    .chain(&right.0[span])
                    .copied()
                    .collect::<Vec<_>>()
            })
            .collect();
        (values, join(&left.1, &right.1), join(&left.2, &right.2))
    };
    let (values, valid, quality) = read(&degrees.item_ids[0]);
    let near_hole = |x: u32, y: u32| (598..605).contains(&x) && y < 5;
    let mut compared = 0usize;
    for y in 0..height {
        for x in 0..width {
            let index = (y * width + x) as usize;
            if (600..603).contains(&x) && y < 3 {
                assert_eq!(valid[index], 0, "a NoData centre stays invalid at {x},{y}");
                continue;
            }
            assert_eq!(valid[index], 1, "a valid centre has a value at {x},{y}");
            let interior = (2..height - 2).contains(&y) && (2..width - 2).contains(&x);
            let expected_quality = interior && !near_hole(x, y);
            assert_eq!(
                quality[index],
                u8::from(expected_quality),
                "quality at {x},{y}"
            );
            if expected_quality {
                let expected = curved_gradient(f64::from(x), f64::from(y))
                    .atan()
                    .to_degrees();
                let error = (f64::from(values[index]) - expected).abs();
                assert!(error < 0.01, "{x},{y}: {} vs {expected}", values[index]);
                compared += 1;
            }
        }
    }
    assert!(
        compared > 8_000,
        "the comparison covers the surface ({compared} cells)"
    );
    for x in 1020..1028 {
        assert_eq!(
            quality[(5 * width + x) as usize],
            1,
            "the seam at {x} is interior"
        );
    }

    let snapshot = library.library_snapshot().unwrap();
    let published = summary(&snapshot.items, &degrees.item_ids[0]);
    let provenance = published.provenance.as_ref().unwrap();
    assert_eq!(
        (provenance.analysis_id.as_str(), provenance.recipe_version),
        ("terrain.slope", 1)
    );
    let tool = provenance.tool.as_ref().expect("the tool is recorded");
    assert_eq!(tool.engine, "canopi-library-terrain", "{tool:?}");
    assert_eq!(
        tool.version,
        canopi_library::engines::terrain::TERRAIN_KERNEL_VERSION
    );
    assert_eq!(
        tool.revision,
        canopi_library::engines::terrain::TERRAIN_KERNEL_REVISION
    );
    assert_eq!(tool.tools, ["slope"]);
    assert_eq!(published.freshness, Freshness::Current);

    let percent = run_slope(&library, &layer_id, "percent", Some("Steepness"));
    assert_ne!(
        percent.item_ids, degrees.item_ids,
        "a second analysis is a separate result"
    );
    let (values, _, _) = read(&percent.item_ids[0]);
    let (x, y) = (1024u32, 6u32);
    let expected = 100.0 * curved_gradient(f64::from(x), f64::from(y));
    let got = f64::from(values[(y * width + x) as usize]);
    assert!((got - expected).abs() < 0.05, "percent {got} vs {expected}");
    let snapshot = library.library_snapshot().unwrap();
    assert_eq!(
        snapshot
            .items
            .iter()
            .filter(|item| item.role == LibraryItemRole::Derived && item.generation_id.is_some())
            .count(),
        2,
        "the first result is still there"
    );
    drop(library);
    let _ = std::fs::remove_dir_all(&root);
}

/// Cancelling between blocks of a windowed run aborts immediately, publishes
/// nothing and leaves no scratch behind (canopi-yw3op).
#[test]
fn cancelling_a_windowed_run_between_blocks_publishes_nothing() {
    let root = scratch_root("cancel-between-blocks");
    let library = LidarLibrary::open(&root).unwrap();
    let layer_id = import_layer(&library, &[curved_member(&root, 1040, 12, 600..603)]);
    let receipt = record(&library, &slope_request(&layer_id, "degrees", None));
    let cancel = std::sync::Arc::new(AtomicBool::new(false));
    let reached = std::sync::Arc::new(AtomicBool::new(false));
    let cancel_hook = cancel.clone();
    let reached_hook = reached.clone();
    let _guard = acceptance_hooks::on_block(Box::new(move |_scratch, has_output| {
        assert!(
            has_output,
            "the cancel must follow completed block 0 output"
        );
        reached_hook.store(true, std::sync::atomic::Ordering::SeqCst);
        cancel_hook.store(true, std::sync::atomic::Ordering::SeqCst);
    }));
    let error =
        run_job(&library, &receipt.job_id, &cancel).expect_err("a cancelled run does not publish");
    assert_eq!(error, "cancelled");
    assert!(reached.load(std::sync::atomic::Ordering::SeqCst));
    assert_eq!(
        count(&library, "SELECT COUNT(*) FROM lidar_derived_heads"),
        0
    );
    assert_eq!(
        count(&library, "SELECT COUNT(*) FROM lidar_derived_generations"),
        0
    );
    assert!(
        !library
            .inner
            .paths
            .analysis_scratch_dir(&receipt.job_id)
            .exists()
    );
    drop(library);
    let _ = std::fs::remove_dir_all(&root);
}

/// A run cancelled before its first window publishes nothing and leaves no
/// scratch or unpublished rows.
#[test]
fn a_cancelled_run_publishes_nothing() {
    let root = scratch_root("cancel-early");
    let library = LidarLibrary::open(&root).unwrap();
    let layer_id = import_layer(
        &library,
        &[raster(&root, "cancel", &vec![1.0; 192], 16, 12, 0.0)],
    );
    let receipt = record(&library, &slope_request(&layer_id, "degrees", None));
    let error = run_job(&library, &receipt.job_id, &AtomicBool::new(true)).unwrap_err();
    assert_eq!(error, "cancelled");
    assert_eq!(
        count(&library, "SELECT COUNT(*) FROM lidar_derived_heads"),
        0
    );
    assert_eq!(
        count(
            &library,
            "SELECT COUNT(*) FROM lidar_generation_chunks WHERE state != 'published'"
        ),
        0
    );
    assert!(
        !library
            .inner
            .paths
            .analysis_scratch_dir(&receipt.job_id)
            .exists()
    );
    drop(library);
    let _ = std::fs::remove_dir_all(&root);
}

/// Real `windowed::run` 1024-cell chunk-seam acceptance test for the in-process
/// terrain analyses (`terrain.aspect` and `terrain.frost-pockets`; `2.1-M44`,
/// ADR 0023).
#[test]
fn in_process_terrain_analyses_match_analytic_surfaces_across_a_1024_chunk_seam() {
    let root = scratch_root("in-process-seam");
    let library = LidarLibrary::open(&root).unwrap();
    let (width, height) = (1040u32, 12u32);
    // East-sloping plane z = 200 - x with a 6 m depression at (1024, 6) right on the chunk seam.
    let mut dem = vec![0.0f32; (width * height) as usize];
    for y in 0..height as usize {
        for x in 0..width as usize {
            dem[y * width as usize + x] = 200.0 - x as f32;
        }
    }
    dem[6 * width as usize + 1024] -= 6.0;
    let layer_id = import_layer(&library, &[raster(&root, "seam", &dem, width, height, 0.0)]);
    let seam_win = generation::LatticeWindow {
        x: 1020,
        y: 0,
        width: 8,
        height,
    };

    // 1. terrain.aspect: 90° (east) on both sides of the 1024-cell chunk seam.
    let aspect_req = AnalysisRequest {
        analysis_id: "terrain.aspect".to_string(),
        inputs: vec![canopi_types::library::AnalysisInputBinding {
            key: "dem".to_string(),
            item_id: layer_id.clone(),
        }],
        parameters: Vec::new(),
        outputs: vec!["aspect".to_string()],
        name: Some("AspectSeam".to_string()),
    };
    let aspect_receipt = record(&library, &aspect_req);
    run_job(&library, &aspect_receipt.job_id, &AtomicBool::new(false)).unwrap();
    let (aspect_vals, aspect_valid, _) =
        result_window(&library, &aspect_receipt.item_ids[0], seam_win);
    assert_eq!(aspect_valid[2 * 8 + 3], 1);
    assert_eq!(aspect_valid[2 * 8 + 4], 1);
    assert!((aspect_vals[2 * 8 + 3] - 90.0).abs() < 0.1);
    assert!((aspect_vals[2 * 8 + 4] - 90.0).abs() < 0.1);

    // 2. terrain.frost-pockets: detects the 6 m depression right at x=1024 on the seam.
    let frost_req = AnalysisRequest {
        analysis_id: "terrain.frost-pockets".to_string(),
        inputs: vec![canopi_types::library::AnalysisInputBinding {
            key: "dem".to_string(),
            item_id: layer_id,
        }],
        parameters: Vec::new(),
        outputs: vec!["pockets".to_string()],
        name: Some("FrostSeam".to_string()),
    };
    let frost_receipt = record(&library, &frost_req);
    run_job(&library, &frost_receipt.job_id, &AtomicBool::new(false)).unwrap();
    let (frost_vals, frost_valid, _) =
        result_window(&library, &frost_receipt.item_ids[0], seam_win);
    assert_eq!(frost_valid[6 * 8 + 4], 1); // x=1024, y=6
    assert!((frost_vals[6 * 8 + 4] - 6.0).abs() < 0.1);

    // Regression: in-process results stay Freshness::Current even when a GeoLibre
    // CLI binary is installed alongside them.
    let conn = library.catalogue().unwrap();
    let geolibre_present = Ok(crate::services::lidar::geolibre::GeolibreTool {
        path: std::path::PathBuf::from("geolibre"),
        version: "1.5.3".to_string(),
    });
    let mut freshness = super::super::FreshnessCheck::new(&conn, &geolibre_present);
    assert_eq!(
        freshness.of(&aspect_receipt.item_ids[0]).unwrap(),
        canopi_types::library::Freshness::Current
    );
    assert_eq!(
        freshness.of(&frost_receipt.item_ids[0]).unwrap(),
        canopi_types::library::Freshness::Current
    );

    drop(conn);
    drop(library);
    let _ = std::fs::remove_dir_all(&root);
}

fn run_whole_grid_req(
    library: &LidarLibrary,
    analysis_id: &str,
    layer_id: &str,
    parameters: Vec<AnalysisParamValue>,
    outputs: &[&str],
    name: &str,
) -> AnalysisReceipt {
    let receipt = record(
        library,
        &AnalysisRequest {
            analysis_id: analysis_id.to_string(),
            inputs: vec![canopi_types::library::AnalysisInputBinding {
                key: "dem".to_string(),
                item_id: layer_id.to_string(),
            }],
            parameters,
            outputs: outputs.iter().map(|s| (*s).to_string()).collect(),
            name: Some(name.to_string()),
        },
    );
    run_job(library, &receipt.job_id, &AtomicBool::new(false)).unwrap();
    receipt
}

fn epsg_2154_raster(
    library: &LidarLibrary,
    root: &Path,
    name: &str,
    samples: &[f32],
    width: u32,
    height: u32,
) -> PathBuf {
    let raw = root.join(format!("{name}.bin"));
    let source = root.join(format!("{name}.tif"));
    let mut bytes = Vec::with_capacity(samples.len() * 4);
    for &s in samples {
        bytes.extend_from_slice(&s.to_le_bytes());
    }
    std::fs::write(&raw, &bytes).unwrap();
    import::raw_to_tif(
        library.inner.engine.as_ref(),
        &AtomicBool::new(false),
        &raw,
        &source,
        &RasterGrid {
            width,
            height,
            geotransform: [600_000.0, 1.0, 0.0, 6_700_000.0, 0.0, -1.0],
        },
        "EPSG:2154",
        -9999.0,
    )
    .unwrap();
    let _ = std::fs::remove_file(&raw);
    source
}

/// End-to-end Desktop whole-grid test over a real EPSG:2154 DEM: runs `terrain.contours`,
/// `hydrology.water-flow` (all 4 outputs), and `hydrology.catchment` (WGS84 outlet), verifies
/// `library_snapshot()`, raster chunks + `value_range`, `DerivedManifest.vector_sha256`,
/// `assets/<sha256>/features.geojson` + `display-vector/<sha256>.geojson`, and reopen survival.
#[test]
fn whole_grid_e2e_runs_contours_water_flow_and_catchment_on_epsg_2154_dem_and_survives_reopen() {
    let root = scratch_root("whole-grid-e2e");
    let library = LidarLibrary::open(&root).unwrap();
    let (width, height) = (16u32, 16u32);
    let mut dem = vec![0.0f32; (width * height) as usize];
    for r in 0..height as usize {
        for c in 0..width as usize {
            dem[r * width as usize + c] = 100.0 - r as f32 * 2.0 + (c as f32 - 8.0).abs() * 3.0;
        }
    }
    dem[5 * width as usize + 3] -= 15.0;
    let layer_id = import_layer(
        &library,
        &[epsg_2154_raster(&library, &root, "vg", &dem, width, height)],
    );

    let contours_receipt = run_whole_grid_req(
        &library,
        "terrain.contours",
        &layer_id,
        vec![
            AnalysisParamValue {
                key: "interval".to_string(),
                value: ParamValue::Number(2.0),
            },
            AnalysisParamValue {
                key: "smooth".to_string(),
                value: ParamValue::Integer(1),
            },
        ],
        &["contours"],
        "Contours",
    );
    let flow_receipt = run_whole_grid_req(
        &library,
        "hydrology.water-flow",
        &layer_id,
        vec![
            AnalysisParamValue {
                key: "depressions".to_string(),
                value: ParamValue::Choice("fill".to_string()),
            },
            AnalysisParamValue {
                key: "stream_area_m2".to_string(),
                value: ParamValue::Number(100.0),
            },
        ],
        &["upslope_area", "streams", "wetness", "ponding"],
        "WaterFlow",
    );
    let to_wgs84 =
        crate::services::lidar::rust_engine::wgs84::projector_to_wgs84("EPSG:2154").unwrap();
    let [outlet_lon, outlet_lat] = to_wgs84(600_008.5, 6_700_000.0 - 15.5);
    let catch_receipt = run_whole_grid_req(
        &library,
        "hydrology.catchment",
        &layer_id,
        vec![
            AnalysisParamValue {
                key: "outlets".to_string(),
                value: ParamValue::Choice(format!("[[{outlet_lon},{outlet_lat}]]")),
            },
            AnalysisParamValue {
                key: "snap_m".to_string(),
                value: ParamValue::Number(5.0),
            },
        ],
        &["catchments"],
        "Catchments",
    );

    assert_whole_grid_e2e_outputs(
        &library,
        &root,
        &contours_receipt,
        &flow_receipt,
        &catch_receipt,
    );
}

fn assert_whole_grid_e2e_outputs(
    library: &LidarLibrary,
    root: &Path,
    contours_receipt: &AnalysisReceipt,
    flow_receipt: &AnalysisReceipt,
    catch_receipt: &AnalysisReceipt,
) {
    let snapshot = library.library_snapshot().unwrap();
    assert_eq!(
        summary(&snapshot.items, &contours_receipt.item_ids[0]).item_type,
        LibraryItemType::Vector {
            feature: canopi_types::library::VectorFeature::Contours,
        }
    );
    assert!(
        summary(&snapshot.items, &flow_receipt.item_ids[0])
            .value_range
            .is_some()
    );
    assert_eq!(
        summary(&snapshot.items, &flow_receipt.item_ids[1]).item_type,
        LibraryItemType::Vector {
            feature: canopi_types::library::VectorFeature::Streams,
        }
    );
    assert!(
        summary(&snapshot.items, &flow_receipt.item_ids[2])
            .value_range
            .is_some()
    );
    assert!(
        summary(&snapshot.items, &flow_receipt.item_ids[3])
            .value_range
            .is_some()
    );
    assert_eq!(
        summary(&snapshot.items, &catch_receipt.item_ids[0]).item_type,
        LibraryItemType::Vector {
            feature: canopi_types::library::VectorFeature::Catchments,
        }
    );

    let conn = library.catalogue().unwrap();
    let catch_head = catalogue::derived_head(&conn, &catch_receipt.item_ids[0])
        .unwrap()
        .unwrap();
    assert!(catch_head.coverage_cells > Some(0));
    let sha = read_derived_manifest(&catch_head.manifest_json)
        .unwrap()
        .vector_sha256
        .expect("vector_sha256 recorded");
    let lib_root = library.inner.paths.root().to_path_buf();
    let asset_path = lib_root.join(format!("assets/{sha}/features.geojson"));
    let geojson_text = std::fs::read_to_string(&asset_path).unwrap();
    assert!(geojson_text.contains("\"area_m2\""));
    let display_vector_path = lib_root.join(format!("display-vector/{sha}.geojson"));
    assert!(display_vector_path.is_file());
    drop(conn);
    let desc = library
        .display_descriptor(&canopi_types::lidar::LidarDisplayRequest {
            kind: canopi_types::library::LibraryItemRole::Derived,
            entity_id: catch_receipt.item_ids[0].clone(),
            expected_generation_id: None,
            relief: false,
            retry: false,
        })
        .expect("vector display descriptor");
    assert_eq!(desc.state, canopi_types::lidar::LidarDisplayState::Ready);
    assert_eq!(
        (desc.prepared_assets, desc.total_assets, desc.assets.len()),
        (1, 1, 1)
    );
    assert!(
        desc.assets[0]
            .path
            .ends_with(&format!("display-vector/{sha}.geojson"))
    );
    let [west, south, east, north] = desc.assets[0].bounds;
    assert!((-5.0..=10.0).contains(&west) && (41.0..=52.0).contains(&south));
    assert!(west < east && south < north);
    let stale = library
        .display_descriptor(&canopi_types::lidar::LidarDisplayRequest {
            kind: canopi_types::library::LibraryItemRole::Derived,
            entity_id: catch_receipt.item_ids[0].clone(),
            expected_generation_id: Some("stale-gen".to_string()),
            relief: false,
            retry: false,
        })
        .expect("stale vector display descriptor");
    assert_eq!(stale.state, canopi_types::lidar::LidarDisplayState::Stale);
    let sampled = library
        .sample_points(&canopi_types::lidar::LidarSamplePointsRequest {
            targets: vec![canopi_types::lidar::LidarSampleTarget {
                kind: canopi_types::library::LibraryItemRole::Derived,
                entity_id: catch_receipt.item_ids[0].clone(),
                expected_generation_id: catch_head.id.clone(),
            }],
            points: vec![[1.6, 47.4]],
        })
        .expect("sampling vector derived item must not error");
    assert!(matches!(
        sampled.as_slice(),
        [canopi_types::lidar::LidarSampleSeries::Unavailable { .. }]
    ));
    let reopened = LidarLibrary::open(root).unwrap();
    assert!(asset_path.is_file() && display_vector_path.is_file());
    let _ = reopened.library_snapshot().unwrap();
    drop(reopened);
    let _ = std::fs::remove_dir_all(root);
}
