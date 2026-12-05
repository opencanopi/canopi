use canopi_types::species::{
    PaginatedResult, SpeciesDetail, SpeciesListItem, SpeciesSearchRequest,
};
use rusqlite::InterruptHandle;
use std::sync::{
    Arc, Mutex,
    atomic::{AtomicU64, Ordering},
};

use crate::db::{PlantDb, UserDb};
use crate::services::species_parquet_adapter::require_parquet_handle;

const SPECIES_SEARCH_CANCELLED: &str =
    "Species search cancelled because a newer query superseded it";

#[derive(Clone, Default)]
pub struct SpeciesSearchCancellation {
    inner: Arc<SpeciesSearchCancellationInner>,
}

#[derive(Default)]
struct SpeciesSearchCancellationInner {
    next_generation: AtomicU64,
    active: Mutex<Option<ActiveSpeciesSearch>>,
    #[cfg(test)]
    before_interrupt: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    #[cfg(test)]
    after_mark_running: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
    #[cfg(test)]
    after_search_success: Mutex<Option<Arc<dyn Fn() + Send + Sync>>>,
}

struct ActiveSpeciesSearch {
    generation: u64,
    interrupt: Option<Arc<InterruptHandle>>,
    is_running: bool,
}

pub struct SpeciesSearchCancellationToken {
    cancellation: SpeciesSearchCancellation,
    generation: u64,
}

struct SpeciesSearchRunningGuard {
    cancellation: SpeciesSearchCancellation,
    generation: u64,
}

impl SpeciesSearchCancellation {
    pub fn begin_request(
        &self,
        request: &SpeciesSearchRequest,
        interrupt: Option<Arc<InterruptHandle>>,
    ) -> Option<SpeciesSearchCancellationToken> {
        if is_active_species_search_request(request) {
            return Some(self.begin(interrupt));
        }

        self.supersede();
        None
    }

    fn begin(&self, interrupt: Option<Arc<InterruptHandle>>) -> SpeciesSearchCancellationToken {
        let generation = {
            let mut active = self.inner.active.lock().unwrap_or_else(|error| {
                tracing::warn!(
                    "Recovered poisoned Species Search cancellation lock while starting search"
                );
                error.into_inner()
            });
            let generation = self
                .inner
                .next_generation
                .fetch_add(1, Ordering::AcqRel)
                .wrapping_add(1);
            let previous = active.replace(ActiveSpeciesSearch {
                generation,
                interrupt,
                is_running: false,
            });
            self.interrupt_running_search(previous);
            generation
        };

        SpeciesSearchCancellationToken {
            cancellation: self.clone(),
            generation,
        }
    }

    fn supersede(&self) {
        let mut active = self.inner.active.lock().unwrap_or_else(|error| {
            tracing::warn!(
                "Recovered poisoned Species Search cancellation lock while superseding search"
            );
            error.into_inner()
        });
        self.inner.next_generation.fetch_add(1, Ordering::AcqRel);
        let previous = active.take();
        self.interrupt_running_search(previous);
    }

    pub fn supersede_request(&self) {
        self.supersede();
    }

    fn is_current(&self, generation: u64) -> bool {
        let active = self.inner.active.lock().unwrap_or_else(|error| {
            tracing::warn!(
                "Recovered poisoned Species Search cancellation lock while checking search"
            );
            error.into_inner()
        });
        active
            .as_ref()
            .is_some_and(|active| active.generation == generation)
    }

    fn mark_running(&self, generation: u64) -> Result<SpeciesSearchRunningGuard, String> {
        let mut active = self.inner.active.lock().unwrap_or_else(|error| {
            tracing::warn!(
                "Recovered poisoned Species Search cancellation lock while marking search running"
            );
            error.into_inner()
        });
        let Some(active) = active.as_mut() else {
            return Err(SPECIES_SEARCH_CANCELLED.to_owned());
        };
        if active.generation != generation {
            return Err(SPECIES_SEARCH_CANCELLED.to_owned());
        }
        active.is_running = true;
        Ok(SpeciesSearchRunningGuard {
            cancellation: self.clone(),
            generation,
        })
    }

    fn finish_running(&self, generation: u64) {
        let mut active = self.inner.active.lock().unwrap_or_else(|error| {
            tracing::warn!(
                "Recovered poisoned Species Search cancellation lock while marking search idle"
            );
            error.into_inner()
        });
        if let Some(active) = active.as_mut()
            && active.generation == generation
        {
            active.is_running = false;
        }
    }

    fn finish(&self, generation: u64) {
        let mut active = self.inner.active.lock().unwrap_or_else(|error| {
            tracing::warn!(
                "Recovered poisoned Species Search cancellation lock while finishing search"
            );
            error.into_inner()
        });
        if active
            .as_ref()
            .is_some_and(|active| active.generation == generation)
        {
            *active = None;
        }
    }

    fn interrupt_running_search(&self, search: Option<ActiveSpeciesSearch>) {
        if let Some(search) = search
            && search.is_running
        {
            #[cfg(test)]
            {
                let hook = self
                    .inner
                    .before_interrupt
                    .lock()
                    .unwrap_or_else(|error| error.into_inner())
                    .clone();
                if let Some(hook) = hook {
                    hook();
                }
            }
            if let Some(interrupt) = search.interrupt {
                interrupt.interrupt();
            }
        }
    }

    #[cfg(test)]
    fn set_after_mark_running_hook(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self
            .inner
            .after_mark_running
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Arc::new(hook));
    }

    #[cfg(test)]
    fn run_after_mark_running_hook(&self) {
        let hook = self
            .inner
            .after_mark_running
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(hook) = hook {
            hook();
        }
    }

    #[cfg(test)]
    fn set_after_search_success_hook(&self, hook: impl Fn() + Send + Sync + 'static) {
        *self
            .inner
            .after_search_success
            .lock()
            .unwrap_or_else(|error| error.into_inner()) = Some(Arc::new(hook));
    }

    #[cfg(test)]
    fn run_after_search_success_hook(&self) {
        let hook = self
            .inner
            .after_search_success
            .lock()
            .unwrap_or_else(|error| error.into_inner())
            .clone();
        if let Some(hook) = hook {
            hook();
        }
    }
}

impl SpeciesSearchCancellationToken {
    fn ensure_current(&self) -> Result<(), String> {
        self.cancellation
            .is_current(self.generation)
            .then_some(())
            .ok_or_else(|| SPECIES_SEARCH_CANCELLED.to_owned())
    }

    fn mark_running(&self) -> Result<SpeciesSearchRunningGuard, String> {
        self.cancellation.mark_running(self.generation)
    }
}

impl Drop for SpeciesSearchCancellationToken {
    fn drop(&mut self) {
        self.cancellation.finish(self.generation);
    }
}

impl Drop for SpeciesSearchRunningGuard {
    fn drop(&mut self) {
        self.cancellation.finish_running(self.generation);
    }
}

pub fn is_active_species_search_request(request: &SpeciesSearchRequest) -> bool {
    matches!(
        canopi_search_text::admission(&request.text),
        canopi_search_text::SearchAdmission::ActiveText
    )
}

pub fn search_species(
    plant_db: &PlantDb,
    user_db: &UserDb,
    request: SpeciesSearchRequest,
) -> Result<PaginatedResult<SpeciesListItem>, String> {
    let mut result = require_parquet_handle(plant_db)?
        .search_species(&request, &std::collections::HashSet::new());
    hydrate_favorite_flags(user_db, &mut result.items)?;
    Ok(result)
}

pub async fn search_species_async(
    executor: &crate::native_operation::NativeOperationExecutor,
    plant_db: PlantDb,
    user_db: UserDb,
    request: SpeciesSearchRequest,
) -> Result<PaginatedResult<SpeciesListItem>, String> {
    executor
        .run(
            crate::native_operation::NativeOperationClass::Catalog,
            "species search",
            move || search_species(&plant_db, &user_db, request),
        )
        .await
}

pub async fn search_species_async_cancellable(
    executor: &crate::native_operation::NativeOperationExecutor,
    plant_db: PlantDb,
    user_db: UserDb,
    request: SpeciesSearchRequest,
    cancellation: Option<SpeciesSearchCancellationToken>,
) -> Result<PaginatedResult<SpeciesListItem>, String> {
    executor
        .run(
            crate::native_operation::NativeOperationClass::Catalog,
            "species search",
            move || {
                if let Some(cancellation) = &cancellation {
                    cancellation.ensure_current()?;
                }

                let mut result = {
                    let _running = cancellation
                        .as_ref()
                        .map(|cancellation| cancellation.mark_running())
                        .transpose()?;
                    #[cfg(test)]
                    if let Some(cancellation) = &cancellation {
                        cancellation.cancellation.run_after_mark_running_hook();
                    }
                    if let Some(cancellation) = &cancellation {
                        cancellation.ensure_current()?;
                    }
                    let result = require_parquet_handle(&plant_db)?
                        .search_species(&request, &std::collections::HashSet::new());
                    #[cfg(test)]
                    if let Some(cancellation) = &cancellation {
                        cancellation.cancellation.run_after_search_success_hook();
                    }
                    result
                };

                if let Some(cancellation) = &cancellation {
                    cancellation.ensure_current()?;
                }

                hydrate_favorite_flags(&user_db, &mut result.items)?;

                if let Some(cancellation) = &cancellation {
                    cancellation.ensure_current()?;
                }

                Ok(result)
            },
        )
        .await
}

pub(crate) fn hydrate_favorite_flags(
    user_db: &UserDb,
    items: &mut [SpeciesListItem],
) -> Result<(), String> {
    let conn = user_db.acquire();
    for item in items {
        item.is_favorite = crate::db::user_db::is_favorite(&conn, &item.canonical_name)
            .map_err(|e| format!("Failed to read favorites: {e}"))?;
    }
    Ok(())
}

pub fn get_species_detail(
    plant_db: &PlantDb,
    user_db: &UserDb,
    canonical_name: String,
    locale: String,
) -> Result<SpeciesDetail, String> {
    let detail = require_parquet_handle(plant_db)?
        .detail_by_canonical_name(&canonical_name, &locale)?
        .ok_or_else(|| format!("Species not found: {canonical_name}"))?;

    record_recently_viewed(user_db, &canonical_name);
    Ok(detail)
}

/// Records a species view beside its detail; a user DB that refuses writes skips it silently.
pub(crate) fn record_recently_viewed(user_db: &UserDb, canonical_name: &str) {
    let Some(conn) = user_db.acquire_writable() else {
        return;
    };
    if let Err(error) = crate::db::user_db::record_recently_viewed(&conn, canonical_name) {
        tracing::warn!("Failed to record recently viewed for '{canonical_name}': {error}");
    }
}

pub fn toggle_favorite(user_db: &UserDb, canonical_name: String) -> Result<bool, String> {
    let conn = user_db.acquire();
    let context = format!("Failed to toggle favorite for '{canonical_name}'");
    crate::db::user_db::toggle_favorite(&conn, &canonical_name)
        .map_err(crate::db::user_db::write_refusal(&context))
}

pub(crate) fn get_favorite_names(user_db: &UserDb) -> Result<Vec<String>, String> {
    let conn = user_db.acquire();
    crate::db::user_db::get_favorite_names(&conn)
        .map_err(|e| format!("Failed to read favorites: {e}"))
}

pub(crate) fn get_recently_viewed_names(
    user_db: &UserDb,
    limit: u32,
) -> Result<Vec<String>, String> {
    let conn = user_db.acquire();
    crate::db::user_db::get_recently_viewed_names(&conn, limit)
        .map_err(|e| format!("Failed to read recently viewed: {e}"))
}

pub(crate) fn project_personal_species_list_items(
    plant_db: &PlantDb,
    names: Vec<String>,
    locale: String,
) -> Result<Vec<SpeciesListItem>, String> {
    if names.is_empty() {
        return Ok(Vec::new());
    }

    Ok(
        require_parquet_handle(plant_db)?.list_items_for_canonical_names(
            &names,
            &locale,
            &std::collections::HashSet::new(),
        ),
    )
}

#[cfg(test)]
pub fn get_favorites(
    user_db: &UserDb,
    plant_db: &PlantDb,
    locale: String,
) -> Result<Vec<SpeciesListItem>, String> {
    let names = get_favorite_names(user_db)?;
    let mut items = project_personal_species_list_items(plant_db, names, locale)?;
    for item in &mut items {
        item.is_favorite = true;
    }
    Ok(items)
}

#[cfg(test)]
pub fn get_recently_viewed(
    user_db: &UserDb,
    plant_db: &PlantDb,
    locale: String,
    limit: u32,
) -> Result<Vec<SpeciesListItem>, String> {
    let names = get_recently_viewed_names(user_db, limit)?;
    let mut items = project_personal_species_list_items(plant_db, names, locale)?;
    hydrate_favorite_flags(user_db, &mut items)?;

    Ok(items)
}

#[cfg(test)]
mod tests {
    use super::{
        SpeciesSearchCancellation, get_favorites, get_recently_viewed,
        is_active_species_search_request, search_species, search_species_async,
        search_species_async_cancellable, toggle_favorite,
    };
    use crate::db::{PlantDb, UserDb};
    use crate::native_operation::NativeOperationExecutor;
    use canopi_types::species::{Sort, SpeciesFilter, SpeciesSearchRequest};
    use rusqlite::Connection;
    use std::sync::{
        Arc, Barrier,
        atomic::{AtomicBool, Ordering},
    };

    fn test_plant_db() -> PlantDb {
        crate::services::species_parquet_adapter::test_parquet_plant_db()
    }

    fn test_user_db() -> UserDb {
        UserDb::initialize(Connection::open_in_memory().unwrap()).unwrap()
    }

    fn test_executor() -> NativeOperationExecutor {
        NativeOperationExecutor::production()
    }

    fn search_request(
        text: &str,
        filters: SpeciesFilter,
        limit: u32,
        include_total: bool,
        locale: &str,
    ) -> SpeciesSearchRequest {
        SpeciesSearchRequest {
            text: text.to_owned(),
            filters,
            cursor: None,
            limit,
            sort: Sort::Name,
            locale: locale.to_owned(),
            include_total,
        }
    }

    #[test]
    fn search_returns_explicit_error_when_plant_db_missing() {
        let plant_db = PlantDb::missing();
        let user_db = test_user_db();

        let error = search_species(
            &plant_db,
            &user_db,
            search_request("Malus", SpeciesFilter::default(), 10, true, "en"),
        )
        .unwrap_err();

        assert!(error.contains("Plant database unavailable"));
    }

    #[test]
    fn search_marks_favorites_after_db_query() {
        let plant_db = test_plant_db();
        let user_db = test_user_db();

        toggle_favorite(&user_db, "Malus domestica".to_owned()).unwrap();

        let result = search_species(
            &plant_db,
            &user_db,
            search_request("Malus", SpeciesFilter::default(), 10, true, "en"),
        )
        .unwrap();

        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].canonical_name, "Malus domestica");
        assert_eq!(result.total_estimate, 1);
        assert!(result.items[0].is_favorite);
    }

    #[test]
    fn async_search_preserves_search_response_contract() {
        let plant_db = test_plant_db();
        let user_db = test_user_db();

        toggle_favorite(&user_db, "Malus domestica".to_owned()).unwrap();
        let executor = test_executor();

        let result = tauri::async_runtime::block_on(search_species_async(
            &executor,
            plant_db.clone(),
            user_db.clone(),
            search_request("Malus", SpeciesFilter::default(), 10, true, "en"),
        ))
        .unwrap();

        assert_eq!(result.items.len(), 1);
        assert_eq!(result.items[0].canonical_name, "Malus domestica");
        assert_eq!(result.total_estimate, 1);
        assert!(result.items[0].is_favorite);
    }

    #[test]
    fn newer_active_search_cancels_older_queued_search() {
        let plant_db = test_plant_db();
        let user_db = test_user_db();
        let cancellation = SpeciesSearchCancellation::default();
        let executor = test_executor();

        let first = cancellation.begin(plant_db.interrupt_handle());
        let _second = cancellation.begin(plant_db.interrupt_handle());

        let error = tauri::async_runtime::block_on(search_species_async_cancellable(
            &executor,
            plant_db,
            user_db,
            search_request("Malus", SpeciesFilter::default(), 10, true, "en"),
            Some(first),
        ))
        .unwrap_err();

        assert_eq!(
            error,
            "Species search cancelled because a newer query superseded it"
        );
    }

    #[test]
    fn superseding_after_mark_running_stops_the_catalog_query_before_completion() {
        let plant_db = test_plant_db();
        let user_db = test_user_db();
        let cancellation = SpeciesSearchCancellation::default();
        let token = cancellation.begin(plant_db.interrupt_handle());
        let reached_query_gap = Arc::new(Barrier::new(2));
        let release_query = Arc::new(Barrier::new(2));
        let hook_reached_query_gap = Arc::clone(&reached_query_gap);
        let hook_release_query = Arc::clone(&release_query);
        cancellation.set_after_mark_running_hook(move || {
            hook_reached_query_gap.wait();
            hook_release_query.wait();
        });
        let query_completed = Arc::new(AtomicBool::new(false));
        let hook_query_completed = Arc::clone(&query_completed);
        cancellation.set_after_search_success_hook(move || {
            hook_query_completed.store(true, Ordering::SeqCst);
        });
        let executor = test_executor();

        let search = std::thread::spawn(move || {
            tauri::async_runtime::block_on(search_species_async_cancellable(
                &executor,
                plant_db,
                user_db,
                search_request("Malus", SpeciesFilter::default(), 10, true, "en"),
                Some(token),
            ))
        });

        reached_query_gap.wait();
        cancellation.supersede_request();
        release_query.wait();

        let error = search.join().unwrap().unwrap_err();
        assert_eq!(
            error,
            "Species search cancelled because a newer query superseded it"
        );
        assert!(
            !query_completed.load(Ordering::SeqCst),
            "the superseded search completed SQLite work after its interrupt was delivered too early"
        );
    }

    #[test]
    fn non_active_search_intents_supersede_the_current_active_generation() {
        let plant_db = test_plant_db();

        for text in ["", " -- / () ", "e"] {
            let cancellation = SpeciesSearchCancellation::default();
            let active = cancellation.begin(plant_db.interrupt_handle());
            let _running = active.mark_running().unwrap();
            let request = search_request(text, SpeciesFilter::default(), 10, false, "en");
            assert!(!is_active_species_search_request(&request));

            let passive = cancellation.begin_request(&request, plant_db.interrupt_handle());

            assert!(passive.is_none());
            assert_eq!(
                active.ensure_current().unwrap_err(),
                "Species search cancelled because a newer query superseded it",
                "{text:?} did not supersede the active search",
            );
        }
    }

    #[test]
    fn active_search_cancellation_policy_matches_two_character_search_ux() {
        assert!(is_active_species_search_request(&search_request(
            "Ma",
            SpeciesFilter::default(),
            10,
            false,
            "en",
        )));
        assert!(!is_active_species_search_request(&search_request(
            "M",
            SpeciesFilter::default(),
            10,
            false,
            "en",
        )));
        assert!(!is_active_species_search_request(&search_request(
            "",
            SpeciesFilter::default(),
            10,
            true,
            "en",
        )));
        assert!(!is_active_species_search_request(&search_request(
            "--",
            SpeciesFilter::default(),
            10,
            false,
            "en",
        )));
        assert!(!is_active_species_search_request(&search_request(
            "E\u{301}",
            SpeciesFilter::default(),
            10,
            false,
            "en",
        )));
        assert!(is_active_species_search_request(&search_request(
            "ß",
            SpeciesFilter::default(),
            10,
            false,
            "en",
        )));
    }

    #[test]
    fn search_request_can_skip_first_page_count() {
        let plant_db = test_plant_db();
        let user_db = test_user_db();

        let result = search_species(
            &plant_db,
            &user_db,
            search_request("Malus", SpeciesFilter::default(), 10, false, "en"),
        )
        .unwrap();

        assert_eq!(result.items.len(), 1);
        assert_eq!(result.total_estimate, 0);
    }

    #[test]
    fn favorites_hydration_skips_missing_species_and_uses_locale_names() {
        let plant_db = test_plant_db();
        let user_db = test_user_db();

        toggle_favorite(&user_db, "Malus domestica".to_owned()).unwrap();
        toggle_favorite(&user_db, "Missing species".to_owned()).unwrap();

        let items = get_favorites(&user_db, &plant_db, "fr".to_owned()).unwrap();

        assert_eq!(items.len(), 1);
        assert_eq!(items[0].canonical_name, "Malus domestica");
        assert_eq!(items[0].common_name.as_deref(), Some("Pommier"));
        assert_eq!(items[0].common_name_2.as_deref(), Some("Pomme"));
        assert!(items[0].is_favorite);
    }

    #[test]
    fn recently_viewed_hydration_marks_favorites_after_hydration() {
        let plant_db = test_plant_db();
        let user_db = test_user_db();

        {
            let conn = user_db.acquire();
            crate::db::user_db::record_recently_viewed(&conn, "Malus domestica").unwrap();
            crate::db::user_db::record_recently_viewed(&conn, "Lavandula angustifolia").unwrap();
        }
        toggle_favorite(&user_db, "Lavandula angustifolia".to_owned()).unwrap();

        let items = get_recently_viewed(&user_db, &plant_db, "en".to_owned(), 10).unwrap();

        assert_eq!(items.len(), 2);
        let apple = items
            .iter()
            .find(|item| item.canonical_name == "Malus domestica")
            .unwrap();
        let lavender = items
            .iter()
            .find(|item| item.canonical_name == "Lavandula angustifolia")
            .unwrap();
        assert!(!apple.is_favorite);
        assert!(lavender.is_favorite);
    }
}
