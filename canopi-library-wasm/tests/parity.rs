//! Hermetic Desktop Rust <-> Web WASM whole-grid parity tests (`canopi-5ys2.1.1`, `canopi-5ys2.1.2`).

use canopi_library_wasm::{catchments_whole_grid, contours_whole_grid, water_flow_whole_grid};

fn parity_v_valley_dem() -> (Vec<f32>, usize, usize, f64, f64, f64) {
    let (w, h) = (10, 10);
    let mut dem = vec![0.0_f32; w * h];
    for r in 0..h {
        for c in 0..w {
            let dist = (c as f32 - 5.0).abs();
            dem[r * w + c] = 50.0 - r as f32 * 2.0 + dist * 3.0;
        }
    }
    (dem, w, h, 261_848.0, 6_250_566.0, 10.0)
}

#[test]
fn desktop_rust_and_web_wasm_contours_parity() {
    let (dem, w, h, ox, oy, cell) = parity_v_valley_dem();
    let meta = canopi_library::engines::contours::ContourGridMeta {
        width: w,
        height: h,
        origin_x: ox,
        origin_y: oy,
        cell_x_m: cell,
        cell_y_m: cell,
        nodata: None,
    };
    let params = canopi_library::engines::contours::ContourParams {
        interval_m: 5.0,
        base_m: 0.0,
        smooth: 1,
        tolerance_deg: 0.0,
    };
    let lines = canopi_library::engines::contours::generate_contours(&dem, meta, params, || false)
        .expect("desktop contours")
        .expect("ok");
    let desktop = canopi_library::vector_geojson::canonicalise_contours_geojson(
        &lines,
        canopi_library::crs::web_mercator_to_lonlat,
        None,
    )
    .expect("desktop geojson");
    let wasm = contours_whole_grid(
        &dem,
        w,
        h,
        &[
            ox,
            oy,
            cell,
            cell,
            f64::NAN,
            3857.0,
            5.0,
            0.0,
            1.0,
            0.0,
            1000.0,
        ],
    )
    .expect("wasm contours");
    assert_eq!(String::from_utf8(desktop).expect("utf8"), wasm);
}

#[test]
fn desktop_rust_and_web_wasm_streams_parity() {
    let (dem, w, h, ox, oy, cell) = parity_v_valley_dem();
    let meta = canopi_library::engines::hydrology::HydrologyGridMeta {
        width: w,
        height: h,
        origin_x: ox,
        origin_y: oy,
        cell_x_m: cell,
        cell_y_m: cell,
        nodata: None,
    };
    let params = canopi_library::engines::hydrology::WaterFlowParams {
        conditioning: canopi_library::engines::hydrology::ConditioningMethod::FillDepressions {
            fix_flats: true,
        },
        stream_area_m2: 200.0,
        outputs: canopi_library::engines::hydrology::WaterFlowOutputs::default(),
    };
    let flow = canopi_library::engines::hydrology::run_water_flow(
        &dem,
        meta,
        params,
        canopi_library::engines::whole_grid::WholeGridBudget::desktop(),
        || false,
    )
    .expect("desktop flow")
    .expect("ok");
    let desktop = canopi_library::vector_geojson::canonicalise_streams_geojson(
        &flow.streams.expect("streams"),
        canopi_library::crs::web_mercator_to_lonlat,
        None,
    )
    .expect("desktop geojson");
    let wasm = water_flow_whole_grid(
        &dem,
        w,
        h,
        &[
            ox,
            oy,
            cell,
            cell,
            f64::NAN,
            3857.0,
            1.0,
            20.0,
            200.0,
            1000.0,
        ],
    )
    .expect("wasm streams");
    assert_eq!(String::from_utf8(desktop).expect("utf8"), wasm);
}

#[test]
fn desktop_rust_and_web_wasm_catchments_parity() {
    let (dem, w, h, ox, oy, cell) = parity_v_valley_dem();
    let (outlet_x, outlet_y) = (ox + 50.0, oy - 90.0);
    let meta = canopi_library::engines::hydrology::HydrologyGridMeta {
        width: w,
        height: h,
        origin_x: ox,
        origin_y: oy,
        cell_x_m: cell,
        cell_y_m: cell,
        nodata: None,
    };
    let params = canopi_library::engines::catchments::CatchmentsParams {
        conditioning: canopi_library::engines::hydrology::ConditioningMethod::FillDepressions {
            fix_flats: true,
        },
        snap_m: 25.0,
        outlets: vec![canopi_library::engines::catchments::PourPoint {
            outlet: "outlet-1".to_string(),
            x: outlet_x,
            y: outlet_y,
        }],
    };
    let catch = canopi_library::engines::catchments::run_catchments(
        &dem,
        meta,
        params,
        canopi_library::engines::whole_grid::WholeGridBudget::desktop(),
        || false,
    )
    .expect("desktop catchments")
    .expect("ok");
    let desktop = canopi_library::vector_geojson::canonicalise_watersheds_geojson(
        &catch.watersheds,
        canopi_library::crs::web_mercator_to_lonlat,
        None,
    )
    .expect("desktop geojson");
    let wasm = catchments_whole_grid(
        &dem,
        w,
        h,
        &[
            ox,
            oy,
            cell,
            cell,
            f64::NAN,
            3857.0,
            1.0,
            20.0,
            25.0,
            1000.0,
        ],
        &[outlet_x, outlet_y],
    )
    .expect("wasm catchments");
    assert_eq!(String::from_utf8(desktop).expect("utf8"), wasm);
}
