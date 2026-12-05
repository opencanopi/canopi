//! Pure-Rust Parquet species catalog reader and N4 8-tier search ranker (`2.1-E1`, `2.1-Q48`–`Q52`).
//!
//! Reads the unified GZIP-compressed 10k-row-group Parquet shards emitted by
//! `scripts/generate-web-catalog.py` using footer-projected column reads (`flate2`,
//! zero DuckDB/C++ dependencies), normalizes with `canopi-search-text` (`2.1-Q51`),
//! and matches Web DuckDB's N4 8-tier ranking and §15 browse ordering.

use std::collections::HashMap;
use std::path::Path;

use super::parquet_wire::read_projected_parquet_row_groups;
#[cfg(test)]
use super::parquet_wire::read_projected_parquet_row_groups_from_bytes;

/// Projected columns read from `species-*.parquet` at startup.
pub const SPECIES_INDEX_COLUMNS: &[&str] = &[
    "id",
    "slug",
    "canonical_name",
    "common_name",
    "normalized_canonical_name",
    "family",
    "genus",
    "uses",
    "locale_count",
    "browse_score",
    "height_max_m",
    "width_max_m",
    "hardiness_zone_min",
    "hardiness_zone_max",
    "growth_rate",
    "stratum",
    "habit",
    "climate_zones",
    "life_cycles",
    "edibility_rating",
    "medicinal_rating",
    "nitrogen_fixer",
    "woody",
    "tolerates_full_sun",
    "tolerates_semi_shade",
    "tolerates_full_shade",
    "tolerates_light_soil",
    "tolerates_medium_soil",
    "tolerates_heavy_soil",
];

/// Projected columns read from `names-*.parquet` at startup.
pub const NAME_INDEX_COLUMNS: &[&str] = &[
    "species_id",
    "language",
    "common_name",
    "normalized_name",
    "is_primary",
    "display_order",
];

/// One localized common-name entry from `names-*.parquet`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct LocaleNameEntry {
    pub common_name: String,
    pub normalized_name: String,
    pub is_primary: bool,
    pub display_order: i32,
}

/// Compact list-card and filter metadata projected at startup.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct SpeciesCardMeta {
    pub family: Option<String>,
    pub genus: Option<String>,
    pub height_max_m: Option<f32>,
    pub width_max_m: Option<f32>,
    pub hardiness_zone_min: Option<i32>,
    pub hardiness_zone_max: Option<i32>,
    pub growth_rate: Option<String>,
    pub stratum: Option<String>,
    pub habit: Option<String>,
    pub climate_zones: Vec<String>,
    pub life_cycles: Vec<String>,
    pub edibility_rating: Option<i32>,
    pub medicinal_rating: Option<i32>,
    pub nitrogen_fixer: bool,
    pub woody: bool,
    pub sun_tolerances: Vec<String>,
    pub soil_tolerances: Vec<String>,
}

/// One species row in the slim in-memory search index.
#[derive(Clone, Debug, PartialEq)]
pub struct IndexedSpecies {
    pub id: String,
    pub slug: String,
    pub canonical_name: String,
    pub canonical_norm: String,
    pub default_common_name: Option<String>,
    pub family_norm: String,
    pub uses_norm: String,
    pub locale_count: u32,
    pub browse_score: Option<i32>,
    pub meta: SpeciesCardMeta,
    /// Localized display names: `locale -> Vec<LocaleNameEntry>` sorted by `(!is_primary, display_order)`.
    pub names_by_locale: HashMap<String, Vec<LocaleNameEntry>>,
}

/// One ranked search result returned by [`ParquetSpeciesCatalog::search`].
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RankedSpeciesHit {
    pub slug: String,
    pub canonical_name: String,
    pub display_name: Option<String>,
    pub tier: u8,
    pub locale_count: u32,
}

/// Pure-Rust in-memory slim search index over the unified Parquet plant catalog.
#[derive(Clone, Debug, Default)]
pub struct ParquetSpeciesCatalog {
    species: Vec<IndexedSpecies>,
}

/// Normalizes a search query or name using the shared `canopi-search-text` contract (`2.1-Q51`).
#[must_use]
pub fn normalize_catalog_query(input: &str) -> String {
    canopi_search_text::normalize(input).text
}

impl ParquetSpeciesCatalog {
    /// Builds an in-memory index from pre-parsed species records.
    #[must_use]
    pub fn from_species(mut species: Vec<IndexedSpecies>) -> Self {
        for sp in &mut species {
            sort_locale_names(&mut sp.names_by_locale);
        }
        Self { species }
    }

    /// Loads the slim search index from unified `species/*.parquet` and `names/*.parquet` shards on disk.
    pub fn load_from_parquet_shards(
        species_shards: &[&Path],
        name_shards: &[&Path],
    ) -> Result<Self, String> {
        let mut species_groups = Vec::new();
        for path in species_shards {
            species_groups.extend(read_projected_parquet_row_groups(
                path,
                SPECIES_INDEX_COLUMNS,
            )?);
        }
        let mut name_groups = Vec::new();
        for path in name_shards {
            name_groups.extend(read_projected_parquet_row_groups(path, NAME_INDEX_COLUMNS)?);
        }
        Ok(Self::from_projected_groups(species_groups, name_groups))
    }

    /// Loads the slim search index from in-memory `species/*.parquet` and `names/*.parquet` buffers.
    #[cfg(test)]
    pub fn load_from_parquet_bytes(
        species_buffers: &[&[u8]],
        name_buffers: &[&[u8]],
    ) -> Result<Self, String> {
        let mut species_groups = Vec::new();
        for buf in species_buffers {
            species_groups.extend(read_projected_parquet_row_groups_from_bytes(
                buf,
                SPECIES_INDEX_COLUMNS,
            )?);
        }
        let mut name_groups = Vec::new();
        for buf in name_buffers {
            name_groups.extend(read_projected_parquet_row_groups_from_bytes(
                buf,
                NAME_INDEX_COLUMNS,
            )?);
        }
        Ok(Self::from_projected_groups(species_groups, name_groups))
    }

    fn from_projected_groups(
        species_groups: Vec<Vec<HashMap<String, String>>>,
        name_groups: Vec<Vec<HashMap<String, String>>>,
    ) -> Self {
        let mut by_id: HashMap<String, usize> = HashMap::new();
        let mut species = Vec::new();
        for group in species_groups {
            for row in group {
                let id = row.get("id").cloned().unwrap_or_default();
                let slug = row.get("slug").cloned().unwrap_or_default();
                if id.is_empty() || slug.is_empty() {
                    continue;
                }
                let canonical_name = row.get("canonical_name").cloned().unwrap_or_default();
                let canonical_norm = row
                    .get("normalized_canonical_name")
                    .filter(|s| !s.is_empty())
                    .map(|s| normalize_catalog_query(s))
                    .unwrap_or_else(|| normalize_catalog_query(&canonical_name));
                let default_common_name = row.get("common_name").filter(|s| !s.is_empty()).cloned();
                let family_norm = row
                    .get("family")
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                let uses_norm = row
                    .get("uses")
                    .map(|s| s.to_lowercase())
                    .unwrap_or_default();
                let locale_count = row
                    .get("locale_count")
                    .and_then(|s| s.parse::<u32>().ok())
                    .unwrap_or(0);
                let browse_score = row
                    .get("browse_score")
                    .filter(|s| !s.is_empty())
                    .and_then(|s| s.parse::<i32>().ok());
                let meta = parse_card_meta(&row, &canonical_name);
                by_id.insert(id.clone(), species.len());
                species.push(IndexedSpecies {
                    id,
                    slug,
                    canonical_name,
                    canonical_norm,
                    default_common_name,
                    family_norm,
                    uses_norm,
                    locale_count,
                    browse_score,
                    meta,
                    names_by_locale: HashMap::new(),
                });
            }
        }
        for group in name_groups {
            for row in group {
                let Some(species_id) = row.get("species_id") else {
                    continue;
                };
                let Some(&idx) = by_id.get(species_id) else {
                    continue;
                };
                let lang = row.get("language").cloned().unwrap_or_default();
                let common_name = row.get("common_name").cloned().unwrap_or_default();
                if lang.is_empty() || common_name.is_empty() {
                    continue;
                }
                let normalized_name = row
                    .get("normalized_name")
                    .filter(|s| !s.is_empty())
                    .map(|s| normalize_catalog_query(s))
                    .unwrap_or_else(|| normalize_catalog_query(&common_name));
                let is_primary = row
                    .get("is_primary")
                    .is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1");
                let display_order = row
                    .get("display_order")
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(i32::MAX);
                species[idx]
                    .names_by_locale
                    .entry(lang)
                    .or_default()
                    .push(LocaleNameEntry {
                        common_name,
                        normalized_name,
                        is_primary,
                        display_order,
                    });
            }
        }
        Self::from_species(species)
    }

    /// Number of indexed species.
    #[must_use]
    pub fn len(&self) -> usize {
        self.species.len()
    }

    /// Returns `true` when the index contains no species.
    #[cfg(test)]
    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.species.is_empty()
    }

    /// Returns all indexed species records.
    #[must_use]
    pub fn species(&self) -> &[IndexedSpecies] {
        &self.species
    }

    /// Runs an N4 8-tier ranked search (`2.1-Q48`–`Q52`), or §15 3-phase browse when query is empty.
    #[must_use]
    pub fn search(&self, raw_query: &str, locale: &str, limit: usize) -> Vec<RankedSpeciesHit> {
        let q = normalize_catalog_query(raw_query);
        if q.is_empty() {
            return self.browse_recommended(locale, limit);
        }
        let tokens: Vec<&str> = q.split_whitespace().collect();
        let q_lower = raw_query.trim().to_lowercase();
        type ScoredRow<'a> = (u8, u32, i32, usize, &'a str, &'a str, Option<String>);
        let mut scored: Vec<ScoredRow<'_>> = Vec::new();
        for sp in &self.species {
            if let Some((tier, match_tier)) = score_species(sp, &q, &tokens, &q_lower, locale) {
                let primary = primary_locale_entry(sp, locale);
                let display = primary
                    .map(|e| e.common_name.clone())
                    .or_else(|| sp.default_common_name.clone());
                let name_len = primary.map_or(usize::MAX, |e| e.common_name.chars().count());
                scored.push((
                    tier,
                    sp.locale_count,
                    match_tier,
                    name_len,
                    sp.canonical_name.as_str(),
                    sp.slug.as_str(),
                    display,
                ));
            }
        }
        scored.sort_by(|a, b| {
            a.0.cmp(&b.0)
                .then_with(|| b.1.cmp(&a.1))
                .then_with(|| a.2.cmp(&b.2))
                .then_with(|| a.3.cmp(&b.3))
                .then_with(|| a.4.cmp(b.4))
                .then_with(|| a.5.cmp(b.5))
        });
        scored
            .into_iter()
            .take(limit)
            .map(
                |(tier, locale_count, _, _, canonical, slug, display_name)| RankedSpeciesHit {
                    slug: slug.to_owned(),
                    canonical_name: canonical.to_owned(),
                    display_name,
                    tier,
                    locale_count,
                },
            )
            .collect()
    }

    /// §15 3-phase default browse ordering matching `duckdb-wasm-catalog.ts:916`:
    /// 1. `browse_score IS NOT NULL` ordered by `browse_score DESC`
    /// 2. `browse_score IS NULL` with active-locale primary name ordered by `COALESCE(display_name, canonical_name)` ASC
    /// 3. `browse_score IS NULL` without active-locale primary name ordered by `canonical_name` ASC
    fn browse_recommended(&self, locale: &str, limit: usize) -> Vec<RankedSpeciesHit> {
        let mut items: Vec<(&IndexedSpecies, Option<&LocaleNameEntry>)> = self
            .species
            .iter()
            .map(|sp| (sp, primary_locale_entry(sp, locale)))
            .collect();
        items.sort_by(|(a, a_prim), (b, b_prim)| {
            let a_null = a.browse_score.is_none();
            let b_null = b.browse_score.is_none();
            a_null
                .cmp(&b_null)
                .then_with(|| b.browse_score.cmp(&a.browse_score))
                .then_with(|| a_prim.is_none().cmp(&b_prim.is_none()))
                .then_with(|| {
                    let a_disp =
                        a_prim.map_or(a.canonical_name.as_str(), |e| e.common_name.as_str());
                    let b_disp =
                        b_prim.map_or(b.canonical_name.as_str(), |e| e.common_name.as_str());
                    a_disp.cmp(b_disp)
                })
                .then_with(|| a.canonical_name.cmp(&b.canonical_name))
                .then_with(|| a.id.cmp(&b.id))
        });
        items
            .into_iter()
            .take(limit)
            .map(|(sp, prim)| RankedSpeciesHit {
                slug: sp.slug.clone(),
                canonical_name: sp.canonical_name.clone(),
                display_name: prim
                    .map(|e| e.common_name.clone())
                    .or_else(|| sp.default_common_name.clone()),
                tier: 0,
                locale_count: sp.locale_count,
            })
            .collect()
    }
}

fn sort_locale_names(names_by_locale: &mut HashMap<String, Vec<LocaleNameEntry>>) {
    for entries in names_by_locale.values_mut() {
        entries.sort_by(|a, b| {
            b.is_primary
                .cmp(&a.is_primary)
                .then_with(|| a.display_order.cmp(&b.display_order))
                .then_with(|| a.common_name.cmp(&b.common_name))
        });
    }
}

fn primary_locale_entry<'a>(sp: &'a IndexedSpecies, locale: &str) -> Option<&'a LocaleNameEntry> {
    sp.names_by_locale
        .get(locale)
        .and_then(|v| v.iter().find(|e| e.is_primary).or_else(|| v.first()))
}

fn score_species(
    sp: &IndexedSpecies,
    q: &str,
    tokens: &[&str],
    q_lower: &str,
    locale: &str,
) -> Option<(u8, i32)> {
    let primary = primary_locale_entry(sp, locale);
    let pn = primary.map(|e| e.normalized_name.as_str());
    let cn = sp.canonical_norm.as_str();

    // Best match tier across all names (active-locale synonyms + other locales), matching `activeSearchNameTierSql`.
    let mut best_name_tier: Option<i32> = None;
    for entries in sp.names_by_locale.values() {
        for entry in entries {
            let n = entry.normalized_name.as_str();
            let t = if n == q {
                Some(0)
            } else if n.starts_with(q) {
                Some(1)
            } else if all_tokens_word_start(n, tokens) {
                Some(2)
            } else if n.contains(q) {
                Some(3)
            } else {
                None
            };
            if let Some(mt) = t {
                best_name_tier = Some(best_name_tier.map_or(mt, |cur| cur.min(mt)));
            }
        }
    }

    let tier = if pn == Some(q) {
        Some(1)
    } else if cn == q || cn.starts_with(q) {
        Some(2)
    } else if pn.is_some_and(|n| n.starts_with(&format!("{q} "))) {
        Some(3)
    } else if pn.is_some_and(|n| all_tokens_whole_word(n, tokens)) {
        Some(4)
    } else if pn.is_some_and(|n| all_tokens_word_start(n, tokens)) {
        Some(5)
    } else if best_name_tier.is_some_and(|mt| mt <= 2) {
        Some(6)
    } else if pn.is_some_and(|n| n.contains(q)) || cn.contains(q) || best_name_tier.is_some() {
        Some(7)
    } else if (!q_lower.is_empty()
        && (sp.family_norm.contains(q_lower) || sp.uses_norm.contains(q_lower)))
        || sp.family_norm.contains(q)
        || sp.uses_norm.contains(q)
    {
        Some(8)
    } else {
        None
    };

    tier.map(|t| (t, best_name_tier.unwrap_or(i32::MAX)))
}

fn all_tokens_whole_word(haystack: &str, tokens: &[&str]) -> bool {
    !tokens.is_empty()
        && tokens
            .iter()
            .all(|tok| haystack.split_whitespace().any(|w| w == *tok))
}

fn all_tokens_word_start(haystack: &str, tokens: &[&str]) -> bool {
    !tokens.is_empty()
        && tokens
            .iter()
            .all(|tok| haystack.split_whitespace().any(|w| w.starts_with(tok)))
}

fn parse_card_meta(row: &HashMap<String, String>, canonical_name: &str) -> SpeciesCardMeta {
    let opt = |k: &str| row.get(k).filter(|s| !s.is_empty()).cloned();
    let flag = |k: &str| {
        row.get(k)
            .is_some_and(|s| s.eq_ignore_ascii_case("true") || s == "1")
    };
    let json_list = |k: &str| -> Vec<String> {
        row.get(k)
            .filter(|s| !s.is_empty())
            .and_then(|s| serde_json::from_str::<Vec<String>>(s).ok())
            .unwrap_or_default()
    };
    let mut sun_tolerances = Vec::new();
    if flag("tolerates_full_sun") {
        sun_tolerances.push("full_sun".to_owned());
    }
    if flag("tolerates_semi_shade") {
        sun_tolerances.push("semi_shade".to_owned());
    }
    if flag("tolerates_full_shade") {
        sun_tolerances.push("full_shade".to_owned());
    }
    let mut soil_tolerances = Vec::new();
    if flag("tolerates_light_soil") {
        soil_tolerances.push("light".to_owned());
    }
    if flag("tolerates_medium_soil") {
        soil_tolerances.push("medium".to_owned());
    }
    if flag("tolerates_heavy_soil") {
        soil_tolerances.push("heavy".to_owned());
    }
    SpeciesCardMeta {
        family: opt("family"),
        genus: opt("genus").or_else(|| canonical_name.split_whitespace().next().map(str::to_owned)),
        height_max_m: opt("height_max_m").and_then(|s| s.parse::<f32>().ok()),
        width_max_m: opt("width_max_m").and_then(|s| s.parse::<f32>().ok()),
        hardiness_zone_min: opt("hardiness_zone_min").and_then(|s| s.parse::<i32>().ok()),
        hardiness_zone_max: opt("hardiness_zone_max").and_then(|s| s.parse::<i32>().ok()),
        growth_rate: opt("growth_rate"),
        stratum: opt("stratum"),
        habit: opt("habit"),
        climate_zones: json_list("climate_zones"),
        life_cycles: json_list("life_cycles"),
        edibility_rating: opt("edibility_rating").and_then(|s| s.parse::<i32>().ok()),
        medicinal_rating: opt("medicinal_rating").and_then(|s| s.parse::<i32>().ok()),
        nitrogen_fixer: flag("nitrogen_fixer"),
        woody: flag("woody"),
        sun_tolerances,
        soil_tolerances,
    }
}

#[cfg(test)]
#[path = "species_parquet_catalog_tests.rs"]
mod tests;

#[cfg(test)]
pub(crate) use tests::test_parquet_plant_db;
