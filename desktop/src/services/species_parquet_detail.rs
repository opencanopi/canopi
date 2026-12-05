//! Maps a full Parquet species row (`HashMap<String, String>`) to [`SpeciesDetail`]
//! and [`SpeciesImage`] for Desktop's unified Parquet plant catalog (`C2b-2`).

use std::collections::HashMap;

use canopi_types::species::{SpeciesDetail, SpeciesUse};

fn opt_str(row: &HashMap<String, String>, key: &str) -> Option<String> {
    row.get(key).filter(|s| !s.is_empty()).cloned()
}

fn opt_f32(row: &HashMap<String, String>, key: &str) -> Option<f32> {
    row.get(key).filter(|s| !s.is_empty())?.parse::<f32>().ok()
}

fn opt_i32(row: &HashMap<String, String>, key: &str) -> Option<i32> {
    row.get(key).filter(|s| !s.is_empty())?.parse::<i32>().ok()
}

fn opt_bool(row: &HashMap<String, String>, key: &str) -> Option<bool> {
    let v = row.get(key)?.trim();
    if v.is_empty() {
        return None;
    }
    if v.eq_ignore_ascii_case("true") || v == "1" {
        Some(true)
    } else if v.eq_ignore_ascii_case("false") || v == "0" {
        Some(false)
    } else {
        None
    }
}

fn parse_uses(row: &HashMap<String, String>) -> Vec<SpeciesUse> {
    let Some(raw) = row.get("uses").filter(|s| !s.is_empty()) else {
        return Vec::new();
    };
    if let Ok(arr) = serde_json::from_str::<Vec<serde_json::Value>>(raw) {
        return arr
            .into_iter()
            .filter_map(|v| {
                if let Some(s) = v.as_str() {
                    Some(SpeciesUse {
                        use_category: s.to_owned(),
                        use_description: None,
                    })
                } else {
                    let cat = v.get("use_category")?.as_str()?.to_owned();
                    let desc = v
                        .get("use_description")
                        .and_then(|d| d.as_str())
                        .map(str::to_owned);
                    Some(SpeciesUse {
                        use_category: cat,
                        use_description: desc,
                    })
                }
            })
            .collect();
    }
    raw.split(',')
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(|s| SpeciesUse {
            use_category: s.to_owned(),
            use_description: None,
        })
        .collect()
}

/// Converts a Parquet species row into a [`SpeciesDetail`].
#[must_use]
pub fn row_to_species_detail(
    row: &HashMap<String, String>,
    localized_common_name: Option<String>,
) -> SpeciesDetail {
    let canonical = row.get("canonical_name").cloned().unwrap_or_default();
    let mut d: SpeciesDetail = serde_json::from_value(serde_json::json!({
        "canonical_name": canonical,
        "uses": [],
    }))
    .unwrap_or_else(|_| unreachable!("minimal SpeciesDetail JSON is always valid"));
    d.common_name = localized_common_name.or_else(|| opt_str(row, "common_name"));
    d.uses = parse_uses(row);
    fill_taxonomy_and_growth(&mut d, row);
    fill_soil_and_ecology(&mut d, row);
    fill_propagation_and_risk(&mut d, row);
    d
}

fn fill_taxonomy_and_growth(d: &mut SpeciesDetail, row: &HashMap<String, String>) {
    d.family = opt_str(row, "family");
    d.genus = opt_str(row, "genus");
    d.taxonomic_order = opt_str(row, "taxonomic_order");
    d.taxonomic_class = opt_str(row, "taxonomic_class");
    d.is_hybrid = opt_bool(row, "is_hybrid");
    d.match_confidence = opt_str(row, "match_confidence");
    d.tnrs_taxonomic_status = opt_str(row, "tnrs_taxonomic_status");
    d.match_score = opt_f32(row, "match_score");
    d.enriched_at = opt_str(row, "enriched_at");
    d.height_min_m = opt_f32(row, "height_min_m");
    d.height_max_m = opt_f32(row, "height_max_m");
    d.width_max_m = opt_f32(row, "width_max_m");
    d.hardiness_zone_min = opt_i32(row, "hardiness_zone_min");
    d.hardiness_zone_max = opt_i32(row, "hardiness_zone_max");
    d.age_of_maturity_years = opt_f32(row, "age_of_maturity_years");
    d.growth_rate = opt_str(row, "growth_rate");
    d.is_annual = opt_bool(row, "is_annual");
    d.is_biennial = opt_bool(row, "is_biennial");
    d.is_perennial = opt_bool(row, "is_perennial");
    d.lifespan = opt_str(row, "lifespan");
    d.deciduous_evergreen = opt_str(row, "deciduous_evergreen");
    d.leaf_retention = opt_bool(row, "leaf_retention");
    d.active_growth_period = opt_str(row, "active_growth_period");
    d.habit = opt_str(row, "habit");
    d.growth_form_type = opt_str(row, "growth_form_type");
    d.growth_form_shape = opt_str(row, "growth_form_shape");
    d.growth_habit = opt_str(row, "growth_habit");
    d.woody = opt_bool(row, "woody");
    d.canopy_position = opt_str(row, "canopy_position");
    d.resprout_ability = opt_bool(row, "resprout_ability");
    d.coppice_potential = opt_bool(row, "coppice_potential");
    d.bloom_period = opt_str(row, "bloom_period");
    d.flower_color = opt_str(row, "flower_color");
    d.pollinators = opt_str(row, "pollinators");
    d.tolerates_full_sun = opt_bool(row, "tolerates_full_sun");
    d.tolerates_semi_shade = opt_bool(row, "tolerates_semi_shade");
    d.tolerates_full_shade = opt_bool(row, "tolerates_full_shade");
    d.frost_tender = opt_bool(row, "frost_tender");
    d.frost_free_days_min = opt_i32(row, "frost_free_days_min");
    d.drought_tolerance = opt_str(row, "drought_tolerance");
    d.precip_min_inches = opt_f32(row, "precip_min_inches");
    d.precip_max_inches = opt_f32(row, "precip_max_inches");
}

fn fill_soil_and_ecology(d: &mut SpeciesDetail, row: &HashMap<String, String>) {
    d.soil_ph_min = opt_f32(row, "soil_ph_min");
    d.soil_ph_max = opt_f32(row, "soil_ph_max");
    d.well_drained = opt_bool(row, "well_drained");
    d.heavy_clay = opt_bool(row, "heavy_clay");
    d.tolerates_light_soil = opt_bool(row, "tolerates_light_soil");
    d.tolerates_medium_soil = opt_bool(row, "tolerates_medium_soil");
    d.tolerates_heavy_soil = opt_bool(row, "tolerates_heavy_soil");
    d.tolerates_acid = opt_bool(row, "tolerates_acid");
    d.tolerates_alkaline = opt_bool(row, "tolerates_alkaline");
    d.tolerates_saline = opt_bool(row, "tolerates_saline");
    d.tolerates_wind = opt_bool(row, "tolerates_wind");
    d.tolerates_pollution = opt_bool(row, "tolerates_pollution");
    d.tolerates_nutritionally_poor = opt_bool(row, "tolerates_nutritionally_poor");
    d.fertility_requirement = opt_str(row, "fertility_requirement");
    d.moisture_use = opt_str(row, "moisture_use");
    d.anaerobic_tolerance = opt_str(row, "anaerobic_tolerance");
    d.root_depth_min_cm = opt_f32(row, "root_depth_min_cm");
    d.salinity_tolerance = opt_str(row, "salinity_tolerance");
    d.stratum = opt_str(row, "stratum");
    d.succession_stage = opt_str(row, "succession_stage");
    d.stratum_confidence = opt_f32(row, "stratum_confidence");
    d.succession_confidence = opt_f32(row, "succession_confidence");
    d.nitrogen_fixer = opt_bool(row, "nitrogen_fixer");
    d.ecological_system = opt_str(row, "ecological_system");
    d.mycorrhizal_type = opt_str(row, "mycorrhizal_type");
    d.grime_strategy = opt_str(row, "grime_strategy");
    d.raunkiaer_life_form = opt_str(row, "raunkiaer_life_form");
    d.cn_ratio = opt_str(row, "cn_ratio");
    d.allelopathic = opt_bool(row, "allelopathic");
    d.root_system_type = opt_str(row, "root_system_type");
    d.taproot_persistent = opt_bool(row, "taproot_persistent");
    d.edibility_rating = opt_i32(row, "edibility_rating");
    d.medicinal_rating = opt_i32(row, "medicinal_rating");
    d.other_uses_rating = opt_i32(row, "other_uses_rating");
    d.attracts_wildlife = opt_bool(row, "attracts_wildlife");
    d.scented = opt_bool(row, "scented");
}

fn fill_propagation_and_risk(d: &mut SpeciesDetail, row: &HashMap<String, String>) {
    d.propagated_by_seed = opt_bool(row, "propagated_by_seed");
    d.propagated_by_cuttings = opt_bool(row, "propagated_by_cuttings");
    d.propagated_by_bare_root = opt_bool(row, "propagated_by_bare_root");
    d.propagated_by_container = opt_bool(row, "propagated_by_container");
    d.propagated_by_sprigs = opt_bool(row, "propagated_by_sprigs");
    d.propagated_by_bulb = opt_bool(row, "propagated_by_bulb");
    d.propagated_by_sod = opt_bool(row, "propagated_by_sod");
    d.propagated_by_tubers = opt_bool(row, "propagated_by_tubers");
    d.propagated_by_corm = opt_bool(row, "propagated_by_corm");
    d.cold_stratification_required = opt_bool(row, "cold_stratification_required");
    d.vegetative_spread_rate = opt_str(row, "vegetative_spread_rate");
    d.seed_spread_rate = opt_str(row, "seed_spread_rate");
    d.propagation_method = opt_str(row, "propagation_method");
    d.sowing_period = opt_str(row, "sowing_period");
    d.harvest_period = opt_str(row, "harvest_period");
    d.dormancy_conditions = opt_str(row, "dormancy_conditions");
    d.management_types = opt_str(row, "management_types");
    d.fruit_type = opt_str(row, "fruit_type");
    d.fruit_seed_color = opt_str(row, "fruit_seed_color");
    d.fruit_seed_period_begin = opt_str(row, "fruit_seed_period_begin");
    d.fruit_seed_period_end = opt_str(row, "fruit_seed_period_end");
    d.fruit_seed_abundance = opt_str(row, "fruit_seed_abundance");
    d.fruit_seed_persistence = opt_bool(row, "fruit_seed_persistence");
    d.seed_mass_mg = opt_f32(row, "seed_mass_mg");
    d.seed_length_mm = opt_f32(row, "seed_length_mm");
    d.seed_germination_rate = opt_f32(row, "seed_germination_rate");
    d.seed_dispersal_mechanism = opt_str(row, "seed_dispersal_mechanism");
    d.seed_storage_behaviour = opt_str(row, "seed_storage_behaviour");
    d.seed_dormancy_type = opt_str(row, "seed_dormancy_type");
    d.seed_dormancy_depth = opt_str(row, "seed_dormancy_depth");
    d.serotinous = opt_bool(row, "serotinous");
    d.seedbank_type = opt_str(row, "seedbank_type");
    d.leaf_type = opt_str(row, "leaf_type");
    d.leaf_compoundness = opt_str(row, "leaf_compoundness");
    d.leaf_shape = opt_str(row, "leaf_shape");
    d.sla_mm2_mg = opt_f32(row, "sla_mm2_mg");
    d.ldmc_g_g = opt_f32(row, "ldmc_g_g");
    d.leaf_nitrogen_mg_g = opt_f32(row, "leaf_nitrogen_mg_g");
    d.leaf_carbon_mg_g = opt_f32(row, "leaf_carbon_mg_g");
    d.leaf_phosphorus_mg_g = opt_f32(row, "leaf_phosphorus_mg_g");
    d.leaf_dry_mass_mg = opt_f32(row, "leaf_dry_mass_mg");
    d.pollination_syndrome = opt_str(row, "pollination_syndrome");
    d.sexual_system = opt_str(row, "sexual_system");
    d.mating_system = opt_str(row, "mating_system");
    d.self_fertile = opt_bool(row, "self_fertile");
    d.reproductive_type = opt_str(row, "reproductive_type");
    d.clonal_growth_form = opt_str(row, "clonal_growth_form");
    d.storage_organ = opt_str(row, "storage_organ");
    d.toxicity = opt_str(row, "toxicity");
    d.invasive_potential = opt_str(row, "invasive_potential");
    d.biogeographic_status = opt_str(row, "biogeographic_status");
    d.noxious_status = opt_bool(row, "noxious_status");
    d.invasive_usda = opt_bool(row, "invasive_usda");
    d.weed_potential = opt_bool(row, "weed_potential");
    d.fire_resistant = opt_bool(row, "fire_resistant");
    d.fire_tolerance = opt_str(row, "fire_tolerance");
    d.hedge_tolerance = opt_str(row, "hedge_tolerance");
    d.native_distribution = opt_str(row, "native_distribution");
    d.introduced_distribution = opt_str(row, "introduced_distribution");
    d.climate_zones = opt_str(row, "climate_zones");
    d.conservation_status = opt_str(row, "conservation_status");
    d.image_urls = opt_str(row, "image_urls");
    d.ellenberg_light = opt_f32(row, "ellenberg_light");
    d.ellenberg_temperature = opt_f32(row, "ellenberg_temperature");
    d.ellenberg_moisture = opt_f32(row, "ellenberg_moisture");
    d.ellenberg_reaction = opt_f32(row, "ellenberg_reaction");
    d.ellenberg_nitrogen = opt_f32(row, "ellenberg_nitrogen");
    d.ellenberg_salt = opt_f32(row, "ellenberg_salt");
    d.overall_confidence = opt_f32(row, "overall_confidence");
    d.data_quality_tier = opt_str(row, "data_quality_tier");
    d.wood_density_g_cm3 = opt_f32(row, "wood_density_g_cm3");
    d.photosynthesis_pathway = opt_str(row, "photosynthesis_pathway");
}
