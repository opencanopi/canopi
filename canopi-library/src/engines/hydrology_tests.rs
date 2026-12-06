use super::*;

/// Synthetic 15x15 V-valley with a tributary confluence:
/// Main valley along col 7 sloping south (z decreases with row), plus a side valley
/// from the west joining col 7 at row 7, producing two Strahler order-1 branches merging
/// into a Strahler order-2 mainstem.
fn synthetic_confluence_dem() -> (Vec<f32>, HydrologyGridMeta) {
    let (w, h) = (15, 15);
    let mut dem = vec![0.0_f32; w * h];
    for r in 0..h {
        for c in 0..w {
            let main_dist = (c as f32 - 7.0).abs();
            let mut z = 100.0 - r as f32 * 2.0 + main_dist * 3.0;
            // Carve a west-to-east tributary along row 4..=7 into (7, 7)
            if c <= 7 {
                let trib_row = 4.0 + (c as f32 / 7.0) * 3.0;
                let trib_dist = (r as f32 - trib_row).abs();
                let trib_z = 92.0 - c as f32 * 1.5 + trib_dist * 3.0;
                if trib_z < z {
                    z = trib_z;
                }
            }
            dem[r * w + c] = z;
        }
    }
    let meta = HydrologyGridMeta {
        width: w,
        height: h,
        origin_x: 0.0,
        origin_y: (h - 1) as f64,
        cell_x_m: 1.0,
        cell_y_m: 1.0,
        nodata: None,
    };
    (dem, meta)
}

#[test]
fn water_flow_v_valley_conserves_upslope_area_and_produces_strahler_order_2() {
    let (dem, meta) = synthetic_confluence_dem();
    let res = run_water_flow(
        &dem,
        meta,
        WaterFlowParams {
            conditioning: ConditioningMethod::FillDepressions { fix_flats: true },
            stream_area_m2: 6.0,
            outputs: WaterFlowOutputs {
                upslope_area: true,
                streams: true,
                wetness_index: true,
                ponding_depth: false,
            },
        },
        WholeGridBudget::desktop(),
        || false,
    )
    .expect("water flow")
    .expect("not cancelled");

    let ca = res.upslope_area_m2.expect("upslope area");
    // Outlet at (14, 7) must accumulate a large fraction of the 15x15=225 m² grid.
    assert!(ca[14 * 15 + 7] >= 100.0, "outlet ca={}", ca[14 * 15 + 7]);
    let streams = res.streams.expect("streams");
    assert!(
        streams.iter().any(|s| s.order == 1),
        "expected order-1 tributaries"
    );
    assert!(
        streams.iter().any(|s| s.order >= 2),
        "expected order-2 mainstem after confluence, got orders: {:?}",
        streams.iter().map(|s| s.order).collect::<Vec<_>>()
    );
    let twi = res.wetness_index.expect("twi");
    assert!(twi.iter().any(|v| v.is_finite()));
    assert!(!res.executed_tools.contains(&"depth_in_sink"));
}

#[test]
fn ponding_depth_detects_known_depression_and_skips_flow_steps() {
    let (w, h) = (9, 9);
    let mut dem = vec![10.0_f32; w * h];
    dem[4 * w + 4] = 6.5; // 3.5 m deep sink in the centre
    let meta = HydrologyGridMeta {
        width: w,
        height: h,
        origin_x: 0.0,
        origin_y: 8.0,
        cell_x_m: 1.0,
        cell_y_m: 1.0,
        nodata: None,
    };
    let res = run_water_flow(
        &dem,
        meta,
        WaterFlowParams {
            outputs: WaterFlowOutputs {
                upslope_area: false,
                streams: false,
                wetness_index: false,
                ponding_depth: true,
            },
            ..WaterFlowParams::default()
        },
        WholeGridBudget::desktop(),
        || false,
    )
    .expect("ponding")
    .expect("not cancelled");

    let depth = res.ponding_depth_m.expect("ponding depth");
    assert!(
        (depth[4 * w + 4] - 3.5).abs() < 1e-3,
        "depth={}",
        depth[4 * w + 4]
    );
    assert!(depth[0].is_nan(), "non-sink cells must be NaN");
    assert_eq!(
        res.executed_tools,
        vec!["fill_depressions", "depth_in_sink"]
    );
}

#[test]
fn water_flow_refuses_over_web_limit_and_honours_cancellation() {
    let (dem, meta) = synthetic_confluence_dem();
    let err = run_water_flow(
        &dem,
        meta,
        WaterFlowParams::default(),
        WholeGridBudget::web(100),
        || false,
    )
    .expect_err("must refuse over_web_limit");
    assert!(matches!(
        err,
        LibraryFailure::OverWebLimit { limit: 100, .. }
    ));

    let cancelled = run_water_flow(
        &dem,
        meta,
        WaterFlowParams::default(),
        WholeGridBudget::desktop(),
        || true,
    )
    .expect("cancel ok");
    assert!(cancelled.is_none());
}

#[test]
fn breach_without_fill_maps_explicit_nodata_to_nan_before_wetness_index() {
    let (w, h) = (7, 7);
    let mut dem = vec![0.0_f32; w * h];
    for r in 0..h {
        for c in 0..w {
            dem[r * w + c] = 50.0 - r as f32 * 2.0;
        }
    }
    dem[0] = -9999.0;
    let meta = HydrologyGridMeta {
        width: w,
        height: h,
        origin_x: 0.0,
        origin_y: 6.0,
        cell_x_m: 1.0,
        cell_y_m: 1.0,
        nodata: Some(-9999.0),
    };
    let res = run_water_flow(
        &dem,
        meta,
        WaterFlowParams {
            conditioning: ConditioningMethod::BreachLeastCost {
                max_dist: 5,
                fill_deps: false,
            },
            stream_area_m2: 10.0,
            outputs: WaterFlowOutputs {
                upslope_area: false,
                streams: false,
                wetness_index: true,
                ponding_depth: false,
            },
        },
        WholeGridBudget::desktop(),
        || false,
    )
    .expect("breach wetness")
    .expect("not cancelled");
    let twi = res.wetness_index.expect("twi");
    assert!(twi[0].is_nan(), "nodata cell must produce NaN wetness");
    // Interior cell (3, 3) on a uniform 2:1 slope must have finite TWI (not corrupted by -9999).
    assert!(
        twi[3 * w + 3].is_finite(),
        "interior twi={}",
        twi[3 * w + 3]
    );
}

#[test]
fn flat_plain_with_fix_flats_does_not_report_false_ponding_depth() {
    let (w, h) = (11, 11);
    let dem = vec![20.0_f32; w * h];
    let meta = HydrologyGridMeta {
        width: w,
        height: h,
        origin_x: 0.0,
        origin_y: 10.0,
        cell_x_m: 1.0,
        cell_y_m: 1.0,
        nodata: None,
    };
    let res = run_water_flow(
        &dem,
        meta,
        WaterFlowParams {
            conditioning: ConditioningMethod::FillDepressions { fix_flats: true },
            stream_area_m2: 10.0,
            outputs: WaterFlowOutputs {
                upslope_area: true,
                streams: false,
                wetness_index: false,
                ponding_depth: true,
            },
        },
        WholeGridBudget::desktop(),
        || false,
    )
    .expect("flat plain")
    .expect("not cancelled");
    let depth = res.ponding_depth_m.expect("ponding depth");
    assert!(
        depth.iter().all(|v| v.is_nan()),
        "flat plain must not report false ponding depth when fix_flats=true"
    );
}
