//! WGS84 projection helper for Desktop whole-grid vector outputs (delegates to `crs.rs`).

use super::crs::{self, Transformer};

/// Boxed projector mapping `(x, y)` in a source CRS to WGS84 `[lon, lat]` degrees.
pub(crate) type Wgs84Projector = Box<dyn Fn(f64, f64) -> [f64; 2]>;

/// Builds a WGS84 projector for any CRS supported by Desktop's `crs.rs` (e.g. `EPSG:2154`, UTM, `EPSG:3857`, `EPSG:4326`).
pub(crate) fn projector_to_wgs84(crs_ref: &str) -> Result<Wgs84Projector, String> {
    let src = crs::from_reference(crs_ref)?;
    let dst = crs::from_reference(canopi_library::crs::WGS84_REFERENCE)?;
    if src.code() == dst.code() {
        return Ok(Box::new(|x, y| [x, y]));
    }
    let transform = Transformer::new(&src, &dst);
    Ok(Box::new(move |x, y| {
        transform
            .apply(x, y)
            .map(|(lon, lat)| [lon, lat])
            .unwrap_or([f64::NAN, f64::NAN])
    }))
}

/// Builds a projector mapping WGS84 `[lon, lat]` degrees into `crs_ref` coordinates.
pub(crate) fn projector_from_wgs84(crs_ref: &str) -> Result<Wgs84Projector, String> {
    let src = crs::from_reference(canopi_library::crs::WGS84_REFERENCE)?;
    let dst = crs::from_reference(crs_ref)?;
    if src.code() == dst.code() {
        return Ok(Box::new(|lon, lat| [lon, lat]));
    }
    let transform = Transformer::new(&src, &dst);
    Ok(Box::new(move |lon, lat| {
        transform
            .apply(lon, lat)
            .map(|(x, y)| [x, y])
            .unwrap_or([f64::NAN, f64::NAN])
    }))
}
