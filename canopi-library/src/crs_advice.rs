//! Unsupported-CRS advice leaf (ADR 0023, contracts §7; `2.1-Q99`).
//!
//! When an imported file uses an unsupported coordinate reference system,
//! returns only supported systems whose area of use covers the file's extent,
//! or a short curated list when the extent is unreadable.

/// A supported projected CRS entry for unsupported-CRS advice (`2.1-Q99`).
#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize)]
pub struct SupportedCrsInfo {
    /// EPSG code (e.g. `2154`).
    pub epsg: u32,
    /// Short human-readable name (e.g. `"RGF93 / Lambert-93"`).
    pub name: &'static str,
    /// Approximate WGS84 bounding box `[min_lon, min_lat, max_lon, max_lat]`.
    pub area_wgs84: [f64; 4],
}

/// Curated table of supported projected CRS areas of use.
pub const SUPPORTED_CRS_AREAS: &[SupportedCrsInfo] = &[
    SupportedCrsInfo {
        epsg: 2154,
        name: "RGF93 / Lambert-93 (France)",
        area_wgs84: [-5.5, 41.0, 10.0, 51.5],
    },
    SupportedCrsInfo {
        epsg: 27700,
        name: "OSGB36 / British National Grid (UK)",
        area_wgs84: [-8.5, 49.5, 2.0, 61.0],
    },
    SupportedCrsInfo {
        epsg: 25832,
        name: "ETRS89 / UTM zone 32N (Central Europe)",
        area_wgs84: [6.0, 35.0, 12.0, 72.0],
    },
    SupportedCrsInfo {
        epsg: 25831,
        name: "ETRS89 / UTM zone 31N (Western Europe)",
        area_wgs84: [0.0, 35.0, 6.0, 72.0],
    },
    SupportedCrsInfo {
        epsg: 25830,
        name: "ETRS89 / UTM zone 30N (Iberia / West Europe)",
        area_wgs84: [-6.0, 35.0, 0.0, 72.0],
    },
    SupportedCrsInfo {
        epsg: 2056,
        name: "CH1903+ / LV95 (Switzerland)",
        area_wgs84: [5.9, 45.8, 10.6, 47.9],
    },
    SupportedCrsInfo {
        epsg: 32610,
        name: "WGS 84 / UTM zone 10N (US/Canada West)",
        area_wgs84: [-126.0, 0.0, -120.0, 84.0],
    },
    SupportedCrsInfo {
        epsg: 32618,
        name: "WGS 84 / UTM zone 18N (US/Canada East)",
        area_wgs84: [-78.0, 0.0, -72.0, 84.0],
    },
];

/// Fallback short list returned when a file's extent is unreadable (`2.1-Q99`).
const FALLBACK_CRS_CODES: &[u32] = &[2154, 25832, 27700, 32610];

fn boxes_intersect(a: [f64; 4], b: [f64; 4]) -> bool {
    a[0] <= b[2] && a[2] >= b[0] && a[1] <= b[3] && a[3] >= b[1]
}

/// Returns supported CRS suggestions for an unsupported-CRS refusal (`2.1-Q99`).
///
/// - When `wgs84_extent` is `Some([min_lon, min_lat, max_lon, max_lat])` with
///   finite coordinates, returns only supported systems whose area covers or
///   intersects the extent.
/// - When `wgs84_extent` is `None` (unreadable extent) or no regional system
///   covers the extent, returns a short curated fallback list.
#[must_use]
pub fn advise_supported_crs(wgs84_extent: Option<[f64; 4]>) -> Vec<SupportedCrsInfo> {
    if let Some(ext) = wgs84_extent
        && ext.iter().all(|v| v.is_finite())
        && ext[0] <= ext[2]
        && ext[1] <= ext[3]
    {
        let matches: Vec<SupportedCrsInfo> = SUPPORTED_CRS_AREAS
            .iter()
            .copied()
            .filter(|info| boxes_intersect(ext, info.area_wgs84))
            .collect();
        if !matches.is_empty() {
            return matches;
        }
    }
    SUPPORTED_CRS_AREAS
        .iter()
        .copied()
        .filter(|info| FALLBACK_CRS_CODES.contains(&info.epsg))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn france_extent_suggests_lambert93_and_overlapping_utm_only() {
        let advice = advise_supported_crs(Some([2.0, 46.0, 3.0, 47.0]));
        let codes: Vec<u32> = advice.iter().map(|c| c.epsg).collect();
        assert!(codes.contains(&2154));
        assert!(codes.contains(&25831));
        assert!(!codes.contains(&27700));
        assert!(!codes.contains(&32610));
    }

    #[test]
    fn unreadable_extent_returns_short_curated_list() {
        let advice = advise_supported_crs(None);
        assert_eq!(advice.len(), FALLBACK_CRS_CODES.len());
        assert_eq!(
            advise_supported_crs(Some([f64::NAN, 0.0, 1.0, 1.0])).len(),
            FALLBACK_CRS_CODES.len()
        );
    }
}
