//! CRS leaf with Web Mercator projection (ADR 0014, ADR 0023, contracts §20; `2.1-M46`).
//!
//! Owns the WGS84/Web Mercator spherical radius constant and forward/inverse
//! Web Mercator transforms.

/// WGS84 / Web Mercator (EPSG:3857) equatorial radius in metres.
pub const WEB_MERCATOR_RADIUS_M: f64 = 6_378_137.0;

/// Maximum latitude (degrees) representable in standard Web Mercator.
pub const MAX_WEB_MERCATOR_LAT_DEG: f64 = 85.051_128_779_806_59;

/// Projects WGS84 `(lon_deg, lat_deg)` into Web Mercator `(x_m, y_m)`.
///
/// Latitude is clamped to `[-MAX_WEB_MERCATOR_LAT_DEG, MAX_WEB_MERCATOR_LAT_DEG]`.
#[must_use]
pub fn lonlat_to_web_mercator(lon_deg: f64, lat_deg: f64) -> [f64; 2] {
    let clamped_lat = lat_deg.clamp(-MAX_WEB_MERCATOR_LAT_DEG, MAX_WEB_MERCATOR_LAT_DEG);
    let x = WEB_MERCATOR_RADIUS_M * lon_deg.to_radians();
    let lat_rad = clamped_lat.to_radians();
    let y = WEB_MERCATOR_RADIUS_M * ((std::f64::consts::FRAC_PI_4 + lat_rad * 0.5).tan()).ln();
    [x, y]
}

/// Projects Web Mercator `(x_m, y_m)` back into WGS84 `(lon_deg, lat_deg)`.
#[must_use]
pub fn web_mercator_to_lonlat(x_m: f64, y_m: f64) -> [f64; 2] {
    let lon_deg = (x_m / WEB_MERCATOR_RADIUS_M).to_degrees();
    let lat_deg = (2.0 * (y_m / WEB_MERCATOR_RADIUS_M).exp().atan() - std::f64::consts::FRAC_PI_2)
        .to_degrees();
    [lon_deg, lat_deg]
}

/// Canonical WGS84 EPSG authority reference.
pub const WGS84_REFERENCE: &str = "EPSG:4326";

/// Function projecting `(x, y)` in a supported grid CRS to WGS84 `[lon, lat]` degrees.
pub type Wgs84ProjectFn = fn(f64, f64) -> [f64; 2];

/// Resolves a portable WGS84 projection function for `crs_ref` (`EPSG:3857` or `EPSG:4326`).
pub fn project_to_wgs84_fn(crs_ref: &str) -> Result<Wgs84ProjectFn, String> {
    if crs_ref.eq_ignore_ascii_case("EPSG:4326") {
        return Ok(|x, y| [x, y]);
    }
    if crs_ref.eq_ignore_ascii_case("EPSG:3857") {
        return Ok(web_mercator_to_lonlat);
    }
    Err(format!(
        "unsupported whole-grid CRS '{crs_ref}' (expected EPSG:3857 or EPSG:4326)"
    ))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn web_mercator_round_trips_origin_and_mid_latitudes() {
        let [x0, y0] = lonlat_to_web_mercator(0.0, 0.0);
        assert!(x0.abs() < 1e-9 && y0.abs() < 1e-9);

        let (lon, lat) = (2.3522, 48.8566);
        let [x, y] = lonlat_to_web_mercator(lon, lat);
        let [lon2, lat2] = web_mercator_to_lonlat(x, y);
        assert!((lon2 - lon).abs() < 1e-9);
        assert!((lat2 - lat).abs() < 1e-9);
    }
}
