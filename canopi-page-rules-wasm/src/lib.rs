//! Page-rules WASM module (`canopi-page-rules-wasm`; ADR 0023, N4, `2.1-M104`, `2.1-Q51`).
//!
//! Exports `canopi-search-text` search folding (including hiragana-to-katakana folding) and
//! numeric parameter bounds validation behind `wasm-bindgen` with JSON string replies.

#![deny(missing_docs)]

use serde::Serialize;
use wasm_bindgen::prelude::wasm_bindgen;

/// Validation outcome for a numeric analysis parameter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum ParamValidation {
    /// Parameter is finite and within `[min, max]`.
    Valid,
    /// Parameter failed validation with a typed `key` and `code`.
    Invalid {
        /// Parameter key name.
        key: String,
        /// Machine-readable refusal code (`not_finite`, `below_min`, `above_max`).
        code: &'static str,
    },
}

/// Normalize raw search input into canonical space-joined tokens (including kana folding, `2.1-Q51`)
/// and return the result as a JSON string.
#[wasm_bindgen]
pub fn normalize_search_text(input: &str) -> String {
    let normalized = canopi_search_text::normalize(input);
    serde_json::to_string(&normalized).unwrap_or_else(|_| "{}".to_string())
}

/// Classify a raw search query (`browse`, `too-short`, or `active`) as a JSON string.
#[wasm_bindgen]
pub fn classify_search_query(input: &str) -> String {
    let admission = canopi_search_text::admission(input);
    serde_json::to_string(&admission).unwrap_or_else(|_| "\"browse\"".to_string())
}

/// Validate a numeric parameter `value` against inclusive `[min, max]` bounds.
#[must_use]
pub fn validate_number_param_value(key: &str, value: f64, min: f64, max: f64) -> ParamValidation {
    if !value.is_finite() {
        return ParamValidation::Invalid {
            key: key.to_string(),
            code: "not_finite",
        };
    }
    if value < min {
        return ParamValidation::Invalid {
            key: key.to_string(),
            code: "below_min",
        };
    }
    if value > max {
        return ParamValidation::Invalid {
            key: key.to_string(),
            code: "above_max",
        };
    }
    ParamValidation::Valid
}

/// Validate a numeric parameter `value` against inclusive `[min, max]` bounds, returning JSON.
#[wasm_bindgen]
pub fn validate_number_param(key: &str, value: f64, min: f64, max: f64) -> String {
    let outcome = validate_number_param_value(key, value, min, max);
    serde_json::to_string(&outcome).unwrap_or_else(|_| "{\"status\":\"invalid\"}".to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalize_search_text_folds_kana_and_diacritics() {
        let hira: serde_json::Value =
            serde_json::from_str(&normalize_search_text("りんご")).expect("json");
        let kata: serde_json::Value =
            serde_json::from_str(&normalize_search_text("リンゴ")).expect("json");
        let half: serde_json::Value =
            serde_json::from_str(&normalize_search_text("ﾘﾝｺﾞ")).expect("json");
        assert_eq!(hira["text"], kata["text"]);
        assert_eq!(kata["text"], half["text"]);

        let accented: serde_json::Value =
            serde_json::from_str(&normalize_search_text("Pommier cultivé")).expect("json");
        assert_eq!(accented["text"], "pommier cultive");
    }

    #[test]
    fn classify_search_query_handles_browse_and_active() {
        assert_eq!(classify_search_query("   "), "\"browse\"");
        assert_eq!(classify_search_query("pommier"), "\"active-text\"");
    }

    #[test]
    fn validate_number_param_enforces_finite_and_bounds() {
        assert_eq!(
            validate_number_param_value("azimuth", 180.0, 0.0, 360.0),
            ParamValidation::Valid
        );
        assert_eq!(
            validate_number_param_value("azimuth", f64::NAN, 0.0, 360.0),
            ParamValidation::Invalid {
                key: "azimuth".to_string(),
                code: "not_finite"
            }
        );
        assert_eq!(
            validate_number_param_value("azimuth", -1.0, 0.0, 360.0),
            ParamValidation::Invalid {
                key: "azimuth".to_string(),
                code: "below_min"
            }
        );
        assert_eq!(
            validate_number_param_value("azimuth", 400.0, 0.0, 360.0),
            ParamValidation::Invalid {
                key: "azimuth".to_string(),
                code: "above_max"
            }
        );
        let json: serde_json::Value =
            serde_json::from_str(&validate_number_param("azimuth", 400.0, 0.0, 360.0))
                .expect("json");
        assert_eq!(json["status"], "invalid");
        assert_eq!(json["code"], "above_max");
    }
}
