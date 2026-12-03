//! Bounded GeoJSON reader shared by Design import and the vector importer (`T13`, `2.1-M87`, `2.1-Q100`).
//!
//! Enforces strict byte, feature-count, and nesting-depth bounds before returning parsed
//! GeoJSON features, and preserves species property maps (`species`) on every feature.

use serde_json::{Map, Value};

/// Maximum GeoJSON payload accepted by Design import and the vector importer (16 MiB).
pub const MAX_GEOJSON_BYTES: usize = 16 * 1024 * 1024;

/// Maximum number of features accepted in a single FeatureCollection.
pub const MAX_GEOJSON_FEATURES: usize = 50_000;

/// Maximum JSON nesting depth accepted (guards against stack exhaustion on fuzzed inputs).
pub const MAX_GEOJSON_DEPTH: usize = 32;

/// Typed refusal returned by [`parse_geojson_bounded`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum GeoJsonError {
    /// Input exceeded [`MAX_GEOJSON_BYTES`].
    TooLarge { bytes: usize, limit: usize },
    /// Input was not valid UTF-8.
    InvalidUtf8,
    /// Input was not valid JSON.
    InvalidJson { reason: String },
    /// JSON nesting exceeded [`MAX_GEOJSON_DEPTH`].
    TooDeep { limit: usize },
    /// Root object was not a GeoJSON `FeatureCollection` or `Feature`.
    UnsupportedRoot { kind: String },
    /// `FeatureCollection.features` exceeded [`MAX_GEOJSON_FEATURES`].
    TooManyFeatures { count: usize, limit: usize },
}

/// One validated GeoJSON feature with its preserved `properties` (including `species` maps).
#[derive(Debug, Clone, PartialEq)]
pub struct BoundedGeoJsonFeature {
    /// Geometry object (`Point`, `LineString`, `Polygon`, `Multi*`, etc.), if present.
    pub geometry: Option<Value>,
    /// Preserved properties map (retaining `species` maps for Design import, `2.1-M87`).
    pub properties: Map<String, Value>,
}

/// Validated, bounded GeoJSON document.
#[derive(Debug, Clone, PartialEq)]
pub struct BoundedGeoJson {
    /// Validated features in source order.
    pub features: Vec<BoundedGeoJsonFeature>,
}

/// Strip a leading UTF-8 BOM (`\u{feff}`), if present.
#[must_use]
pub fn strip_utf8_bom(text: &str) -> &str {
    text.strip_prefix('\u{feff}').unwrap_or(text)
}

/// Parse raw GeoJSON bytes under strict size, depth, and feature-count limits.
pub fn parse_geojson_bounded(bytes: &[u8]) -> Result<BoundedGeoJson, GeoJsonError> {
    if bytes.len() > MAX_GEOJSON_BYTES {
        return Err(GeoJsonError::TooLarge {
            bytes: bytes.len(),
            limit: MAX_GEOJSON_BYTES,
        });
    }
    let text = std::str::from_utf8(bytes).map_err(|_| GeoJsonError::InvalidUtf8)?;
    let text = strip_utf8_bom(text);
    let value: Value = serde_json::from_str(text).map_err(|e| GeoJsonError::InvalidJson {
        reason: e.to_string(),
    })?;
    check_depth(&value, 0)?;

    let root = value
        .as_object()
        .ok_or_else(|| GeoJsonError::UnsupportedRoot {
            kind: "non-object".to_string(),
        })?;
    let root_type = root
        .get("type")
        .and_then(Value::as_str)
        .unwrap_or("missing");

    match root_type {
        "FeatureCollection" => {
            let raw_features = root
                .get("features")
                .and_then(Value::as_array)
                .ok_or_else(|| GeoJsonError::InvalidJson {
                    reason: "FeatureCollection missing features array".to_string(),
                })?;
            if raw_features.len() > MAX_GEOJSON_FEATURES {
                return Err(GeoJsonError::TooManyFeatures {
                    count: raw_features.len(),
                    limit: MAX_GEOJSON_FEATURES,
                });
            }
            let mut features = Vec::with_capacity(raw_features.len());
            for item in raw_features {
                features.push(extract_feature(item)?);
            }
            Ok(BoundedGeoJson { features })
        }
        "Feature" => Ok(BoundedGeoJson {
            features: vec![extract_feature(&value)?],
        }),
        other => Err(GeoJsonError::UnsupportedRoot {
            kind: other.to_string(),
        }),
    }
}

fn extract_feature(value: &Value) -> Result<BoundedGeoJsonFeature, GeoJsonError> {
    let obj = value.as_object().ok_or_else(|| GeoJsonError::InvalidJson {
        reason: "feature must be a JSON object".to_string(),
    })?;
    let geometry = obj.get("geometry").cloned().filter(|v| !v.is_null());
    let properties = obj
        .get("properties")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    Ok(BoundedGeoJsonFeature {
        geometry,
        properties,
    })
}

fn check_depth(value: &Value, depth: usize) -> Result<(), GeoJsonError> {
    if depth > MAX_GEOJSON_DEPTH {
        return Err(GeoJsonError::TooDeep {
            limit: MAX_GEOJSON_DEPTH,
        });
    }
    match value {
        Value::Array(items) => {
            for item in items {
                check_depth(item, depth + 1)?;
            }
        }
        Value::Object(map) => {
            for item in map.values() {
                check_depth(item, depth + 1)?;
            }
        }
        Value::Null | Value::Bool(_) | Value::Number(_) | Value::String(_) => {}
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn geojson_reader_preserves_species_maps_and_strips_bom() {
        let raw = "\u{feff}{\
            \"type\":\"FeatureCollection\",\
            \"features\":[{\
                \"type\":\"Feature\",\
                \"geometry\":{\"type\":\"Point\",\"coordinates\":[2.35,48.85]},\
                \"properties\":{\"name\":\"Apple\",\"species\":{\"canonical\":\"Malus domestica\",\"count\":3}}\
            }]\
        }";
        let parsed = parse_geojson_bounded(raw.as_bytes()).expect("valid geojson");
        assert_eq!(parsed.features.len(), 1);
        let species = parsed.features[0]
            .properties
            .get("species")
            .and_then(Value::as_object)
            .expect("species map preserved");
        assert_eq!(
            species.get("canonical").and_then(Value::as_str),
            Some("Malus domestica")
        );
        assert_eq!(species.get("count").and_then(Value::as_u64), Some(3));
    }

    #[test]
    fn geojson_reader_refuses_oversized_and_deeply_nested_inputs() {
        let oversized = vec![b' '; MAX_GEOJSON_BYTES + 1];
        assert_eq!(
            parse_geojson_bounded(&oversized),
            Err(GeoJsonError::TooLarge {
                bytes: MAX_GEOJSON_BYTES + 1,
                limit: MAX_GEOJSON_BYTES,
            })
        );

        let mut deep = String::from("{\"type\":\"Feature\",\"properties\":");
        for _ in 0..=MAX_GEOJSON_DEPTH {
            deep.push('[');
        }
        for _ in 0..=MAX_GEOJSON_DEPTH {
            deep.push(']');
        }
        deep.push('}');
        assert_eq!(
            parse_geojson_bounded(deep.as_bytes()),
            Err(GeoJsonError::TooDeep {
                limit: MAX_GEOJSON_DEPTH
            })
        );
    }

    #[test]
    fn geojson_reader_never_panics_on_malformed_or_binary_inputs() {
        let corpus: &[&[u8]] = &[
            b"",
            b"\xff\xfe\x00\x01",
            b"null",
            b"[]",
            b"{\"type\":\"Unknown\"}",
            b"{\"type\":\"FeatureCollection\",\"features\":\"not-an-array\"}",
        ];
        for sample in corpus {
            assert!(parse_geojson_bounded(sample).is_err());
        }
    }
}
