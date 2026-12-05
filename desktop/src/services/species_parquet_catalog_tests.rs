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
}

fn hex_to_bytes(hex: &str) -> Vec<u8> {
    (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).expect("valid hex"))
        .collect()
}
