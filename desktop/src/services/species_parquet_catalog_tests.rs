use std::collections::HashMap;
use std::path::PathBuf;
use std::process::Command;

use super::super::parquet_wire::lookup_parquet_detail_by_slug_from_bytes;
use super::*;

struct Spec<'a> {
    slug: &'a str,
    canonical: &'a str,
    en: Option<&'a str>,
    syns: &'a [&'a str],
    other: &'a [(&'a str, &'a str)],
    family: &'a str,
    uses: &'a str,
    locales: u32,
    score: Option<i32>,
}

fn make_entry(name: &str, is_primary: bool, display_order: i32) -> LocaleNameEntry {
    LocaleNameEntry {
        common_name: name.to_owned(),
        normalized_name: normalize_catalog_query(name),
        is_primary,
        display_order,
    }
}

fn sp(s: Spec<'_>) -> IndexedSpecies {
    let mut names_by_locale: HashMap<String, Vec<LocaleNameEntry>> = HashMap::new();
    let mut en_list = Vec::new();
    if let Some(p) = s.en {
        en_list.push(make_entry(p, true, 0));
    }
    for (i, syn) in s.syns.iter().enumerate() {
        en_list.push(make_entry(syn, false, (i + 1) as i32));
    }
    if !en_list.is_empty() {
        names_by_locale.insert("en".to_owned(), en_list);
    }
    for (loc, n) in s.other {
        names_by_locale
            .entry((*loc).to_owned())
            .or_default()
            .push(make_entry(n, true, 0));
    }
    IndexedSpecies {
        id: format!("id-{}", s.slug),
        slug: s.slug.to_owned(),
        canonical_name: s.canonical.to_owned(),
        canonical_norm: normalize_catalog_query(s.canonical),
        default_common_name: s.en.map(str::to_owned),
        family_norm: s.family.to_lowercase(),
        uses_norm: s.uses.to_lowercase(),
        locale_count: s.locales,
        browse_score: s.score,
        meta: SpeciesCardMeta::default(),
        names_by_locale,
    }
}

fn simple(
    slug: &str,
    canonical: &str,
    en: Option<&str>,
    locales: u32,
    score: Option<i32>,
) -> IndexedSpecies {
    sp(Spec {
        slug,
        canonical,
        en,
        syns: &[],
        other: &[],
        family: "",
        uses: "",
        locales,
        score,
    })
}

#[test]
fn all_8_ranking_tiers_and_non_primary_synonym_tier6() {
    let cat = ParquetSpeciesCatalog::from_species(vec![
        simple("t1", "Malus domestica", Some("Apple"), 11, Some(95)),
        simple("t2", "Applea vera", Some("Unrelated"), 5, None),
        simple("t3", "Malus sylvestris", Some("Apple tree"), 4, None),
        simple("t4", "Annona squamosa", Some("Sugar apple"), 3, None),
        simple(
            "t5",
            "Syzygium samarangense",
            Some("Wax appleberry"),
            2,
            None,
        ),
        sp(Spec {
            slug: "t6-syn",
            canonical: "Pyrus malus",
            en: Some("Orchard pome"),
            syns: &["Apple"],
            other: &[],
            family: "",
            uses: "",
            locales: 9,
            score: None,
        }),
        sp(Spec {
            slug: "t6-other",
            canonical: "Malus sieversii",
            en: Some("Wild crab"),
            syns: &[],
            other: &[("fr", "Apple")],
            family: "",
            uses: "",
            locales: 8,
            score: None,
        }),
        simple("t7", "Ananas comosus", Some("Pineapple"), 10, None),
        sp(Spec {
            slug: "t8",
            canonical: "Ficus carica",
            en: Some("Fig"),
            syns: &[],
            other: &[],
            family: "Moraceae",
            uses: "apple cider companion",
            locales: 6,
            score: None,
        }),
    ]);
    let hits = cat.search("apple", "en", 20);
    let tiers: Vec<(&str, u8)> = hits.iter().map(|h| (h.slug.as_str(), h.tier)).collect();
    assert_eq!(
        tiers,
        vec![
            ("t1", 1),
            ("t2", 2),
            ("t3", 3),
            ("t4", 4),
            ("t5", 5),
            ("t6-syn", 6),
            ("t6-other", 6),
            ("t7", 7),
            ("t8", 8)
        ]
    );
}

#[test]
fn browse_phase2_sorts_by_coalesce_display_name() {
    let browse = ParquetSpeciesCatalog::from_species(vec![
        simple("rated", "Zea mays", Some("Corn"), 10, Some(50)),
        simple("unrated-b", "Acer rubrum", Some("Red maple"), 5, None),
        simple("unrated-a", "Quercus robur", Some("Acorn oak"), 5, None),
        simple("unrated-unnamed", "Abies alba", None, 1, None),
    ]);
    let slugs: Vec<String> = browse
        .search("", "en", 10)
        .into_iter()
        .map(|h| h.slug)
        .collect();
    assert_eq!(
        slugs,
        vec!["rated", "unrated-a", "unrated-b", "unrated-unnamed"]
    );
}

#[test]
fn canopi_search_text_normalization_matches_diacritics_and_japanese_kana() {
    assert_eq!(
        normalize_catalog_query("Châtaignier"),
        normalize_catalog_query("chataignier")
    );
    assert_eq!(
        normalize_catalog_query("りんご"),
        normalize_catalog_query("リンゴ")
    );
    assert_eq!(
        normalize_catalog_query("りんご"),
        normalize_catalog_query("ﾘﾝｺﾞ")
    );
}

#[test]
fn ranking_corpus_2_1_q48_all_10_queries_parity() {
    let cat = ParquetSpeciesCatalog::from_species(vec![
        sp(Spec {
            slug: "malus-domestica",
            canonical: "Malus domestica",
            en: Some("Apple"),
            syns: &[],
            other: &[("fr", "Pommier"), ("ja", "リンゴ")],
            family: "Rosaceae",
            uses: "fruit",
            locales: 11,
            score: Some(98),
        }),
        sp(Spec {
            slug: "castanea-sativa",
            canonical: "Castanea sativa",
            en: Some("Sweet chestnut"),
            syns: &[],
            other: &[("fr", "Châtaignier")],
            family: "Fagaceae",
            uses: "nut",
            locales: 9,
            score: Some(88),
        }),
        simple(
            "quercus-robur",
            "Quercus robur",
            Some("English oak"),
            10,
            Some(92),
        ),
        simple(
            "quercus-alba",
            "Quercus alba",
            Some("White oak"),
            7,
            Some(80),
        ),
        sp(Spec {
            slug: "solanum-lycopersicum",
            canonical: "Solanum lycopersicum",
            en: Some("Tomato"),
            syns: &[],
            other: &[("es", "Tomate")],
            family: "Solanaceae",
            uses: "vegetable",
            locales: 11,
            score: Some(96),
        }),
        sp(Spec {
            slug: "juglans-regia",
            canonical: "Juglans regia",
            en: Some("Common walnut"),
            syns: &[],
            other: &[("de", "Walnuss")],
            family: "Juglandaceae",
            uses: "nut",
            locales: 10,
            score: Some(89),
        }),
        sp(Spec {
            slug: "trifolium-repens",
            canonical: "Trifolium repens",
            en: Some("White clover"),
            syns: &[],
            other: &[],
            family: "Fabaceae",
            uses: "nitrogen fixer",
            locales: 9,
            score: Some(85),
        }),
    ]);
    assert_eq!(cat.search("apple", "en", 5)[0].slug, "malus-domestica");
    assert_eq!(cat.search("quercus", "en", 5)[0].slug, "quercus-robur");
    assert_eq!(
        cat.search("sweet chestnut", "en", 5)[0].slug,
        "castanea-sativa"
    );
    assert_eq!(
        cat.search("chataignier", "fr", 5)[0].slug,
        "castanea-sativa"
    );
    assert_eq!(
        cat.search("châtaignier", "fr", 5)[0].slug,
        "castanea-sativa"
    );
    assert_eq!(cat.search("りんご", "ja", 5)[0].slug, "malus-domestica");
    assert_eq!(cat.search("リンゴ", "ja", 5)[0].slug, "malus-domestica");
    assert_eq!(
        cat.search("tomate", "es", 5)[0].slug,
        "solanum-lycopersicum"
    );
    assert_eq!(cat.search("walnuss", "de", 5)[0].slug, "juglans-regia");
    assert_eq!(
        cat.search("nitrogen fixer", "en", 5)[0].slug,
        "trifolium-repens"
    );
    assert_eq!(cat.search("", "en", 5)[0].slug, "malus-domestica");
}

#[test]
fn reads_real_generate_web_catalog_parquet_shards_with_projection_and_detail_lookup() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("desktop has repo root parent")
        .to_path_buf();
    let script = repo_root.join("scripts/generate-web-catalog.py");
    let py = r#"
import importlib.util, json, sys, tempfile
from pathlib import Path
spec = importlib.util.spec_from_file_location("gwc", sys.argv[1])
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
species_cols = ["id", "slug", "canonical_name", "common_name", "normalized_canonical_name", "family", "uses", "locale_count", "browse_score", "height_max_m", "description"]
species_rows = [
    {"id": "sp-1", "slug": "malus-domestica", "canonical_name": "Malus domestica", "common_name": "Apple", "normalized_canonical_name": "malus domestica", "family": "Rosaceae", "uses": "fruit", "locale_count": "11", "browse_score": "98", "height_max_m": "8.5", "description": "Cultivated apple tree"},
    {"id": "sp-2", "slug": "castanea-sativa", "canonical_name": "Castanea sativa", "common_name": "Sweet chestnut", "normalized_canonical_name": "castanea sativa", "family": "Fagaceae", "uses": "nut", "locale_count": "9", "browse_score": "88", "height_max_m": "30.0", "description": "European sweet chestnut"},
]
name_cols = ["species_id", "language", "common_name", "normalized_name", "is_primary", "display_order"]
name_rows = [
    {"species_id": "sp-1", "language": "en", "common_name": "Apple", "normalized_name": "apple", "is_primary": True, "display_order": 0},
    {"species_id": "sp-1", "language": "ja", "common_name": "リンゴ", "normalized_name": "りんこ", "is_primary": True, "display_order": 0},
    {"species_id": "sp-2", "language": "fr", "common_name": "Châtaignier", "normalized_name": "chataignier", "is_primary": True, "display_order": 0},
]
with tempfile.TemporaryDirectory() as td:
    sp_path = Path(td) / "species-0000.parquet"
    nm_path = Path(td) / "names-0000.parquet"
    mod.write_simple_parquet(sp_path, species_cols, species_rows, row_group_size=1)
    mod.write_simple_parquet(nm_path, name_cols, name_rows, row_group_size=2)
    sys.stdout.write(json.dumps({"species_hex": sp_path.read_bytes().hex(), "names_hex": nm_path.read_bytes().hex()}))
"#;
    let py_bin = if cfg!(windows) { "python" } else { "python3" };
    let output = Command::new(py_bin)
        .arg("-c")
        .arg(py)
        .arg(&script)
        .output()
        .expect("python3 runs");
    assert!(
        output.status.success(),
        "python3 failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );
    let payload: serde_json::Value = serde_json::from_slice(&output.stdout).expect("valid JSON");
    let species_bytes = hex_to_bytes(payload["species_hex"].as_str().expect("species_hex"));
    let names_bytes = hex_to_bytes(payload["names_hex"].as_str().expect("names_hex"));

    let catalog =
        ParquetSpeciesCatalog::load_from_parquet_bytes(&[&species_bytes], &[&names_bytes])
            .expect("load real generate-web-catalog.py parquet shards");
    assert_eq!(catalog.len(), 2);
    assert_eq!(catalog.search("りんご", "ja", 5)[0].slug, "malus-domestica");
    assert_eq!(
        catalog.search("châtaignier", "fr", 5)[0].slug,
        "castanea-sativa"
    );

    let empty = ParquetSpeciesCatalog::load_from_parquet_shards(&[], &[]).expect("empty shards");
    assert!(empty.is_empty());
    assert!(
        super::super::parquet_wire::lookup_parquet_detail_by_slug(&[], "none")
            .expect("empty lookup")
            .is_none()
    );
    let detail = lookup_parquet_detail_by_slug_from_bytes(&species_bytes, "castanea-sativa")
        .expect("detail lookup succeeds")
        .expect("castanea-sativa found");
    assert_eq!(detail.get("height_max_m").map(String::as_str), Some("30.0"));
    assert_eq!(
        detail.get("description").map(String::as_str),
        Some("European sweet chestnut")
    );

    assert_handle_and_detail(catalog, &detail);
}

fn assert_handle_and_detail(catalog: ParquetSpeciesCatalog, detail: &HashMap<String, String>) {
    let handle =
        super::super::species_parquet_adapter::ParquetCatalogHandle::from_parts_with_images(
            catalog,
            Vec::new(),
            HashMap::new(),
        );
    let common = handle.common_names_for_canonical_names(&["Malus domestica".to_owned()], "ja");
    assert_eq!(
        common.get("Malus domestica").map(String::as_str),
        Some("リンゴ")
    );
    let loc_names = handle.locale_common_names_for_canonical_name("Malus domestica", "en");
    assert_eq!(loc_names.len(), 1);
    assert_eq!(loc_names[0].name, "Apple");
    assert!(
        handle
            .filter_options()
            .families
            .contains(&"Rosaceae".to_owned())
    );
    assert_eq!(
        handle
            .dynamic_filter_options(&["habit".to_owned()], "en")
            .len(),
        1
    );
    let req = canopi_types::species::SpeciesSearchRequest {
        text: "りんご".to_owned(),
        filters: Default::default(),
        cursor: None,
        limit: 10,
        sort: canopi_types::species::Sort::Recommended,
        locale: "ja".to_owned(),
        include_total: true,
    };
    let page = handle.search_species(&req, &std::collections::HashSet::new());
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].slug, "malus-domestica");
    let mapped = super::super::species_parquet_detail::row_to_species_detail(
        detail,
        Some("Châtaignier".to_owned()),
    );
    assert_eq!(mapped.height_max_m, Some(30.0));
    assert_eq!(mapped.common_name.as_deref(), Some("Châtaignier"));
}

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("valid hex"))
        .collect()
}

#[test]
fn open_dir_loads_real_parquet_catalog_with_cards_filters_sorts_habits_and_images() {
    let repo_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .expect("desktop has repo root parent")
        .to_path_buf();
    let script = repo_root.join("scripts/generate-web-catalog.py");
    let out_dir = std::env::temp_dir().join(format!("canopi-pq-e2e-{}", std::process::id()));
    let py = r#"
import importlib.util, sys
from pathlib import Path
spec = importlib.util.spec_from_file_location("gwc", sys.argv[1])
mod = importlib.util.module_from_spec(spec)
spec.loader.exec_module(mod)
root = Path(sys.argv[2])
for sub in ("species", "names", "images"):
    (root / sub).mkdir(parents=True, exist_ok=True)
sp_cols = [
    "id", "slug", "canonical_name", "common_name", "normalized_canonical_name",
    "family", "genus", "uses", "locale_count", "browse_score",
    "height_max_m", "width_max_m", "hardiness_zone_min", "hardiness_zone_max",
    "growth_rate", "stratum", "habit", "climate_zones", "life_cycles",
    "edibility_rating", "medicinal_rating", "nitrogen_fixer", "woody",
    "tolerates_full_sun", "tolerates_semi_shade", "tolerates_full_shade",
    "tolerates_light_soil", "tolerates_medium_soil", "tolerates_heavy_soil",
]
sp_rows = [
    {
        "id": "sp-1", "slug": "malus-domestica", "canonical_name": "Malus domestica",
        "common_name": "Apple", "normalized_canonical_name": "malus domestica",
        "family": "Rosaceae", "genus": "Malus", "uses": "fruit", "locale_count": "11", "browse_score": "98",
        "height_max_m": "8.5", "width_max_m": "6.0", "hardiness_zone_min": "3", "hardiness_zone_max": "8",
        "growth_rate": "medium", "stratum": "subcanopy", "habit": "tree",
        "climate_zones": ["temperate"], "life_cycles": ["perennial"],
        "edibility_rating": "5", "medicinal_rating": "2", "nitrogen_fixer": False, "woody": True,
        "tolerates_full_sun": True, "tolerates_semi_shade": False, "tolerates_full_shade": False,
        "tolerates_light_soil": False, "tolerates_medium_soil": True, "tolerates_heavy_soil": False,
    },
    {
        "id": "sp-2", "slug": "alnus-glutinosa", "canonical_name": "Alnus glutinosa",
        "common_name": "Common alder", "normalized_canonical_name": "alnus glutinosa",
        "family": "Betulaceae", "genus": "Alnus", "uses": "timber", "locale_count": "8", "browse_score": "80",
        "height_max_m": "25.0", "width_max_m": "10.0", "hardiness_zone_min": "3", "hardiness_zone_max": "7",
        "growth_rate": "fast", "stratum": "canopy", "habit": "tree",
        "climate_zones": ["boreal"], "life_cycles": ["perennial"],
        "edibility_rating": "0", "medicinal_rating": "1", "nitrogen_fixer": True, "woody": True,
        "tolerates_full_sun": True, "tolerates_semi_shade": True, "tolerates_full_shade": False,
        "tolerates_light_soil": False, "tolerates_medium_soil": True, "tolerates_heavy_soil": True,
    },
]
nm_cols = ["species_id", "language", "common_name", "normalized_name", "is_primary", "display_order"]
nm_rows = [
    {"species_id": "sp-1", "language": "en", "common_name": "Apple", "normalized_name": "apple", "is_primary": True, "display_order": 0},
    {"species_id": "sp-2", "language": "en", "common_name": "Common alder", "normalized_name": "common alder", "is_primary": True, "display_order": 0},
]
im_cols = ["species_id", "url", "sort_order"]
im_rows = [
    {"species_id": "sp-1", "url": "https://upload.wikimedia.org/apple-2.jpg", "sort_order": 2},
    {"species_id": "sp-1", "url": "https://upload.wikimedia.org/apple-1.jpg", "sort_order": 1},
]
mod.write_simple_parquet(root / "species/species-0000.parquet", sp_cols, sp_rows, row_group_size=1)
mod.write_simple_parquet(root / "names/names-0000.parquet", nm_cols, nm_rows, row_group_size=2)
mod.write_simple_parquet(root / "images/images-0000.parquet", im_cols, im_rows, row_group_size=2)
"#;
    let py_bin = if cfg!(windows) { "python" } else { "python3" };
    let out = Command::new(py_bin)
        .arg("-c")
        .arg(py)
        .arg(&script)
        .arg(&out_dir)
        .output()
        .expect("python runs");
    assert!(
        out.status.success(),
        "{}",
        String::from_utf8_lossy(&out.stderr)
    );

    let handle = super::super::species_parquet_adapter::ParquetCatalogHandle::open_dir(&out_dir)
        .expect("open_dir succeeds");
    let _ = std::fs::remove_dir_all(&out_dir);
    assert_open_dir_cards_filters_sorts_and_images(&handle);
}

fn assert_open_dir_cards_filters_sorts_and_images(
    handle: &super::super::species_parquet_adapter::ParquetCatalogHandle,
) {
    let opts = handle.filter_options();
    assert_eq!(opts.families, vec!["Betulaceae", "Rosaceae"]);
    assert_eq!(opts.habits, vec!["tree"]);
    assert_eq!(opts.climate_zones, vec!["boreal", "temperate"]);
    assert!(opts.sun_tolerances.contains(&"full_sun".to_owned()));
    assert!(opts.soil_tolerances.contains(&"heavy".to_owned()));

    let habits = handle.habits_for_canonical_names(&["Malus domestica".to_owned()]);
    assert_eq!(
        habits.get("Malus domestica").map(String::as_str),
        Some("tree")
    );

    let imgs = handle.images_for_canonical_name("Malus domestica");
    assert_eq!(imgs.len(), 2);
    assert_eq!(imgs[0].url, "https://upload.wikimedia.org/apple-1.jpg");

    let mut req = canopi_types::species::SpeciesSearchRequest {
        text: String::new(),
        filters: Default::default(),
        cursor: None,
        limit: 10,
        sort: canopi_types::species::Sort::Height,
        locale: "en".to_owned(),
        include_total: true,
    };
    let by_height = handle.search_species(&req, &std::collections::HashSet::new());
    assert_eq!(by_height.items[0].slug, "alnus-glutinosa");
    assert_eq!(by_height.items[0].family.as_deref(), Some("Betulaceae"));
    assert_eq!(by_height.items[0].height_max_m, Some(25.0));

    req.sort = canopi_types::species::Sort::Edibility;
    assert_eq!(
        handle
            .search_species(&req, &std::collections::HashSet::new())
            .items[0]
            .slug,
        "malus-domestica"
    );

    req.filters.nitrogen_fixer = Some(true);
    req.filters.climate_zones = Some(vec!["boreal".to_owned()]);
    req.filters.soil_tolerances = Some(vec!["heavy".to_owned()]);
    let filtered = handle.search_species(&req, &std::collections::HashSet::new());
    assert_eq!(filtered.items.len(), 1);
    assert_eq!(filtered.items[0].slug, "alnus-glutinosa");
}

pub(crate) fn test_parquet_plant_db() -> crate::db::PlantDb {
    let sp_m = sp(Spec {
        slug: "malus-domestica",
        canonical: "Malus domestica",
        en: Some("Apple"),
        syns: &[],
        other: &[("fr", "Pommier")],
        family: "Rosaceae",
        uses: "fruit",
        locales: 11,
        score: Some(98),
    });
    let mut sp_m = sp_m;
    sp_m.meta.family = Some("Rosaceae".to_owned());
    sp_m.meta.habit = Some("tree".to_owned());
    sp_m.names_by_locale
        .entry("fr".to_owned())
        .or_default()
        .push(make_entry("Pomme", false, 1));
    let mut lav = sp(Spec {
        slug: "lavandula-angustifolia",
        canonical: "Lavandula angustifolia",
        en: Some("English lavender"),
        syns: &[],
        other: &[],
        family: "Lamiaceae",
        uses: "herb",
        locales: 10,
        score: Some(80),
    });
    lav.meta.family = Some("Lamiaceae".to_owned());
    lav.meta.habit = Some("shrub".to_owned());
    let handle =
        super::super::species_parquet_adapter::ParquetCatalogHandle::from_parts_with_images(
            ParquetSpeciesCatalog::from_species(vec![sp_m, lav]),
            Vec::new(),
            HashMap::new(),
        );
    crate::db::PlantDb::available_parquet(std::sync::Arc::new(handle))
}
