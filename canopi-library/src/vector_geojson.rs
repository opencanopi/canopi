//! Canonicalised WGS84 GeoJSON vector items (ADR 0023; `2.2` whole-grid outputs).
//!
//! Enforces:
//! - WGS84 lon/lat coordinates rounded to `1e-7°` and bounds-checked (`[-180, 180]`, `[-90, 90]`).
//! - Whitelisted feature properties only (`{elevation_m}`, `{order}`, `{outlet, area_m2}`).
//! - Hard ceilings: `<= 64 MiB` encoded JSON and `<= 200,000` features.
//! - On native targets, durable publication to `assets/<sha256>/features.geojson`.

use serde::Serialize;

use crate::engines::catchments::WatershedPolygon;
use crate::engines::contours::ContourLine;
use crate::engines::hydrology::StreamLine;
use crate::error::LibraryFailure;

/// Maximum encoded size of a canonicalised vector GeoJSON asset (64 MiB).
pub const MAX_VECTOR_GEOJSON_BYTES: usize = 64 * 1024 * 1024;

/// Maximum number of features in a canonicalised vector GeoJSON asset.
pub const MAX_VECTOR_FEATURES: usize = 200_000;

/// Coordinate rounding scale (`1e-7°` ≈ 1.1 cm at equator).
const COORD_SCALE: f64 = 10_000_000.0;

/// Whitelisted properties allowed on canonicalised Canopi vector features.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(untagged)]
pub enum VectorFeatureProperties {
    /// Contour line elevation in metres (`terrain.contours@1`).
    Contour {
        /// Contour elevation in metres.
        elevation_m: f64,
    },
    /// Stream network Strahler/Shreve order (`hydrology.streams@1`).
    Stream {
        /// Stream order.
        order: u32,
    },
    /// Watershed polygon (`hydrology.watershed@1`).
    Watershed {
        /// Outlet identifier.
        outlet: String,
        /// Catchment area in square metres.
        area_m2: f64,
    },
}

/// WGS84 bounding box in degrees for source-item bounds validation.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Wgs84Bounds {
    /// Minimum longitude in degrees.
    pub min_lon: f64,
    /// Minimum latitude in degrees.
    pub min_lat: f64,
    /// Maximum longitude in degrees.
    pub max_lon: f64,
    /// Maximum latitude in degrees.
    pub max_lat: f64,
}

impl Wgs84Bounds {
    /// Returns true if `(lon, lat)` falls within this box expanded by `tolerance_deg`.
    #[must_use]
    pub fn contains_with_tolerance(self, lon: f64, lat: f64, tolerance_deg: f64) -> bool {
        let tol = tolerance_deg.max(0.0);
        lon >= self.min_lon - tol
            && lon <= self.max_lon + tol
            && lat >= self.min_lat - tol
            && lat <= self.max_lat + tol
    }
}

/// Rounds a WGS84 coordinate to `1e-7°` and checks world bounds (`[-180, 180]`, `[-90, 90]`)
/// plus optional source-item bounds expanded by `tolerance_deg`.
pub fn canonicalise_wgs84_coord(
    lon: f64,
    lat: f64,
    source_bounds: Option<(Wgs84Bounds, f64)>,
) -> Result<[f64; 2], LibraryFailure> {
    if !lon.is_finite()
        || !lat.is_finite()
        || !(-180.0..=180.0).contains(&lon)
        || !(-90.0..=90.0).contains(&lat)
    {
        return Err(LibraryFailure::VectorLimitExceeded {
            reason: format!("coordinate ({lon}, {lat}) is outside valid WGS84 bounds"),
        });
    }
    if let Some((bounds, tol)) = source_bounds
        && !bounds.contains_with_tolerance(lon, lat, tol)
    {
        return Err(LibraryFailure::VectorLimitExceeded {
            reason: format!(
                "coordinate ({lon}, {lat}) is outside source item bounds [{}, {}, {}, {}] ± {tol}°",
                bounds.min_lon, bounds.min_lat, bounds.max_lon, bounds.max_lat
            ),
        });
    }
    let r_lon = (lon * COORD_SCALE).round() / COORD_SCALE;
    let r_lat = (lat * COORD_SCALE).round() / COORD_SCALE;
    Ok([r_lon, r_lat])
}

/// Projects, rounds, validates, and serialises `lines` into canonicalised WGS84 GeoJSON bytes.
pub fn canonicalise_contours_geojson(
    lines: &[ContourLine],
    project_to_wgs84: impl Fn(f64, f64) -> [f64; 2],
    source_bounds: Option<(Wgs84Bounds, f64)>,
) -> Result<Vec<u8>, LibraryFailure> {
    canonicalise_contours_geojson_with_limits(
        lines,
        project_to_wgs84,
        source_bounds,
        MAX_VECTOR_FEATURES,
        MAX_VECTOR_GEOJSON_BYTES,
    )
}

/// Like [`canonicalise_contours_geojson`] with caller-supplied feature and byte ceilings (for tests).
pub fn canonicalise_contours_geojson_with_limits(
    lines: &[ContourLine],
    project_to_wgs84: impl Fn(f64, f64) -> [f64; 2],
    source_bounds: Option<(Wgs84Bounds, f64)>,
    max_features: usize,
    max_bytes: usize,
) -> Result<Vec<u8>, LibraryFailure> {
    if lines.len() > max_features {
        return Err(LibraryFailure::VectorLimitExceeded {
            reason: format!(
                "feature count {} exceeds maximum {max_features}",
                lines.len()
            ),
        });
    }
    let mut json = String::with_capacity(lines.len().saturating_mul(128) + 64);
    json.push_str("{\"type\":\"FeatureCollection\",\"features\":[");
    for (idx, line) in lines.iter().enumerate() {
        if idx > 0 {
            json.push(',');
        }
        json.push_str("{\"type\":\"Feature\",\"properties\":{\"elevation_m\":");
        push_fixed_decimal(&mut json, line.elevation_m, 1_000, 3, true);
        json.push_str("},\"geometry\":{\"type\":\"LineString\",\"coordinates\":[");
        for (pidx, &[x, y]) in line.points.iter().enumerate() {
            if pidx > 0 {
                json.push(',');
            }
            let [lon, lat] = project_to_wgs84(x, y);
            let [r_lon, r_lat] = canonicalise_wgs84_coord(lon, lat, source_bounds)?;
            json.push('[');
            push_fixed_decimal(&mut json, r_lon, 10_000_000, 7, false);
            json.push(',');
            push_fixed_decimal(&mut json, r_lat, 10_000_000, 7, false);
            json.push(']');
        }
        json.push_str("]}}");
        if json.len() > max_bytes {
            return Err(LibraryFailure::VectorLimitExceeded {
                reason: format!(
                    "GeoJSON byte size {} exceeds maximum {max_bytes}",
                    json.len()
                ),
            });
        }
    }
    json.push_str("]}");
    let bytes = json.into_bytes();
    if bytes.len() > max_bytes {
        return Err(LibraryFailure::VectorLimitExceeded {
            reason: format!(
                "GeoJSON byte size {} exceeds maximum {max_bytes}",
                bytes.len()
            ),
        });
    }
    Ok(bytes)
}

/// Projects, rounds, validates, and serialises `streams` into canonicalised WGS84 GeoJSON bytes (`Stream { order }`).
pub fn canonicalise_streams_geojson(
    streams: &[StreamLine],
    project_to_wgs84: impl Fn(f64, f64) -> [f64; 2],
    source_bounds: Option<(Wgs84Bounds, f64)>,
) -> Result<Vec<u8>, LibraryFailure> {
    if streams.len() > MAX_VECTOR_FEATURES {
        return Err(LibraryFailure::VectorLimitExceeded {
            reason: format!(
                "feature count {} exceeds maximum {MAX_VECTOR_FEATURES}",
                streams.len()
            ),
        });
    }
    let mut json = String::with_capacity(streams.len().saturating_mul(128) + 64);
    json.push_str("{\"type\":\"FeatureCollection\",\"features\":[");
    for (idx, stream) in streams.iter().enumerate() {
        if idx > 0 {
            json.push(',');
        }
        json.push_str("{\"type\":\"Feature\",\"properties\":{\"order\":");
        push_u64(&mut json, u64::from(stream.order));
        json.push_str("},\"geometry\":{\"type\":\"LineString\",\"coordinates\":[");
        for (pidx, &[x, y]) in stream.points.iter().enumerate() {
            if pidx > 0 {
                json.push(',');
            }
            let [lon, lat] = project_to_wgs84(x, y);
            let [r_lon, r_lat] = canonicalise_wgs84_coord(lon, lat, source_bounds)?;
            json.push('[');
            push_fixed_decimal(&mut json, r_lon, 10_000_000, 7, false);
            json.push(',');
            push_fixed_decimal(&mut json, r_lat, 10_000_000, 7, false);
            json.push(']');
        }
        json.push_str("]}}");
        if json.len() + 2 > MAX_VECTOR_GEOJSON_BYTES {
            return Err(LibraryFailure::VectorLimitExceeded {
                reason: format!(
                    "GeoJSON byte size {} exceeds maximum {MAX_VECTOR_GEOJSON_BYTES}",
                    json.len()
                ),
            });
        }
    }
    json.push_str("]}");
    Ok(json.into_bytes())
}

/// Projects, rounds, validates, and serialises `watersheds` into canonicalised WGS84 GeoJSON bytes (`Watershed { outlet, area_m2 }`).
pub fn canonicalise_watersheds_geojson(
    watersheds: &[WatershedPolygon],
    project_to_wgs84: impl Fn(f64, f64) -> [f64; 2],
    source_bounds: Option<(Wgs84Bounds, f64)>,
) -> Result<Vec<u8>, LibraryFailure> {
    if watersheds.len() > MAX_VECTOR_FEATURES {
        return Err(LibraryFailure::VectorLimitExceeded {
            reason: format!(
                "feature count {} exceeds maximum {MAX_VECTOR_FEATURES}",
                watersheds.len()
            ),
        });
    }
    let mut json = String::with_capacity(watersheds.len().saturating_mul(256) + 64);
    json.push_str("{\"type\":\"FeatureCollection\",\"features\":[");
    for (idx, ws) in watersheds.iter().enumerate() {
        if idx > 0 {
            json.push(',');
        }
        json.push_str("{\"type\":\"Feature\",\"properties\":{\"outlet\":");
        push_json_escaped_str(&mut json, &ws.outlet);
        json.push_str(",\"area_m2\":");
        push_fixed_decimal(&mut json, ws.area_m2, 100, 2, true);
        json.push_str("},\"geometry\":{\"type\":\"Polygon\",\"coordinates\":[[");
        for (pidx, &[x, y]) in ws.ring.iter().enumerate() {
            if pidx > 0 {
                json.push(',');
            }
            let [lon, lat] = project_to_wgs84(x, y);
            let [r_lon, r_lat] = canonicalise_wgs84_coord(lon, lat, source_bounds)?;
            json.push('[');
            push_fixed_decimal(&mut json, r_lon, 10_000_000, 7, false);
            json.push(',');
            push_fixed_decimal(&mut json, r_lat, 10_000_000, 7, false);
            json.push(']');
        }
        json.push_str("]]}}");
        if json.len() + 2 > MAX_VECTOR_GEOJSON_BYTES {
            return Err(LibraryFailure::VectorLimitExceeded {
                reason: format!(
                    "GeoJSON byte size {} exceeds maximum {MAX_VECTOR_GEOJSON_BYTES}",
                    json.len()
                ),
            });
        }
    }
    json.push_str("]}");
    Ok(json.into_bytes())
}

fn push_json_escaped_str(out: &mut String, s: &str) {
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {}
            c => out.push(c),
        }
    }
    out.push('"');
}

fn push_fixed_decimal(
    out: &mut String,
    value: f64,
    scale: i64,
    digits: usize,
    keep_dot_zero: bool,
) {
    let scaled = (value * (scale as f64)).round() as i64;
    if scaled < 0 {
        out.push('-');
    }
    let abs = scaled.unsigned_abs();
    let sc = scale as u64;
    let whole = abs / sc;
    let frac = abs % sc;
    push_u64(out, whole);
    if frac == 0 {
        if keep_dot_zero {
            out.push_str(".0");
        }
        return;
    }
    out.push('.');
    let mut div = sc / 10;
    let mut rem = frac;
    for _ in 0..digits {
        let d = (rem / div) as u8;
        out.push((b'0' + d) as char);
        rem %= div;
        if rem == 0 {
            break;
        }
        div /= 10;
    }
}

fn push_u64(out: &mut String, mut n: u64) {
    if n == 0 {
        out.push('0');
        return;
    }
    let mut buf = [0u8; 20];
    let mut i = 0;
    while n > 0 {
        buf[i] = b'0' + (n % 10) as u8;
        n /= 10;
        i += 1;
    }
    while i > 0 {
        i -= 1;
        out.push(buf[i] as char);
    }
}

/// Durably publishes canonicalised GeoJSON bytes to `<library_root>/assets/<sha256>/features.geojson`
/// using the caller's shared [`canopi_support::durable::TargetLocks`] and returns the `<sha256>` digest.
#[cfg(feature = "native")]
pub fn publish_vector_geojson_asset(
    library_root: &std::path::Path,
    locks: &canopi_support::durable::TargetLocks,
    geojson_bytes: &[u8],
) -> Result<String, LibraryFailure> {
    if geojson_bytes.len() > MAX_VECTOR_GEOJSON_BYTES {
        return Err(LibraryFailure::VectorLimitExceeded {
            reason: format!(
                "GeoJSON byte size {} exceeds maximum {MAX_VECTOR_GEOJSON_BYTES}",
                geojson_bytes.len()
            ),
        });
    }
    let digest = canopi_support::hash::sha256_hex(geojson_bytes);
    let target_dir = library_root.join("assets").join(&digest);
    std::fs::create_dir_all(&target_dir).map_err(|e| LibraryFailure::Io {
        reason: format!("failed to create vector asset dir: {e}"),
    })?;
    let target = target_dir.join("features.geojson");
    canopi_support::durable::publish_durably(
        &canopi_support::durable::OsDurableFs,
        locks,
        canopi_support::durable::PublishSource::Bytes(geojson_bytes),
        &target,
        "vector-geojson",
        canopi_support::durable::Precondition::Any,
    )
    .map_err(|e| LibraryFailure::Io {
        reason: format!("failed to publish features.geojson: {e}"),
    })?;
    Ok(digest)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::crs::web_mercator_to_lonlat;

    #[test]
    fn canonicalises_coords_to_1e7_and_enforces_bounds_and_limits() {
        let [lon, lat] = canonicalise_wgs84_coord(2.35222194, 48.85661409, None).expect("valid");
        assert_eq!(lon, 2.3522219);
        assert_eq!(lat, 48.8566141);

        let paris = Wgs84Bounds {
            min_lon: 2.2,
            min_lat: 48.8,
            max_lon: 2.5,
            max_lat: 48.9,
        };
        assert!(canonicalise_wgs84_coord(2.35, 48.85, Some((paris, 0.01))).is_ok());
        assert!(matches!(
            canonicalise_wgs84_coord(3.0, 48.85, Some((paris, 0.01))),
            Err(LibraryFailure::VectorLimitExceeded { .. })
        ));
        assert!(matches!(
            canonicalise_wgs84_coord(181.0, 0.0, None),
            Err(LibraryFailure::VectorLimitExceeded { .. })
        ));

        let line = ContourLine {
            elevation_m: 10.0,
            points: vec![[261_848.0, 6_250_566.0], [261_948.0, 6_250_666.0]],
        };
        let bytes = canonicalise_contours_geojson(
            std::slice::from_ref(&line),
            web_mercator_to_lonlat,
            None,
        )
        .expect("canonicalise");
        let text = std::str::from_utf8(&bytes).expect("utf8");
        assert!(text.contains("\"elevation_m\":10.0"));

        // Feature count ceiling enforced
        assert!(matches!(
            canonicalise_contours_geojson_with_limits(
                &[line.clone(), line.clone()],
                web_mercator_to_lonlat,
                None,
                1,
                MAX_VECTOR_GEOJSON_BYTES,
            ),
            Err(LibraryFailure::VectorLimitExceeded { .. })
        ));

        // Byte size ceiling enforced
        assert!(matches!(
            canonicalise_contours_geojson_with_limits(
                &[line],
                web_mercator_to_lonlat,
                None,
                10,
                32
            ),
            Err(LibraryFailure::VectorLimitExceeded { .. })
        ));
    }

    #[cfg(feature = "native")]
    #[test]
    fn publish_vector_geojson_asset_writes_content_addressed_file() {
        let tmp = tempfile::tempdir().expect("tempdir");
        let locks = canopi_support::durable::TargetLocks::new();
        let bytes = br#"{"type":"FeatureCollection","features":[]}"#;
        let digest = publish_vector_geojson_asset(tmp.path(), &locks, bytes).expect("publish");
        let path = tmp
            .path()
            .join("assets")
            .join(&digest)
            .join("features.geojson");
        assert_eq!(std::fs::read(&path).expect("read published"), bytes);
    }
}
