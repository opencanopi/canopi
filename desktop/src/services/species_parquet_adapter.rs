//! Desktop runtime adapter over [`ParquetSpeciesCatalog`] (`C2b-2`).

use std::collections::{BTreeSet, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, RwLock};

use canopi_types::species::{
    CommonNameEntry, DynamicFilterOptions, FilterOptions, PaginatedResult, Sort, SpeciesDetail,
    SpeciesFilter, SpeciesImage, SpeciesListItem, SpeciesSearchRequest,
};

use super::parquet_wire::{
    lookup_parquet_detail_by_slug, lookup_parquet_details_by_slugs,
    read_projected_parquet_row_groups,
};
use super::species_parquet_catalog::{IndexedSpecies, ParquetSpeciesCatalog};
use super::species_parquet_detail::row_to_species_detail;
use super::species_parquet_dynamic::{
    build_dynamic_filter_options, find_matched_common_name, is_indexed_field,
    load_columns_from_shards, matches_dynamic_filter,
};

const MAX_SPECIES_BATCH_SIZE: usize = 500;
const IMAGE_INDEX_COLUMNS: &[&str] = &["species_id", "url", "sort_order"];

/// Loaded Desktop Parquet catalog handle stored inside `PlantDb`.
#[derive(Clone, Debug)]
pub struct ParquetCatalogHandle {
    catalog: ParquetSpeciesCatalog,
    species_shards: Vec<PathBuf>,
    by_canonical: HashMap<String, usize>,
    by_slug: HashMap<String, usize>,
    images_by_species_id: HashMap<String, Vec<SpeciesImage>>,
    dynamic_columns: Arc<RwLock<HashMap<String, Vec<Option<String>>>>>,
}

impl ParquetCatalogHandle {
    /// Opens an unpacked unified Parquet catalog directory (`species/*.parquet`, `names/*.parquet`, `images/*.parquet`).
    pub fn open_dir(dir: &Path) -> Result<Self, String> {
        let species_shards = collect_parquet_shards(&dir.join("species"))?;
        if species_shards.is_empty() {
            return Err("parquet catalog contains no species shards".to_owned());
        }
        let name_shards = collect_parquet_shards(&dir.join("names")).unwrap_or_default();
        let image_shards = collect_parquet_shards(&dir.join("images")).unwrap_or_default();
        let sp_refs: Vec<&Path> = species_shards.iter().map(PathBuf::as_path).collect();
        let nm_refs: Vec<&Path> = name_shards.iter().map(PathBuf::as_path).collect();
        let catalog = ParquetSpeciesCatalog::load_from_parquet_shards(&sp_refs, &nm_refs)?;
        let images_by_species_id = load_images_from_shards(&image_shards)?;
        Ok(Self::from_parts_with_images(
            catalog,
            species_shards,
            images_by_species_id,
        ))
    }

    /// Builds a handle from an already-loaded [`ParquetSpeciesCatalog`], shard paths, and image map.
    #[must_use]
    pub fn from_parts_with_images(
        catalog: ParquetSpeciesCatalog,
        species_shards: Vec<PathBuf>,
        images_by_species_id: HashMap<String, Vec<SpeciesImage>>,
    ) -> Self {
        let mut by_canonical = HashMap::with_capacity(catalog.len());
        let mut by_slug = HashMap::with_capacity(catalog.len());
        for (idx, sp) in catalog.species().iter().enumerate() {
            by_canonical.insert(sp.canonical_name.clone(), idx);
            by_slug.insert(sp.slug.clone(), idx);
        }
        Self {
            catalog,
            species_shards,
            by_canonical,
            by_slug,
            images_by_species_id,
            dynamic_columns: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    fn shard_refs(&self) -> Vec<&Path> {
        self.species_shards.iter().map(PathBuf::as_path).collect()
    }
    fn lookup_index(&self, canonical_or_slug: &str) -> Option<&IndexedSpecies> {
        let idx = self
            .by_canonical
            .get(canonical_or_slug)
            .or_else(|| self.by_slug.get(canonical_or_slug))?;
        self.catalog.species().get(*idx)
    }

    fn primary_display_name(&self, sp: &IndexedSpecies, locale: &str) -> (Option<String>, bool) {
        if let Some(entries) = sp.names_by_locale.get(locale)
            && let Some(first) = entries
                .iter()
                .find(|e| e.is_primary)
                .or_else(|| entries.first())
        {
            return (Some(first.common_name.clone()), false);
        }
        if let Some(en) = sp.names_by_locale.get("en")
            && let Some(first) = en.iter().find(|e| e.is_primary).or_else(|| en.first())
        {
            return (Some(first.common_name.clone()), locale != "en");
        }
        (sp.default_common_name.clone(), locale != "en")
    }

    fn ensure_dynamic_columns(&self, fields: &[&str]) {
        let missing: Vec<&str> = {
            let guard = self.dynamic_columns.read().ok();
            fields
                .iter()
                .copied()
                .filter(|f| {
                    !is_indexed_field(f) && !guard.as_ref().is_some_and(|g| g.contains_key(*f))
                })
                .collect()
        };
        if missing.is_empty() {
            return;
        }
        let shards = self.shard_refs();
        let loaded = load_columns_from_shards(&shards, &self.by_slug, self.catalog.len(), &missing);
        if let Ok(mut guard) = self.dynamic_columns.write() {
            for (k, v) in loaded {
                guard.entry(k).or_insert(v);
            }
        }
    }

    fn to_list_item(
        &self,
        sp: &IndexedSpecies,
        locale: &str,
        favorites: &HashSet<String>,
        query: &str,
    ) -> SpeciesListItem {
        let (common_name, is_name_fallback) = self.primary_display_name(sp, locale);
        let matched_common_name =
            find_matched_common_name(sp, query, locale, common_name.as_deref());
        let common_name_2 = sp
            .names_by_locale
            .get(locale)
            .and_then(|v| v.get(1))
            .map(|e| e.common_name.clone());
        SpeciesListItem {
            canonical_name: sp.canonical_name.clone(),
            slug: sp.slug.clone(),
            common_name,
            common_name_2,
            matched_common_name,
            is_name_fallback,
            family: sp.meta.family.clone(),
            genus: sp.meta.genus.clone(),
            height_max_m: sp.meta.height_max_m,
            hardiness_zone_min: sp.meta.hardiness_zone_min,
            hardiness_zone_max: sp.meta.hardiness_zone_max,
            growth_rate: sp.meta.growth_rate.clone(),
            stratum: sp.meta.stratum.clone(),
            habit: sp.meta.habit.clone(),
            climate_zones: sp.meta.climate_zones.clone(),
            life_cycles: sp.meta.life_cycles.clone(),
            edibility_rating: sp.meta.edibility_rating,
            medicinal_rating: sp.meta.medicinal_rating,
            width_max_m: sp.meta.width_max_m,
            is_favorite: favorites.contains(&sp.canonical_name),
        }
    }

    /// Runs a paginated species search or browse over the in-memory Parquet index.
    #[must_use]
    pub fn search_species(
        &self,
        request: &SpeciesSearchRequest,
        favorites: &HashSet<String>,
    ) -> PaginatedResult<SpeciesListItem> {
        let offset = request
            .cursor
            .as_deref()
            .and_then(|c| c.parse::<usize>().ok())
            .unwrap_or(0);
        let limit = (request.limit as usize).clamp(1, 200);
        let locale = if request.locale.is_empty() {
            "en"
        } else {
            request.locale.as_str()
        };
        let extra = request.filters.extra.as_deref().unwrap_or(&[]);
        let extra_fields: Vec<&str> = extra.iter().map(|df| df.field.as_str()).collect();
        self.ensure_dynamic_columns(&extra_fields);
        let mut hits = self
            .catalog
            .search(&request.text, locale, self.catalog.len());
        let dyn_guard = self.dynamic_columns.read().ok();
        hits.retain(|h| {
            let Some(&idx) = self.by_slug.get(&h.slug) else {
                return false;
            };
            let Some(sp) = self.catalog.species().get(idx) else {
                return false;
            };
            if !matches_filter(sp, &request.filters) {
                return false;
            }
            extra.iter().all(|df| {
                let col = dyn_guard
                    .as_ref()
                    .and_then(|g| g.get(&df.field))
                    .map(Vec::as_slice);
                matches_dynamic_filter(idx, sp, df, col)
            })
        });
        drop(dyn_guard);
        apply_sort(&mut hits, &request.sort, &request.text, self);
        let total_estimate = if request.include_total {
            u32::try_from(hits.len()).unwrap_or(u32::MAX)
        } else {
            0
        };
        let page_hits: Vec<_> = hits.into_iter().skip(offset).take(limit + 1).collect();
        let has_more = page_hits.len() > limit;
        let items: Vec<SpeciesListItem> = page_hits
            .into_iter()
            .take(limit)
            .filter_map(|h| {
                self.lookup_index(&h.slug)
                    .map(|sp| self.to_list_item(sp, locale, favorites, &request.text))
            })
            .collect();
        let next_cursor = has_more.then(|| (offset + limit).to_string());
        PaginatedResult {
            items,
            next_cursor,
            total_estimate,
        }
    }

    /// Loads a full [`SpeciesDetail`] by canonical name or slug in O(row-group) time.
    pub fn detail_by_canonical_name(
        &self,
        canonical_name: &str,
        locale: &str,
    ) -> Result<Option<SpeciesDetail>, String> {
        let Some(sp) = self.lookup_index(canonical_name) else {
            return Ok(None);
        };
        let (localized, _) = self.primary_display_name(sp, locale);
        let shards = self.shard_refs();
        let Some(row) = lookup_parquet_detail_by_slug(&shards, &sp.slug)? else {
            return Ok(None);
        };
        Ok(Some(row_to_species_detail(&row, localized)))
    }

    /// Batch detail lookup with the 500-name cap, scanning Parquet shards in a single pass.
    pub fn details_for_canonical_names(
        &self,
        canonical_names: &[String],
        locale: &str,
    ) -> Result<Vec<SpeciesDetail>, String> {
        if canonical_names.len() > MAX_SPECIES_BATCH_SIZE {
            return Err(format!(
                "Batch lookup supports a maximum of {MAX_SPECIES_BATCH_SIZE} species"
            ));
        }
        let resolved: Vec<&IndexedSpecies> = canonical_names
            .iter()
            .filter_map(|name| self.lookup_index(name))
            .collect();
        let wanted: HashSet<&str> = resolved.iter().map(|sp| sp.slug.as_str()).collect();
        let shards = self.shard_refs();
        let rows_by_slug = lookup_parquet_details_by_slugs(&shards, &wanted)?;
        let mut out = Vec::with_capacity(resolved.len());
        for sp in resolved {
            if let Some(row) = rows_by_slug.get(&sp.slug) {
                let (localized, _) = self.primary_display_name(sp, locale);
                out.push(row_to_species_detail(row, localized));
            }
        }
        Ok(out)
    }

    /// Returns localized primary common names for a list of canonical names.
    #[must_use]
    pub fn common_names_for_canonical_names(
        &self,
        canonical_names: &[String],
        locale: &str,
    ) -> HashMap<String, String> {
        let mut map = HashMap::new();
        for name in canonical_names {
            if let Some(sp) = self.lookup_index(name)
                && let (Some(common), _) = self.primary_display_name(sp, locale)
            {
                map.insert(sp.canonical_name.clone(), common);
            }
        }
        map
    }

    /// Returns growth habits for a list of canonical names in O(1) from the in-memory index.
    #[must_use]
    pub fn habits_for_canonical_names(
        &self,
        canonical_names: &[String],
    ) -> HashMap<String, String> {
        let mut map = HashMap::new();
        for name in canonical_names {
            if let Some(sp) = self.lookup_index(name)
                && let Some(habit) = &sp.meta.habit
            {
                map.insert(sp.canonical_name.clone(), habit.clone());
            }
        }
        map
    }

    /// Returns filter options derived from the indexed catalog.
    #[must_use]
    pub fn filter_options(&self) -> FilterOptions {
        let mut families = BTreeSet::new();
        let mut growth_rates = BTreeSet::new();
        let mut climate_zones = BTreeSet::new();
        let mut habits = BTreeSet::new();
        let mut life_cycles = BTreeSet::new();
        let mut sun_tolerances = BTreeSet::new();
        let mut soil_tolerances = BTreeSet::new();
        for sp in self.catalog.species() {
            if let Some(v) = &sp.meta.family {
                families.insert(v.clone());
            }
            if let Some(v) = &sp.meta.growth_rate {
                growth_rates.insert(v.clone());
            }
            if let Some(v) = &sp.meta.habit {
                habits.insert(v.clone());
            }
            climate_zones.extend(sp.meta.climate_zones.iter().cloned());
            life_cycles.extend(sp.meta.life_cycles.iter().cloned());
            sun_tolerances.extend(sp.meta.sun_tolerances.iter().cloned());
            soil_tolerances.extend(sp.meta.soil_tolerances.iter().cloned());
        }
        FilterOptions {
            families: families.into_iter().collect(),
            growth_rates: growth_rates.into_iter().collect(),
            climate_zones: climate_zones.into_iter().collect(),
            habits: habits.into_iter().collect(),
            life_cycles: life_cycles.into_iter().collect(),
            sun_tolerances: sun_tolerances.into_iter().collect(),
            soil_tolerances: soil_tolerances.into_iter().collect(),
        }
    }

    /// Returns dynamic filter options for requested fields (boolean, numeric range, or categorical).
    #[must_use]
    pub fn dynamic_filter_options(
        &self,
        fields: &[String],
        _locale: &str,
    ) -> Vec<DynamicFilterOptions> {
        let field_refs: Vec<&str> = fields.iter().map(String::as_str).collect();
        self.ensure_dynamic_columns(&field_refs);
        let guard = self.dynamic_columns.read().ok();
        let species = self.catalog.species();
        fields
            .iter()
            .map(|f| {
                let col = guard.as_ref().and_then(|g| g.get(f)).map(Vec::as_slice);
                build_dynamic_filter_options(f, species, col)
            })
            .collect()
    }

    /// Returns Commons/catalog images for one species from `images/*.parquet`.
    #[must_use]
    pub fn images_for_canonical_name(&self, canonical_name: &str) -> Vec<SpeciesImage> {
        let Some(sp) = self.lookup_index(canonical_name) else {
            return Vec::new();
        };
        self.images_by_species_id
            .get(&sp.id)
            .cloned()
            .unwrap_or_default()
    }

    /// Returns all localized common names for one species in `locale`.
    #[must_use]
    pub fn locale_common_names_for_canonical_name(
        &self,
        canonical_name: &str,
        locale: &str,
    ) -> Vec<CommonNameEntry> {
        let Some(sp) = self.lookup_index(canonical_name) else {
            return Vec::new();
        };
        sp.names_by_locale
            .get(locale)
            .map(|entries| {
                entries
                    .iter()
                    .map(|e| CommonNameEntry {
                        name: e.common_name.clone(),
                        is_primary: e.is_primary,
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Returns [`SpeciesListItem`]s for a list of canonical names (favorites / recently viewed).
    #[must_use]
    pub fn list_items_for_canonical_names(
        &self,
        canonical_names: &[String],
        locale: &str,
        favorites: &HashSet<String>,
    ) -> Vec<SpeciesListItem> {
        canonical_names
            .iter()
            .filter_map(|name| {
                self.lookup_index(name)
                    .map(|sp| self.to_list_item(sp, locale, favorites, ""))
            })
            .collect()
    }
}

fn matches_ci_opt(actual: Option<&str>, want: Option<&[String]>) -> bool {
    let Some(vals) = want.filter(|v| !v.is_empty()) else {
        return true;
    };
    actual.is_some_and(|a| vals.iter().any(|v| v.eq_ignore_ascii_case(a)))
}

fn matches_ci_slice(actual: &[String], want: Option<&[String]>) -> bool {
    let Some(vals) = want.filter(|v| !v.is_empty()) else {
        return true;
    };
    actual
        .iter()
        .any(|a| vals.iter().any(|v| v.eq_ignore_ascii_case(a)))
}

fn matches_filter(sp: &IndexedSpecies, f: &SpeciesFilter) -> bool {
    if let Some(fam) = f.family.as_deref().filter(|s| !s.is_empty())
        && sp.family_norm != fam.to_lowercase()
    {
        return false;
    }
    if f.edible == Some(true) && sp.meta.edibility_rating.unwrap_or(0) <= 0 {
        return false;
    }
    if let Some(min_ed) = f.edibility_min
        && sp.meta.edibility_rating.unwrap_or(0) < min_ed
    {
        return false;
    }
    if (f.nitrogen_fixer == Some(true) && !sp.meta.nitrogen_fixer)
        || (f.woody == Some(true) && !sp.meta.woody)
    {
        return false;
    }
    matches_ci_opt(sp.meta.growth_rate.as_deref(), f.growth_rate.as_deref())
        && matches_ci_opt(sp.meta.habit.as_deref(), f.habit.as_deref())
        && matches_ci_slice(&sp.meta.climate_zones, f.climate_zones.as_deref())
        && matches_ci_slice(&sp.meta.life_cycles, f.life_cycle.as_deref())
        && matches_ci_slice(&sp.meta.sun_tolerances, f.sun_tolerances.as_deref())
        && matches_ci_slice(&sp.meta.soil_tolerances, f.soil_tolerances.as_deref())
}

fn apply_sort(
    hits: &mut [super::species_parquet_catalog::RankedSpeciesHit],
    sort: &Sort,
    text: &str,
    handle: &ParquetCatalogHandle,
) {
    match sort {
        Sort::Name if text.trim().is_empty() => {
            hits.sort_by(|a, b| a.canonical_name.cmp(&b.canonical_name));
        }
        Sort::Height => {
            hits.sort_by(|a, b| {
                let ha = handle
                    .lookup_index(&a.slug)
                    .and_then(|s| s.meta.height_max_m);
                let hb = handle
                    .lookup_index(&b.slug)
                    .and_then(|s| s.meta.height_max_m);
                ha.is_none()
                    .cmp(&hb.is_none())
                    .then_with(|| hb.unwrap_or(0.0).total_cmp(&ha.unwrap_or(0.0)))
                    .then_with(|| a.canonical_name.cmp(&b.canonical_name))
            });
        }
        Sort::Edibility => {
            hits.sort_by(|a, b| {
                let ea = handle
                    .lookup_index(&a.slug)
                    .and_then(|s| s.meta.edibility_rating);
                let eb = handle
                    .lookup_index(&b.slug)
                    .and_then(|s| s.meta.edibility_rating);
                ea.is_none()
                    .cmp(&eb.is_none())
                    .then_with(|| eb.cmp(&ea))
                    .then_with(|| a.canonical_name.cmp(&b.canonical_name))
            });
        }
        _ => {}
    }
}

fn load_images_from_shards(
    image_shards: &[PathBuf],
) -> Result<HashMap<String, Vec<SpeciesImage>>, String> {
    let mut map: HashMap<String, Vec<SpeciesImage>> = HashMap::new();
    for path in image_shards {
        for group in read_projected_parquet_row_groups(path, IMAGE_INDEX_COLUMNS)? {
            for row in group {
                let species_id = row.get("species_id").cloned().unwrap_or_default();
                let url = row.get("url").cloned().unwrap_or_default();
                if species_id.is_empty() || url.is_empty() {
                    continue;
                }
                let sort_order = row
                    .get("sort_order")
                    .and_then(|s| s.parse::<i32>().ok())
                    .unwrap_or(0);
                let list = map.entry(species_id.clone()).or_default();
                let idx = list.len();
                list.push(SpeciesImage {
                    id: format!("{species_id}-img-{idx}"),
                    species_id,
                    url,
                    sort_order,
                });
            }
        }
    }
    for list in map.values_mut() {
        list.sort_by_key(|img| img.sort_order);
    }
    Ok(map)
}

/// Opens a bundled Parquet catalog directory as a [`crate::db::PlantDb`].
pub fn open_parquet_plant_db(dir: &Path) -> crate::db::PlantDb {
    match ParquetCatalogHandle::open_dir(dir) {
        Ok(handle) => crate::db::PlantDb::available_parquet(std::sync::Arc::new(handle)),
        Err(error) => {
            crate::db::log_plant_db_unavailable(
                canopi_types::failure::PlantCatalogCause::OpenFailed,
                &format!("the bundled parquet plant catalog could not be opened: {error}"),
            );
            crate::db::PlantDb::corrupt()
        }
    }
}

/// Extracts the [`ParquetCatalogHandle`] from a Parquet-backed [`crate::db::PlantDb`].
#[must_use]
pub fn parquet_handle(plant_db: &crate::db::PlantDb) -> Option<&ParquetCatalogHandle> {
    plant_db
        .parquet_any()
        .and_then(|any| any.downcast_ref::<ParquetCatalogHandle>())
}

pub fn require_parquet_handle(
    plant_db: &crate::db::PlantDb,
) -> Result<&ParquetCatalogHandle, String> {
    parquet_handle(plant_db).ok_or_else(|| {
        let s = match plant_db.status() {
            canopi_types::health::PlantDbStatus::Missing => {
                canopi_types::health::PlantDbStatus::Missing
            }
            _ => canopi_types::health::PlantDbStatus::Corrupt,
        };
        crate::db::plant_db_unavailable_error(s)
    })
}

#[cfg(test)]
pub fn test_parquet_plant_db() -> crate::db::PlantDb {
    super::species_parquet_catalog::test_parquet_plant_db()
}

fn collect_parquet_shards(dir: &Path) -> Result<Vec<PathBuf>, String> {
    let entries = std::fs::read_dir(dir).map_err(|e| format!("parquet dir read failed: {e}"))?;
    let mut paths = Vec::new();
    for entry in entries {
        let path = entry
            .map_err(|e| format!("parquet dir entry failed: {e}"))?
            .path();
        if path.extension().and_then(|e| e.to_str()) == Some("parquet") {
            paths.push(path);
        }
    }
    paths.sort();
    Ok(paths)
}
