//! Test support: slope requests and catalogue rows of published results.

use super::super::LidarLibrary;
use canopi_types::library::{
    AnalysisInputBinding, AnalysisParamValue, AnalysisReceipt, AnalysisRequest, ParamValue,
};
use rusqlite::Connection;

/// A `terrain.slope` request over one source.
pub(crate) fn slope_request(source: &str, unit: &str, name: Option<&str>) -> AnalysisRequest {
    AnalysisRequest {
        analysis_id: "terrain.slope".to_string(),
        inputs: vec![AnalysisInputBinding {
            key: "dem".to_string(),
            item_id: source.to_string(),
        }],
        parameters: vec![AnalysisParamValue {
            key: "unit".to_string(),
            value: ParamValue::Choice(unit.to_string()),
        }],
        outputs: vec!["slope".to_string()],
        name: name.map(str::to_string),
    }
}

/// Record a definition without the engine check and without starting it.
pub(crate) fn record(library: &LidarLibrary, request: &AnalysisRequest) -> AnalysisReceipt {
    super::record_definition(&library.catalogue().unwrap(), request, None)
        .expect("the definition is recorded")
}

/// Record a slope over `source` and run its job synchronously.
pub(crate) fn run_slope(
    library: &LidarLibrary,
    source: &str,
    unit: &str,
    name: Option<&str>,
) -> AnalysisReceipt {
    let receipt = record(library, &slope_request(source, unit, name));
    let outcome = super::run_job(
        library,
        &receipt.job_id,
        &std::sync::atomic::AtomicBool::new(false),
    )
    .expect("the slope job runs");
    assert!(outcome.coverage_cells > 0, "{}", outcome.summary());
    receipt
}

/// A completed `terrain.slope@1` run over `source_layer_id`: definition,
/// input, degrees item named `name`, job `<definition_id>-job` pinned to
/// `source_generation_id`, and a published generation as the item's head.
pub(crate) fn seed_published_slope(
    connection: &Connection,
    source_layer_id: &str,
    source_generation_id: &str,
    definition_id: &str,
    item_id: &str,
    generation_id: &str,
    name: Option<&str>,
) {
    let job_id = format!("{definition_id}-job");
    let pinned = format!(
        r#"[{{"key":"dem","item_id":"{source_layer_id}","generation_id":"{source_generation_id}"}}]"#
    );
    let manifest = format!(
        r#"{{"item_id":"{item_id}","output_key":"slope","grid":{{"width":1024,"height":1024,"geotransform":[0.0,1.0,0.0,0.0,0.0,-1.0]}},"crs_ref":"EPSG:32631","storage":"chunks"}}"#
    );
    let tool = r#"{"engine":"geolibre","version":"geolibre-cli 1.5.3","revision":"aac2b743978666f3c3119b5c93de1b30963b1493","tools":["slope"]}"#;
    connection
        .execute(
            "INSERT INTO library_analysis_definitions(id, analysis_id, parameters_json, outputs_json, created_at)
             VALUES(?1, 'terrain.slope', '[{\"key\":\"unit\",\"value\":{\"Choice\":\"degrees\"}}]', '[\"slope\"]', '1')",
            [definition_id],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO lidar_analysis_inputs(definition_id, input_key, item_id) VALUES(?1, 'dem', ?2)",
            [definition_id, source_layer_id],
        )
        .unwrap();
    crate::services::lidar::catalogue::insert_derived_item(
        connection,
        &crate::services::lidar::catalogue::NewDerivedItem {
            id: item_id,
            definition_id,
            output_key: "slope",
            quantity: "slope",
            units: "°",
            custom_name: name,
            created_at: "1",
        },
    )
    .unwrap();
    crate::services::lidar::catalogue::insert_job_row(connection, &job_id, None, "complete")
        .unwrap();
    connection
        .execute(
            "INSERT INTO library_analysis_job_details(job_id, definition_id, state, recipe_version, input_generations_json, tool_provenance, created_at, finished_at, updated_at)
             VALUES(?1, ?2, 'complete', 1, ?3, ?4, '1', '2', '2')",
            rusqlite::params![job_id, definition_id, pinned, tool],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO lidar_derived_generations(id, item_id, job_id, manifest_json, coverage_cells, min_value, max_value, bounds_3857, crs_class, published_at)
             VALUES(?1, ?2, ?3, ?4, 32, 1, 2, '[0,0,1,1]', 'projected-metre', '2')",
            rusqlite::params![generation_id, item_id, job_id, manifest],
        )
        .unwrap();
    connection
        .execute(
            "INSERT INTO lidar_derived_heads(item_id, generation_id) VALUES(?1, ?2)",
            [item_id, generation_id],
        )
        .unwrap();
}
