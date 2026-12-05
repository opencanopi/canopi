use std::collections::HashMap;

use canopi_types::species::{
    CommonNameEntry, DynamicFilterOptions, FilterOptions, SpeciesDetail, SpeciesImage,
};

use crate::db::PlantDb;
use crate::services::species_parquet_adapter::require_parquet_handle;

pub fn get_common_names(
    plant_db: &PlantDb,
    canonical_names: Vec<String>,
    locale: String,
) -> Result<HashMap<String, String>, String> {
    Ok(require_parquet_handle(plant_db)?
        .common_names_for_canonical_names(&canonical_names, &locale))
}

pub fn get_species_habits(
    plant_db: &PlantDb,
    canonical_names: Vec<String>,
) -> Result<HashMap<String, String>, String> {
    Ok(require_parquet_handle(plant_db)?.habits_for_canonical_names(&canonical_names))
}

pub fn get_species_batch(
    plant_db: &PlantDb,
    canonical_names: Vec<String>,
    locale: String,
) -> Result<Vec<SpeciesDetail>, String> {
    require_parquet_handle(plant_db)?.details_for_canonical_names(&canonical_names, &locale)
}

pub fn get_filter_options(plant_db: &PlantDb) -> Result<FilterOptions, String> {
    Ok(require_parquet_handle(plant_db)?.filter_options())
}

pub fn get_dynamic_filter_options(
    plant_db: &PlantDb,
    fields: Vec<String>,
    locale: String,
) -> Result<Vec<DynamicFilterOptions>, String> {
    Ok(require_parquet_handle(plant_db)?.dynamic_filter_options(&fields, &locale))
}

pub fn get_species_images(
    plant_db: &PlantDb,
    canonical_name: String,
) -> Result<Vec<SpeciesImage>, String> {
    Ok(require_parquet_handle(plant_db)?.images_for_canonical_name(&canonical_name))
}

pub fn get_locale_common_names(
    plant_db: &PlantDb,
    canonical_name: String,
    locale: String,
) -> Result<Vec<CommonNameEntry>, String> {
    Ok(require_parquet_handle(plant_db)?
        .locale_common_names_for_canonical_name(&canonical_name, &locale))
}

#[cfg(test)]
mod tests {
    use super::{get_filter_options, get_species_batch};
    use crate::db::PlantDb;
    use crate::services::species_parquet_adapter::test_parquet_plant_db;

    #[test]
    fn get_species_batch_skips_missing_species() {
        let plant_db = test_parquet_plant_db();
        let batch = get_species_batch(
            &plant_db,
            vec!["Missing species".to_owned()],
            "en".to_owned(),
        )
        .unwrap();
        assert!(batch.is_empty());
    }

    #[test]
    fn get_species_batch_refuses_oversized_batches_before_any_lookup() {
        let plant_db = test_parquet_plant_db();
        let names: Vec<String> = (0..501).map(|index| format!("Species {index}")).collect();
        let error = get_species_batch(&plant_db, names, "en".to_owned()).unwrap_err();
        assert!(error.contains("maximum of 500"), "{error}");
    }

    #[test]
    fn get_species_batch_propagates_detail_failures_for_present_species() {
        let plant_db = PlantDb::corrupt();
        let error = get_species_batch(
            &plant_db,
            vec!["Malus domestica".to_owned()],
            "en".to_owned(),
        )
        .unwrap_err();
        assert!(!error.is_empty());
    }

    #[test]
    fn get_filter_options_reports_database_errors() {
        let plant_db = PlantDb::corrupt();
        let error = get_filter_options(&plant_db).unwrap_err();
        assert!(!error.is_empty());
    }
}
