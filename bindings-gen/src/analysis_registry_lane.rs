use serde::Deserialize;

#[derive(Debug, Deserialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub(crate) enum LaneSchema {
    Windowed { halo: u32 },
    WholeGrid { max_cells: u64 },
}

pub(crate) fn validate_lane(id: &str, lane: &LaneSchema) -> Result<(), String> {
    match *lane {
        LaneSchema::Windowed { halo } if halo == 0 || halo > 8 => {
            Err(format!("{id}: a windowed halo must be 1 to 8 cells"))
        }
        LaneSchema::WholeGrid { max_cells } if max_cells == 0 || max_cells > 25_000_000 => Err(
            format!("{id}: whole-grid max_cells must be 1 to 25_000_000"),
        ),
        _ => Ok(()),
    }
}

pub(crate) fn render_ts_lane(lane: &LaneSchema) -> String {
    match *lane {
        LaneSchema::Windowed { halo } => format!("{{ kind: 'geolibre-windowed', halo: {halo} }}"),
        LaneSchema::WholeGrid { max_cells } => {
            format!("{{ kind: 'whole-grid', maxCells: {max_cells} }}")
        }
    }
}

pub(crate) fn render_rust_lane(lane: &LaneSchema) -> String {
    match *lane {
        LaneSchema::Windowed { halo } => format!("r::AnalysisLane::Windowed {{ halo: {halo} }}"),
        LaneSchema::WholeGrid { max_cells } => {
            format!("r::AnalysisLane::WholeGrid {{ max_cells: {max_cells} }}")
        }
    }
}
