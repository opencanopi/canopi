//! Dynamic filter options, `f.extra` evaluation, and matched-common-name helpers
//! for [`super::species_parquet_adapter::ParquetCatalogHandle`].

use std::collections::{BTreeSet, HashMap};
use std::path::Path;

use canopi_types::species::{DynamicFilter, DynamicFilterOptions, FilterOp, FilterValue};

use super::parquet_wire::read_projected_parquet_row_groups;
use super::species_parquet_catalog::IndexedSpecies;

/// Kind of a dynamic plant filter field (`plant-filter-fields.ts`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum DynamicFieldKind {
    Boolean,
    Numeric,
    Text,
}

/// Classifies a plant filter field key into boolean, numeric, or categorical text.
pub(super) fn field_kind(field: &str) -> DynamicFieldKind {
    match field {
        "woody"
        | "nitrogen_fixer"
        | "resprout_ability"
        | "coppice_potential"
        | "frost_tender"
        | "tolerates_acid"
        | "tolerates_alkaline"
        | "tolerates_saline"
        | "tolerates_wind"
        | "tolerates_pollution"
        | "tolerates_nutritionally_poor"
        | "allelopathic"
        | "attracts_wildlife"
        | "self_fertile"
        | "edible"
        | "medicinal"
        | "toxic"
        | "invasive"
        | "fire_resistant"
        | "deer_resistant"
        | "thorny"
        | "propagated_by_seed"
        | "propagated_by_cuttings"
        | "cold_stratification_required"
        | "serotinous"
        | "noxious_status"
        | "invasive_usda"
        | "weed_potential"
        | "scented" => DynamicFieldKind::Boolean,
        "height_max_m"
        | "width_max_m"
        | "hardiness_zone_min"
        | "hardiness_zone_max"
        | "soil_ph_min"
        | "soil_ph_max"
        | "root_depth_min_cm"
        | "frost_free_days_min"
        | "precip_min_inches"
        | "precip_max_inches"
        | "edibility_rating"
        | "medicinal_rating"
        | "other_uses_rating" => DynamicFieldKind::Numeric,
        other if other.starts_with("ellenberg_") => DynamicFieldKind::Numeric,
        _ => DynamicFieldKind::Text,
    }
}

/// Returns `true` if `field` is already held in `IndexedSpecies.meta` (zero shard I/O).
pub(super) fn is_indexed_field(field: &str) -> bool {
    matches!(
        field,
        "family"
            | "growth_rate"
            | "habit"
            | "stratum"
            | "climate_zones"
            | "life_cycles"
            | "life_cycle"
            | "sun_tolerances"
            | "soil_tolerances"
            | "nitrogen_fixer"
            | "woody"
            | "height_max_m"
            | "width_max_m"
            | "hardiness_zone_min"
            | "hardiness_zone_max"
            | "edibility_rating"
            | "medicinal_rating"
    )
}

/// Reads multiple projected columns from `species_shards` in a single pass.
pub(super) fn load_columns_from_shards(
    shards: &[&Path],
    by_slug: &HashMap<String, usize>,
    len: usize,
    fields: &[&str],
) -> HashMap<String, Vec<Option<String>>> {
    let mut out: HashMap<String, Vec<Option<String>>> = fields
        .iter()
        .map(|&f| (f.to_owned(), vec![None; len]))
        .collect();
    if fields.is_empty() {
        return out;
    }
    let mut cols: Vec<&str> = Vec::with_capacity(fields.len() + 1);
    cols.push("slug");
    cols.extend_from_slice(fields);
    for shard in shards {
        let Ok(row_groups) = read_projected_parquet_row_groups(shard, &cols) else {
            continue;
        };
        for rg in row_groups {
            for row in rg {
                let Some(slug) = row.get("slug") else {
                    continue;
                };
                let Some(&idx) = by_slug.get(slug) else {
                    continue;
                };
                for &field in fields {
                    if let Some(val) = row.get(field).filter(|v| !v.trim().is_empty())
                        && let Some(slot) = out.get_mut(field)
                    {
                        slot[idx] = Some(val.clone());
                    }
                }
            }
        }
    }
    out
}

fn values_for_species(
    idx: usize,
    sp: &IndexedSpecies,
    field: &str,
    cached_col: Option<&[Option<String>]>,
) -> Vec<String> {
    match field {
        "family" => sp.meta.family.iter().cloned().collect(),
        "growth_rate" => sp.meta.growth_rate.iter().cloned().collect(),
        "habit" => sp.meta.habit.iter().cloned().collect(),
        "stratum" => sp.meta.stratum.iter().cloned().collect(),
        "climate_zones" => sp.meta.climate_zones.clone(),
        "life_cycles" | "life_cycle" => sp.meta.life_cycles.clone(),
        "sun_tolerances" => sp.meta.sun_tolerances.clone(),
        "soil_tolerances" => sp.meta.soil_tolerances.clone(),
        "nitrogen_fixer" => vec![
            if sp.meta.nitrogen_fixer {
                "true"
            } else {
                "false"
            }
            .to_owned(),
        ],
        "woody" => vec![if sp.meta.woody { "true" } else { "false" }.to_owned()],
        "height_max_m" => sp
            .meta
            .height_max_m
            .map(|v| v.to_string())
            .into_iter()
            .collect(),
        "width_max_m" => sp
            .meta
            .width_max_m
            .map(|v| v.to_string())
            .into_iter()
            .collect(),
        "hardiness_zone_min" => sp
            .meta
            .hardiness_zone_min
            .map(|v| v.to_string())
            .into_iter()
            .collect(),
        "hardiness_zone_max" => sp
            .meta
            .hardiness_zone_max
            .map(|v| v.to_string())
            .into_iter()
            .collect(),
        "edibility_rating" => sp
            .meta
            .edibility_rating
            .map(|v| v.to_string())
            .into_iter()
            .collect(),
        "medicinal_rating" => sp
            .meta
            .medicinal_rating
            .map(|v| v.to_string())
            .into_iter()
            .collect(),
        _ => {
            let Some(raw) = cached_col
                .and_then(|c| c.get(idx))
                .and_then(Option::as_deref)
            else {
                return Vec::new();
            };
            parse_raw_values(raw)
        }
    }
}

fn parse_raw_values(raw: &str) -> Vec<String> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Vec::new();
    }
    if trimmed.starts_with('[')
        && let Ok(arr) = serde_json::from_str::<Vec<String>>(trimmed)
    {
        return arr.into_iter().filter(|s| !s.trim().is_empty()).collect();
    }
    vec![trimmed.to_owned()]
}

/// Computes [`DynamicFilterOptions`] for one field across `species`.
pub(super) fn build_dynamic_filter_options(
    field: &str,
    species: &[IndexedSpecies],
    cached_col: Option<&[Option<String>]>,
) -> DynamicFilterOptions {
    match field_kind(field) {
        DynamicFieldKind::Boolean => DynamicFilterOptions {
            field: field.to_owned(),
            field_type: "boolean".to_owned(),
            values: None,
            range: None,
        },
        DynamicFieldKind::Numeric => {
            let mut min = f64::INFINITY;
            let mut max = f64::NEG_INFINITY;
            for (idx, sp) in species.iter().enumerate() {
                for raw in values_for_species(idx, sp, field, cached_col) {
                    if let Ok(n) = raw.parse::<f64>()
                        && n.is_finite()
                    {
                        min = min.min(n);
                        max = max.max(n);
                    }
                }
            }
            let range = (min.is_finite() && max.is_finite()).then_some((min, max));
            DynamicFilterOptions {
                field: field.to_owned(),
                field_type: "numeric".to_owned(),
                values: None,
                range,
            }
        }
        DynamicFieldKind::Text => {
            let mut set = BTreeSet::new();
            for (idx, sp) in species.iter().enumerate() {
                for v in values_for_species(idx, sp, field, cached_col) {
                    set.insert(v);
                }
            }
            let values = set
                .into_iter()
                .map(|v| FilterValue {
                    label: v.clone(),
                    value: v,
                })
                .collect();
            DynamicFilterOptions {
                field: field.to_owned(),
                field_type: "text".to_owned(),
                values: Some(values),
                range: None,
            }
        }
    }
}

/// Evaluates one [`DynamicFilter`] against a species row.
pub(super) fn matches_dynamic_filter(
    idx: usize,
    sp: &IndexedSpecies,
    df: &DynamicFilter,
    cached_col: Option<&[Option<String>]>,
) -> bool {
    let vals = values_for_species(idx, sp, &df.field, cached_col);
    match df.op {
        FilterOp::IsTrue => vals
            .iter()
            .any(|v| v.eq_ignore_ascii_case("true") || v == "1"),
        FilterOp::Equals => df
            .values
            .first()
            .is_some_and(|want| vals.iter().any(|v| v.eq_ignore_ascii_case(want))),
        FilterOp::In => {
            if df.values.is_empty() {
                return true;
            }
            vals.iter()
                .any(|v| df.values.iter().any(|w| v.eq_ignore_ascii_case(w)))
        }
        FilterOp::Gte => {
            let Some(min) = df.values.first().and_then(|v| v.parse::<f64>().ok()) else {
                return true;
            };
            vals.iter()
                .filter_map(|v| v.parse::<f64>().ok())
                .any(|n| n.is_finite() && n >= min)
        }
        FilterOp::Lte => {
            let Some(max) = df.values.first().and_then(|v| v.parse::<f64>().ok()) else {
                return true;
            };
            vals.iter()
                .filter_map(|v| v.parse::<f64>().ok())
                .any(|n| n.is_finite() && n <= max)
        }
        FilterOp::Between => {
            let lo = df.values.first().and_then(|v| v.parse::<f64>().ok());
            let hi = df.values.get(1).and_then(|v| v.parse::<f64>().ok());
            vals.iter()
                .filter_map(|v| v.parse::<f64>().ok())
                .any(|n| n.is_finite() && lo.is_none_or(|a| n >= a) && hi.is_none_or(|b| n <= b))
        }
    }
}

/// Returns the first localized common name/synonym matching `query` that differs from `primary_name`.
pub(super) fn find_matched_common_name(
    sp: &IndexedSpecies,
    query: &str,
    locale: &str,
    primary_name: Option<&str>,
) -> Option<String> {
    let q_norm = canopi_search_text::normalize(query).text;
    if q_norm.is_empty() {
        return None;
    }
    let check = |entries: &[super::species_parquet_catalog::LocaleNameEntry]| {
        entries.iter().find_map(|e| {
            if primary_name.is_some_and(|p| p.eq_ignore_ascii_case(&e.common_name)) {
                return None;
            }
            let norm = canopi_search_text::normalize(&e.common_name).text;
            norm.contains(&q_norm).then(|| e.common_name.clone())
        })
    };
    sp.names_by_locale
        .get(locale)
        .and_then(|entries| check(entries))
        .or_else(|| {
            (locale != "en")
                .then(|| {
                    sp.names_by_locale
                        .get("en")
                        .and_then(|entries| check(entries))
                })
                .flatten()
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::services::species_parquet_catalog::{LocaleNameEntry, SpeciesCardMeta};

    fn sample_species() -> Vec<IndexedSpecies> {
        let mut names_a = HashMap::new();
        names_a.insert(
            "en".to_owned(),
            vec![
                LocaleNameEntry {
                    common_name: "Apple".to_owned(),
                    normalized_name: "apple".to_owned(),
                    is_primary: true,
                    display_order: 0,
                },
                LocaleNameEntry {
                    common_name: "Orchard Pippin".to_owned(),
                    normalized_name: "orchard pippin".to_owned(),
                    is_primary: false,
                    display_order: 1,
                },
            ],
        );
        vec![
            IndexedSpecies {
                id: "1".to_owned(),
                slug: "malus-domestica".to_owned(),
                canonical_name: "Malus domestica".to_owned(),
                canonical_norm: "malus domestica".to_owned(),
                family_norm: "rosaceae".to_owned(),
                uses_norm: String::new(),
                default_common_name: Some("Apple".to_owned()),
                names_by_locale: names_a,
                locale_count: 1,
                browse_score: Some(10),
                meta: SpeciesCardMeta {
                    family: Some("Rosaceae".to_owned()),
                    genus: Some("Malus".to_owned()),
                    height_max_m: Some(10.0),
                    width_max_m: Some(8.0),
                    hardiness_zone_min: Some(3),
                    hardiness_zone_max: Some(8),
                    growth_rate: Some("Medium".to_owned()),
                    stratum: Some("canopy".to_owned()),
                    habit: Some("Tree".to_owned()),
                    climate_zones: vec!["temperate".to_owned()],
                    life_cycles: vec!["perennial".to_owned()],
                    sun_tolerances: vec!["full_sun".to_owned()],
                    soil_tolerances: vec!["loam".to_owned()],
                    edibility_rating: Some(5),
                    medicinal_rating: Some(2),
                    nitrogen_fixer: false,
                    woody: true,
                },
            },
            IndexedSpecies {
                id: "2".to_owned(),
                slug: "alnus-glutinosa".to_owned(),
                canonical_name: "Alnus glutinosa".to_owned(),
                canonical_norm: "alnus glutinosa".to_owned(),
                family_norm: "betulaceae".to_owned(),
                uses_norm: String::new(),
                default_common_name: Some("Black Alder".to_owned()),
                names_by_locale: HashMap::new(),
                locale_count: 1,
                browse_score: Some(8),
                meta: SpeciesCardMeta {
                    family: Some("Betulaceae".to_owned()),
                    genus: Some("Alnus".to_owned()),
                    height_max_m: Some(25.0),
                    width_max_m: Some(10.0),
                    hardiness_zone_min: Some(4),
                    hardiness_zone_max: Some(7),
                    growth_rate: Some("Fast".to_owned()),
                    stratum: Some("emergent".to_owned()),
                    habit: Some("Tree".to_owned()),
                    climate_zones: vec!["temperate".to_owned()],
                    life_cycles: vec!["perennial".to_owned()],
                    sun_tolerances: vec!["full_sun".to_owned()],
                    soil_tolerances: vec!["clay".to_owned()],
                    edibility_rating: Some(0),
                    medicinal_rating: Some(3),
                    nitrogen_fixer: true,
                    woody: true,
                },
            },
        ]
    }

    #[test]
    fn dynamic_filter_options_returns_real_types_ranges_and_values() {
        let species = sample_species();
        let h = build_dynamic_filter_options("height_max_m", &species, None);
        assert_eq!(h.field_type, "numeric");
        assert_eq!(h.range, Some((10.0, 25.0)));
        assert!(h.values.is_none());

        let nf = build_dynamic_filter_options("nitrogen_fixer", &species, None);
        assert_eq!(nf.field_type, "boolean");
        assert!(nf.range.is_none());
        assert!(nf.values.is_none());

        let ph_col = vec![Some("5.5".to_owned()), Some("7.5".to_owned())];
        let ph = build_dynamic_filter_options("soil_ph_min", &species, Some(&ph_col));
        assert_eq!(ph.field_type, "numeric");
        assert_eq!(ph.range, Some((5.5, 7.5)));

        let drought_col = vec![Some("medium".to_owned()), Some("low".to_owned())];
        let drought =
            build_dynamic_filter_options("drought_tolerance", &species, Some(&drought_col));
        assert_eq!(drought.field_type, "text");
        let vals: Vec<&str> = drought
            .values
            .as_deref()
            .unwrap()
            .iter()
            .map(|v| v.value.as_str())
            .collect();
        assert_eq!(vals, vec!["low", "medium"]);
    }

    #[test]
    fn matches_dynamic_filter_evaluates_boolean_categorical_and_numeric_extra() {
        let species = sample_species();
        let nf = DynamicFilter {
            field: "nitrogen_fixer".to_owned(),
            op: FilterOp::IsTrue,
            values: vec![],
        };
        assert!(!matches_dynamic_filter(0, &species[0], &nf, None));
        assert!(matches_dynamic_filter(1, &species[1], &nf, None));

        let strat = DynamicFilter {
            field: "stratum".to_owned(),
            op: FilterOp::In,
            values: vec!["canopy".to_owned()],
        };
        assert!(matches_dynamic_filter(0, &species[0], &strat, None));
        assert!(!matches_dynamic_filter(1, &species[1], &strat, None));

        let tall = DynamicFilter {
            field: "height_max_m".to_owned(),
            op: FilterOp::Between,
            values: vec!["15".to_owned(), "30".to_owned()],
        };
        assert!(!matches_dynamic_filter(0, &species[0], &tall, None));
        assert!(matches_dynamic_filter(1, &species[1], &tall, None));
    }

    #[test]
    fn find_matched_common_name_highlights_secondary_synonym_only() {
        let species = sample_species();
        assert_eq!(
            find_matched_common_name(&species[0], "pippin", "en", Some("Apple")),
            Some("Orchard Pippin".to_owned())
        );
        assert_eq!(
            find_matched_common_name(&species[0], "apple", "en", Some("Apple")),
            None
        );
    }

    #[test]
    fn field_kind_matches_every_entry_in_plant_filter_fields_json() {
        let raw = include_str!("../../../canopi-types/plant-filter-fields.json");
        let parsed: serde_json::Value = serde_json::from_str(raw).expect("valid json");
        let fields = parsed["fields"].as_array().expect("fields array");
        assert!(!fields.is_empty());
        for entry in fields {
            let key = entry["key"].as_str().expect("field key");
            let expected = match entry["kind"].as_str().expect("field kind") {
                "boolean" => DynamicFieldKind::Boolean,
                "numeric" => DynamicFieldKind::Numeric,
                "categorical" => DynamicFieldKind::Text,
                other => panic!("unexpected kind {other} for {key}"),
            };
            assert_eq!(field_kind(key), expected, "mismatch for field {key}");
        }
    }

    #[test]
    fn real_parquet_handle_supports_dynamic_options_extra_filters_and_batch_details() {
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../canopi-types/fixtures/parquet-parity");
        let handle = crate::services::species_parquet_adapter::ParquetCatalogHandle::open_dir(&dir)
            .expect("open parquet parity fixture");
        let opts = handle.dynamic_filter_options(
            &[
                "height_max_m".to_owned(),
                "nitrogen_fixer".to_owned(),
                "stratum".to_owned(),
            ],
            "en",
        );
        assert_eq!(opts[0].field_type, "numeric");
        let (min_h, _max_h) = opts[0].range.expect("numeric range for height_max_m");
        assert_eq!(opts[1].field_type, "boolean");
        assert_eq!(opts[2].field_type, "text");

        let req = canopi_types::species::SpeciesSearchRequest {
            text: String::new(),
            filters: canopi_types::species::SpeciesFilter {
                extra: Some(vec![DynamicFilter {
                    field: "height_max_m".to_owned(),
                    op: FilterOp::Gte,
                    values: vec![min_h.to_string()],
                }]),
                ..Default::default()
            },
            sort: canopi_types::species::Sort::Name,
            cursor: None,
            limit: 50,
            include_total: true,
            locale: "en".to_owned(),
        };
        let res = handle.search_species(&req, &std::collections::HashSet::new());
        assert!(!res.items.is_empty());
        let names: Vec<String> = res
            .items
            .iter()
            .take(3)
            .map(|i| i.canonical_name.clone())
            .collect();
        let details = handle
            .details_for_canonical_names(&names, "en")
            .expect("1-pass batch details");
        assert_eq!(details.len(), names.len());
        assert_eq!(details[0].canonical_name, names[0]);
    }
}
