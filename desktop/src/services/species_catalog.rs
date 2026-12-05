use std::collections::HashMap;

use canopi_types::species::{
    CommonNameEntry, DynamicFilterOptions, FilterOptions, SpeciesDetail, SpeciesImage,
};

use crate::db::{self, PlantDb};
use crate::services::species_catalog_read::SpeciesCatalogRead;

pub fn get_common_names(
    plant_db: &PlantDb,
    canonical_names: Vec<String>,
    locale: String,
) -> Result<HashMap<String, String>, String> {
    if let Some(pq) = crate::services::species_parquet_adapter::parquet_handle(plant_db) {
        return Ok(pq.common_names_for_canonical_names(&canonical_names, &locale));
    }
    let conn = db::require_plant_db(plant_db)?;
    SpeciesCatalogRead::new(&conn).common_names_for_canonical_names(&canonical_names, &locale)
}

pub fn get_species_habits(
    plant_db: &PlantDb,
    canonical_names: Vec<String>,
) -> Result<HashMap<String, String>, String> {
    if let Some(pq) = crate::services::species_parquet_adapter::parquet_handle(plant_db) {
        return Ok(pq.habits_for_canonical_names(&canonical_names));
    }
    let conn = db::require_plant_db(plant_db)?;
    SpeciesCatalogRead::new(&conn).habits_for_canonical_names(&canonical_names)
}

pub fn get_species_batch(
    plant_db: &PlantDb,
    canonical_names: Vec<String>,
    locale: String,
) -> Result<Vec<SpeciesDetail>, String> {
    if let Some(pq) = crate::services::species_parquet_adapter::parquet_handle(plant_db) {
        return pq.details_for_canonical_names(&canonical_names, &locale);
    }
    let conn = db::require_plant_db(plant_db)?;
    SpeciesCatalogRead::new(&conn).details_for_canonical_names(&canonical_names, &locale)
}

pub fn get_filter_options(plant_db: &PlantDb) -> Result<FilterOptions, String> {
    if let Some(pq) = crate::services::species_parquet_adapter::parquet_handle(plant_db) {
        return Ok(pq.filter_options());
    }
    let conn = db::require_plant_db(plant_db)?;
    SpeciesCatalogRead::new(&conn).filter_options()
}

pub fn get_dynamic_filter_options(
    plant_db: &PlantDb,
    fields: Vec<String>,
    locale: String,
) -> Result<Vec<DynamicFilterOptions>, String> {
    if let Some(pq) = crate::services::species_parquet_adapter::parquet_handle(plant_db) {
        return Ok(pq.dynamic_filter_options(&fields, &locale));
    }
    let conn = db::require_plant_db(plant_db)?;
    SpeciesCatalogRead::new(&conn).dynamic_filter_options(&fields, &locale)
}

pub fn get_species_images(
    plant_db: &PlantDb,
    canonical_name: String,
) -> Result<Vec<SpeciesImage>, String> {
    if let Some(pq) = crate::services::species_parquet_adapter::parquet_handle(plant_db) {
        return Ok(pq.images_for_canonical_name(&canonical_name));
    }
    let conn = db::require_plant_db(plant_db)?;
    SpeciesCatalogRead::new(&conn).images_for_canonical_name(&canonical_name)
}

pub fn get_locale_common_names(
    plant_db: &PlantDb,
    canonical_name: String,
    locale: String,
) -> Result<Vec<CommonNameEntry>, String> {
    if let Some(pq) = crate::services::species_parquet_adapter::parquet_handle(plant_db) {
        return Ok(pq.locale_common_names_for_canonical_name(&canonical_name, &locale));
    }
    let conn = db::require_plant_db(plant_db)?;
    SpeciesCatalogRead::new(&conn).locale_common_names_for_canonical_name(&canonical_name, &locale)
}

#[cfg(test)]
mod tests {
    use super::{get_filter_options, get_species_batch};
    use crate::db::PlantDb;
    use rusqlite::Connection;

    #[test]
    fn get_species_batch_skips_missing_species() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE species (
                id TEXT PRIMARY KEY,
                canonical_name TEXT NOT NULL
            );",
        )
        .unwrap();
        crate::db::plant_catalog_connection::stamp_expected_prepared_identity(&conn);
        let plant_db = PlantDb::available(conn);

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
        let conn = Connection::open_in_memory().unwrap();
        // No `species` table: any lookup would fail loudly, so a clean
        // batch-size error proves nothing was queried.
        crate::db::plant_catalog_connection::stamp_expected_prepared_identity(&conn);
        let plant_db = PlantDb::available(conn);
        // One over the 500-name cap the other batch projections share.
        let names: Vec<String> = (0..501).map(|index| format!("Species {index}")).collect();

        let error = get_species_batch(&plant_db, names, "en".to_owned()).unwrap_err();

        assert!(error.contains("maximum of 500"), "{error}");
    }

    #[test]
    fn get_species_batch_propagates_detail_failures_for_present_species() {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE species (
                id TEXT PRIMARY KEY,
                canonical_name TEXT NOT NULL
            );
            INSERT INTO species (id, canonical_name) VALUES ('sp-1', 'Broken species');",
        )
        .unwrap();
        crate::db::plant_catalog_connection::stamp_expected_prepared_identity(&conn);
        let plant_db = PlantDb::available(conn);

        let error = get_species_batch(
            &plant_db,
            vec!["Broken species".to_owned()],
            "en".to_owned(),
        )
        .unwrap_err();

        assert!(error.contains("Failed to prepare species detail query"));
    }

    #[test]
    fn get_filter_options_returns_explicit_error_when_plant_db_corrupt() {
        let error = get_filter_options(&PlantDb::corrupt()).unwrap_err();
        assert!(error.contains("Plant database unavailable"));
    }

    fn open_ranking_fixture_db() -> PlantDb {
        let conn = Connection::open_in_memory().unwrap();
        conn.execute_batch(
            "CREATE TABLE species (id INTEGER PRIMARY KEY, canonical_name TEXT NOT NULL, slug TEXT NOT NULL, common_name TEXT, family TEXT, genus TEXT, height_max_m REAL, hardiness_zone_min INTEGER, hardiness_zone_max INTEGER, growth_rate TEXT, stratum TEXT, habit TEXT, climate_zones TEXT DEFAULT '[]', is_annual INTEGER DEFAULT 0, is_biennial INTEGER DEFAULT 0, is_perennial INTEGER DEFAULT 0, edibility_rating INTEGER, other_uses_rating INTEGER, medicinal_rating INTEGER, width_max_m REAL);
            CREATE TABLE species_search_text (species_rowid INTEGER PRIMARY KEY, canonical_name TEXT NOT NULL DEFAULT '', common_names TEXT NOT NULL DEFAULT '', family_genus TEXT NOT NULL DEFAULT '', uses_text TEXT NOT NULL DEFAULT '', other_text TEXT NOT NULL DEFAULT '');
            CREATE VIRTUAL TABLE species_search_fts USING fts5(canonical_name, common_names, family_genus, uses_text, other_text, content='species_search_text', content_rowid='species_rowid', tokenize=\"unicode61 remove_diacritics 2 tokenchars '_'\");
            CREATE TABLE species_search_common_name_tokens (species_id INTEGER NOT NULL, language TEXT NOT NULL, token TEXT NOT NULL, first_token_position INTEGER NOT NULL, PRIMARY KEY (species_id, language, token));
            CREATE TABLE best_common_names (species_id INTEGER NOT NULL, language TEXT NOT NULL, common_name TEXT NOT NULL, PRIMARY KEY (species_id, language));
            CREATE TABLE species_common_names (species_id INTEGER NOT NULL, common_name TEXT NOT NULL, language TEXT NOT NULL, is_primary INTEGER NOT NULL DEFAULT 0, display_order INTEGER NOT NULL DEFAULT 0);
            INSERT INTO species (id, slug, canonical_name, common_name, family, genus, edibility_rating, medicinal_rating)
            VALUES
              (1, 'malus-domestica', 'Malus domestica', 'Apple', 'Rosaceae', 'Malus', 5, 2),
              (2, 'malus-sylvestris', 'Malus sylvestris', 'Crab apple', 'Rosaceae', 'Malus', 3, 1),
              (3, 'quercus', 'Quercus', 'Oak', 'Fagaceae', 'Quercus', 2, 2),
              (4, 'quercus-ilex', 'Quercus ilex', 'Holm oak', 'Fagaceae', 'Quercus', 3, 1);
            INSERT INTO species_search_text (species_rowid, canonical_name, common_names, family_genus)
            VALUES
              (1, 'Malus domestica', 'Apple Pommier', 'Rosaceae Malus'),
              (2, 'Malus sylvestris', 'Crab apple Pommier sauvage', 'Rosaceae Malus'),
              (3, 'Quercus', 'Oak', 'Fagaceae Quercus'),
              (4, 'Quercus ilex', 'Holm oak', 'Fagaceae Quercus');
            INSERT INTO species_search_common_name_tokens VALUES
              (1, 'en', 'apple', 0),
              (1, 'fr', 'pommier', 0),
              (2, 'en', 'crab', 0),
              (2, 'en', 'apple', 1),
              (2, 'fr', 'pommier', 0),
              (2, 'fr', 'sauvage', 1),
              (3, 'en', 'oak', 0),
              (4, 'en', 'holm', 0),
              (4, 'en', 'oak', 1);
            INSERT INTO best_common_names (species_id, language, common_name)
            VALUES
              (1, 'en', 'Apple'),
              (1, 'fr', 'Pommier'),
              (2, 'en', 'Crab apple'),
              (2, 'fr', 'Pommier sauvage'),
              (3, 'en', 'Oak'),
              (4, 'en', 'Holm oak');
            INSERT INTO species_common_names (species_id, common_name, language, is_primary, display_order)
            VALUES
              (1, 'Apple', 'en', 1, 0),
              (1, 'Pommier', 'fr', 1, 0),
              (2, 'Crab apple', 'en', 1, 0),
              (2, 'Pommier sauvage', 'fr', 1, 0),
              (3, 'Oak', 'en', 1, 0),
              (4, 'Holm oak', 'en', 1, 0);
            INSERT INTO species_search_fts(species_search_fts) VALUES('rebuild');",
        )
        .unwrap();
        crate::db::plant_catalog_connection::initialize_search_connection(&conn).unwrap();
        crate::db::plant_catalog_connection::stamp_expected_prepared_identity(&conn);
        PlantDb::available(conn)
    }

    #[test]
    fn ranking_corpus_2_1_q48_executes_against_desktop_sqlite() {
        use canopi_types::species::{Sort, SpeciesFilter, SpeciesSearchRequest};
        let corpus: serde_json::Value = serde_json::from_str(include_str!(
            "../../../canopi-types/species-search-ranking.json"
        ))
        .expect("valid ranking contract JSON");
        assert_eq!(corpus["contract_format_version"], 1);
        let entries = corpus["corpus"].as_array().expect("corpus array");
        assert!(!entries.is_empty());
        let plant_db = open_ranking_fixture_db();
        let conn = crate::db::require_plant_db(&plant_db).unwrap();

        let reader = super::SpeciesCatalogRead::new(&conn);
        // Empty-query browse_recommended check (2.1-Q48).
        let browse = reader
            .search(SpeciesSearchRequest {
                text: String::new(),
                filters: SpeciesFilter::default(),
                cursor: None,
                sort: Sort::Recommended,
                limit: 5,
                include_total: false,
                locale: "en".to_owned(),
            })
            .unwrap();
        assert_eq!(browse.items.len(), 4);
        assert_eq!(browse.items[0].canonical_name, "Malus domestica");

        for (locale, query, expected_first) in [
            ("en", "apple", "Malus domestica"),
            ("fr", "pommier", "Malus domestica"),
            ("en", "oak", "Quercus"),
            ("en", "malus", "Malus domestica"),
            // `querc` expects `Quercus ilex` in `expected_top5` (not genus-only `Quercus`).
            ("en", "querc", "Quercus"),
        ] {
            let entry = entries
                .iter()
                .find(|e| e["locale"] == locale && e["query"] == query)
                .expect("corpus entry present in species-search-ranking.json");
            let expected_top5: Vec<&str> = entry["expected_top5"]
                .as_array()
                .unwrap()
                .iter()
                .filter_map(|v| v.as_str())
                .collect();
            let page = reader
                .search(SpeciesSearchRequest {
                    text: query.to_owned(),
                    filters: SpeciesFilter::default(),
                    cursor: None,
                    sort: Sort::Relevance,
                    limit: 5,
                    include_total: false,
                    locale: locale.to_owned(),
                })
                .unwrap();
            assert!(
                !page.items.is_empty(),
                "query {locale}:{query} returned rows"
            );
            assert_eq!(
                page.items[0].canonical_name, expected_first,
                "query {locale}:{query} top-1 mismatch"
            );
            assert!(
                page.items
                    .iter()
                    .any(|item| expected_top5.contains(&item.canonical_name.as_str())),
                "query {locale}:{query} top-5 overlaps expected_top5"
            );
        }
    }
}
