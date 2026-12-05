// Tests may start threads freely; production threads and blocking pools are
// disallowed in clippy.toml (native_command_policy::tests).
#![cfg_attr(
    test,
    allow(clippy::disallowed_methods, reason = "tests may start threads freely")
)]

#[cfg(test)]
mod ci_lane_policy;
mod commands;
mod db;
mod design;
pub mod host;
mod http;
mod image_cache;
mod logging;
pub use logging::install_panic_hook;
#[cfg(test)]
mod module_layering;
#[cfg(test)]
mod native_command_policy;
mod native_operation;
/// The rollback harness's reader session (`desktop/tests/rollback_reader.rs`); not app API.
#[doc(hidden)]
pub mod reader_session;
mod services;
pub use {native_operation::NativeOperationExecutor, services::design_core};
pub(crate) mod target_locks;
#[cfg(test)]
mod test_scratch;
use canopi_types::failure::{Failure, FailureCode, IoFailureKind, PlantCatalogCause};
use canopi_types::health::{StoreHealth, StoreId, SubsystemHealth};
use canopi_types::sensitive::UserPath;
use rusqlite::{Connection, OpenFlags};
use tauri::Manager;

pub struct AppHealth(SubsystemHealth, services::health::DismissedNotices);

const PLANT_DB_BUNDLED_PATH: &str = "resources/canopi-core.db";

/// The ops of startup work outside a command: the image cache's open and the app's run.
const IMAGE_CACHE_OPEN_OP: &str = canopi_types::failure::ops::IMAGE_CACHE_OPEN;
const APP_RUN_OP: &str = canopi_types::failure::ops::APP_RUN;

fn resolve_plant_db_path<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> Option<std::path::PathBuf> {
    db::plant_catalog_connection::plant_db_path(
        app.path()
            .resolve(PLANT_DB_BUNDLED_PATH, tauri::path::BaseDirectory::Resource)
            .ok(),
    )
}

#[expect(
    clippy::too_many_lines,
    reason = "ratcheted before 2.1-M188; split when this function next changes"
)]
pub fn run() {
    let builder = host::register(tauri::Builder::default());

    // Localhost only: the bridge can execute script in the webview.
    #[cfg(all(debug_assertions, feature = "mcp-bridge"))]
    let builder = builder.plugin(tauri_plugin_mcp_bridge::init_with_config(
        tauri_plugin_mcp_bridge::Config::localhost_only(),
    ));

    #[expect(
        clippy::disallowed_methods,
        reason = "Tauri's generated context builds itself on a startup thread it joins at once"
    )]
    let context = tauri::generate_context!();
    let context = host::e2e_context(context);
    let app = builder
        .invoke_handler(tauri::generate_handler![
            commands::settings::get_settings_record,
            commands::settings::patch_settings_record,
            commands::species::search_species,
            commands::species::supersede_species_search,
            commands::species::get_species_detail,
            commands::species::get_common_names,
            commands::species::get_species_habits,
            commands::species::get_species_batch,
            commands::species::get_filter_options,
            commands::species::get_dynamic_filter_options,
            commands::species::get_species_images,
            commands::species::get_locale_common_names,
            commands::species::get_cached_image_path,
            commands::favorites::toggle_favorite,
            commands::favorites::get_favorites,
            commands::favorites::get_recently_viewed,
            commands::saved_object_stamps::get_saved_object_stamps,
            commands::saved_object_stamps::create_saved_object_stamp,
            commands::saved_object_stamps::rename_saved_object_stamp,
            commands::saved_object_stamps::delete_saved_object_stamp,
            commands::saved_object_stamps::restore_saved_object_stamp,
            commands::saved_object_stamps::reorder_saved_object_stamps,
            commands::saved_object_stamps::export_saved_object_stamp_canopi_file,
            commands::saved_object_stamps::load_saved_object_stamp_canopi_file,
            commands::design::get_recent_files,
            commands::design::get_recent_design_previews,
            commands::design::remove_recent_design,
            commands::design::show_recent_design_in_folder,
            commands::design::list_design_drafts,
            commands::design::delete_design_draft,
            commands::design_core::design_core_version,
            commands::design_core::design_core_decode,
            commands::design_core::design_core_encode,
            commands::design_core::design_core_new_design,
            commands::design_core::design_core_draft_summary,
            commands::design_core::design_core_decode_stamp,
            commands::design_core::design_core_encode_stamp,
            commands::design_core::design_core_stamp_to_canopi,
            commands::design_core::design_core_canopi_to_stamp,
            commands::design_notebook::get_design_notebook,
            commands::design_notebook::create_notebook_section,
            commands::design_notebook::add_design_reference_to_notebook,
            commands::design_notebook::rename_notebook_section,
            commands::design_notebook::delete_notebook_section,
            commands::design_notebook::move_design_reference_to_section,
            commands::design_notebook::remove_design_reference,
            commands::design_notebook::reorder_notebook_sections,
            commands::design_notebook::reorder_design_references,
            commands::design_notebook::relocate_design_reference,
            commands::export::deliver_file,
            commands::export::pick_geojson_file,
            commands::health::get_health,
            commands::health::dismiss_store_notice,
            commands::host::take_pending_open,
            commands::host::home_read,
            commands::host::home_write,
            commands::host::grant_for_recent,
            commands::host::pick_open,
            commands::host::pick_save,
            commands::update::update_check,
            commands::update::update_download,
            commands::update::update_install,
            commands::update::update_cancel,
            commands::update::update_restart,
            commands::update::update_take_launch_notice,
            commands::problem_report::create_problem_report,
            commands::problem_report::show_problem_report_folder,
            commands::app_folders::get_app_folders,
            commands::app_folders::show_app_folder,
            commands::geocoding::geocoder_fetch,
            commands::lidar::lidar_list_library,
            commands::lidar::lidar_rename_item,
            commands::lidar::lidar_delete_impact,
            commands::lidar::lidar_import_coverage,
            commands::lidar::lidar_library_disk_usage,
            commands::lidar::lidar_delete_item,
            commands::lidar::lidar_cancel_import,
            commands::lidar::lidar_create_analysis,
            commands::lidar::lidar_rerun_analysis,
            commands::lidar::lidar_processing_history,
            commands::lidar::lidar_cancel_analysis_job,
            commands::lidar::lidar_sample_points,
            commands::lidar::lidar_display_descriptor,
            commands::lidar::lidar_import_item,
            commands::lidar::lidar_retry_import,
            commands::lidar::lidar_dismiss_import,
            commands::lidar::lidar_layer_collection,
        ])
        .setup(|app| {
            // Logging: a log folder that cannot be opened logs to stderr, never stops startup.
            logging::init(app.path().app_log_dir().ok().as_deref());
            tracing::info!("Canopi starting");
            let main_window = build_main_window(app.handle())?;
            host::window_state::restore_and_show_main_window(&main_window);

            let tauri::async_runtime::RuntimeHandle::Tokio(runtime_handle) =
                tauri::async_runtime::handle();
            let native_executor =
                native_operation::NativeOperationExecutor::production_with_handle(runtime_handle);
            app.manage(native_executor.clone());
            tracing::info!("Native operation executor initialized");

            // User DB (writable, in app data dir)
            let data_dir = app.path().app_data_dir()?;
            std::fs::create_dir_all(&data_dir)?;
            app.manage(design::drafts::DesignDrafts::new(&data_dir));
            let file_grants = std::sync::Arc::clone(
                app.state::<std::sync::Arc<host::home::FileGrantRegistry>>()
                    .inner(),
            );
            app.manage(services::recent_design_previews::RecentDesignPreviews::default());
            let (user_db, user_stores) = match services::health::open_stores(&data_dir) {
                Ok(opened) => opened,
                Err(error) => {
                    // A user database this Canopi cannot own or set aside is refused, never
                    // modified: tell the user, in English before the webview (2.1-Q288), and exit.
                    if let Some(message) = startup_refusal_message(&error) {
                        tracing::error!("User DB refused at startup");
                        refuse_startup(app, message);
                        return Ok(());
                    }
                    return Err(format!("Failed to initialize user DB: {error}").into());
                }
            };
            app.manage(std::sync::Arc::new(
                host::home::DesktopHomeStore::production(&data_dir, file_grants)
                    .with_user_db(user_db.clone()),
            ));
            app.manage(services::settings::DesktopSettingsStore::new(&data_dir, user_db.clone()));
            app.manage(user_db);
            tracing::info!("User DB initialized");

            // LiDAR library (dedicated catalogue, managed raster assets). A bad
            // catalogue never stops startup: the library opens recovered or
            // refused and its status says which (`services::lidar::recovery`).
            let lidar_library = services::lidar::LidarLibrary::open(&data_dir)
                .map_err(|e| format!("Failed to initialize LiDAR library: {e}"))?;
            lidar_library.attach_executor(native_executor);
            tracing::info!(status = ?lidar_library.open_status(), "LiDAR library initialized");
            let lidar_library_status = lidar_library.open_status().health();
            app.manage(lidar_library);

            // Image cache (disk-backed, in app data dir)
            let image_cache = match image_cache::ImageCache::new(&data_dir) {
                Ok(cache) => cache,
                Err(error) => {
                    let failure = Failure::new(FailureCode::Io { io: IoFailureKind::Other }, IMAGE_CACHE_OPEN_OP);
                    logging::log_failure(
                        &failure.with_english(&format!("the image cache fell back to the temp folder: {error}")),
                        None,
                    );
                    image_cache::ImageCache::new(&std::env::temp_dir()).map_err(|fallback| {
                        format!("Failed to initialize image cache: {error}; temp dir fallback: {fallback}")
                    })?
                }
            };
            app.manage(image_cache);
            tracing::info!("Image cache initialized");

            let plant_db = if let Some(dir) = app
                .path()
                .resolve("resources/catalog", tauri::path::BaseDirectory::Resource)
                .ok()
                .filter(|p| p.join("species").is_dir())
            {
                services::species_parquet_adapter::open_parquet_plant_db(&dir)
            } else if let Some(path) = resolve_plant_db_path(app.handle()) {
                    match Connection::open_with_flags(
                        &path,
                        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
                    ) {
                        Ok(plant_conn) => {
                            // Info, not warn: a tuning pragma only, and the catalog reads without it.
                            if let Err(e) = plant_conn.pragma_update(None, "mmap_size", 268435456_i64) {
                                tracing::info!("Plant DB mmap_size left at its default: {e}");
                            }
                            if let Err(e) = plant_conn.pragma_update(None, "cache_size", -64000_i64) {
                                tracing::info!("Plant DB cache_size left at its default: {e}");
                            }
                            let plant_db = db::PlantDb::available(plant_conn);
                            if plant_db.status() == canopi_types::health::PlantDbStatus::Available {
                                tracing::info!("Plant DB admitted at {}", UserPath::from(path.as_path()));
                            }
                            plant_db
                        }
                        Err(e) => {
                            db::log_plant_db_unavailable(
                                PlantCatalogCause::OpenFailed,
                                &format!("the plant DB at {} could not be opened: {e}", UserPath::from(path.as_path())),
                            );
                            db::PlantDb::corrupt()
                        }
                    }
            } else {
                    db::log_plant_db_unavailable(
                        PlantCatalogCause::Missing,
                        "the plant DB was not found; run scripts/prepare-db.py first",
                    );
                    db::PlantDb::missing()
            };
            let plant_db_status = plant_db.status();
            app.manage(plant_db);
            app.manage(services::plant_browser::SpeciesSearchCancellation::default());
            app.manage(AppHealth::new(SubsystemHealth(std::collections::BTreeMap::from_iter([
                (StoreId::PlantCatalog, services::health::plant_catalog(plant_db_status)),
                (StoreId::LibraryCatalogue, StoreHealth { status: lidar_library_status, notice: None }),
            ].into_iter().chain(user_stores)))));

            Ok(())
        })
        .build(context);
    match app {
        Ok(app) => app.run(|app, event| on_run_event(app, &event)),
        Err(error) => {
            let failure = Failure::new(FailureCode::Internal, APP_RUN_OP);
            logging::log_failure(
                &failure.with_english(&format!("Canopi failed to run: {error}")),
                None,
            );
            eprintln!("Canopi failed to run: {error}");
            std::process::exit(1);
        }
    }
}

/// The app's run-event handler: an exit flushes the writes in flight first.
fn on_run_event<R: tauri::Runtime>(app: &tauri::AppHandle<R>, event: &tauri::RunEvent) {
    if matches!(event, tauri::RunEvent::Exit) {
        host::exit::flush_writes_before_exit(app);
    }
}

/// The main window, built here rather than by Tauri (`"create": false` in
/// `tauri.conf.json`) so its webview carries the navigation guard: it loads only
/// the app's own origins, and http, https and mailto links, followed in place or
/// asked for in a new window, go to `open_link_in_system` (`services::external_links`).
fn build_main_window<R: tauri::Runtime>(
    app: &tauri::AppHandle<R>,
) -> tauri::Result<tauri::WebviewWindow<R>> {
    use services::external_links::{AppOrigins, follow_navigation, follow_new_window};
    let config = app
        .config()
        .app
        .windows
        .iter()
        .find(|window| window.label == "main")
        .cloned()
        .ok_or_else(|| tauri::Error::WindowNotFound)?;
    let origins = AppOrigins::new(tauri::is_dev(), app.config().build.dev_url.as_ref());
    let window_origins = origins.clone();
    host::e2e_window(tauri::WebviewWindowBuilder::from_config(app, &config)?)
        .visible(false)
        .on_navigation(move |url| follow_navigation(url, &origins, open_link_in_system))
        .on_new_window(move |url, _features| {
            follow_new_window(&url, &window_origins, open_link_in_system);
            tauri::webview::NewWindowResponse::Deny
        })
        .build()
}

/// Hand a link to the system browser or mail client; true when it opened.
fn open_link_in_system(url: &tauri::Url) -> bool {
    tauri_plugin_opener::open_url(url.as_str(), None::<&str>).is_ok()
}

/// The message for a startup failure the user can act on, or `None` for an internal error.
fn startup_refusal_message(error: &db::UserDbInitError) -> Option<String> {
    match error {
        db::UserDbInitError::SetAside { reason, .. } => Some(reason.startup_refusal().to_owned()),
        _ => None,
    }
}

fn refuse_startup(app: &tauri::App, message: String) {
    use tauri_plugin_dialog::{DialogExt, MessageDialogKind};
    for window in app.webview_windows().values() {
        let _ = window.hide();
    }
    let handle = app.handle().clone();
    app.dialog()
        .message(message)
        .title("Canopi")
        .kind(MessageDialogKind::Error)
        .show(move |_| handle.exit(1));
}

#[cfg(test)]
mod tests {
    use canopi_types::health::{StoreNotice, StoreOpenStatus};
    /// 2.1-M82: the NSIS installer's Restart Manager close reaches Canopi only as
    /// `RunEvent::Exit`; the handler holds the exit until a Design, Draft or settings write
    /// already running has landed.
    #[test]
    fn the_exit_event_waits_for_a_running_write_to_land() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::{Arc, mpsc};
        use tauri::Manager as _;

        let app = tauri::test::mock_app();
        let executor = super::native_operation::NativeOperationExecutor::production();
        app.manage(executor.clone());
        let landed = Arc::new(AtomicBool::new(false));
        let (started_tx, started) = mpsc::channel();
        let write_landed = landed.clone();
        tauri::async_runtime::spawn(async move {
            executor
                .run(
                    super::native_operation::NativeOperationClass::UserData,
                    "design write",
                    move || {
                        started_tx.send(()).ok();
                        std::thread::sleep(std::time::Duration::from_millis(200));
                        write_landed.store(true, Ordering::SeqCst);
                        Ok(())
                    },
                )
                .await
        });
        started
            .recv_timeout(std::time::Duration::from_secs(5))
            .unwrap();

        super::on_run_event(app.handle(), &tauri::RunEvent::Exit);

        assert!(
            landed.load(Ordering::SeqCst),
            "the exit left before the write landed"
        );
    }

    #[test]
    fn a_user_db_that_cannot_be_set_aside_gets_a_message_and_a_newer_or_internal_error_does_not() {
        let set_aside = |reason| super::db::UserDbInitError::SetAside {
            reason,
            source: std::io::Error::from(std::io::ErrorKind::PermissionDenied),
        };
        let corrupt = set_aside(super::db::SetAsideReason::Corrupt);
        let message = super::startup_refusal_message(&corrupt).expect("explained in English");
        assert_eq!(
            message,
            "Canopi could not start: its saved data is damaged and could not be moved aside. Free some disk space or check folder permissions, then start Canopi again.",
        );
        let pre_2_0 = set_aside(super::db::SetAsideReason::Before2_0);
        let message = super::startup_refusal_message(&pre_2_0).expect("explained in English");
        assert!(!message.contains("damaged"), "{message}");
        let internal = super::db::UserDbInitError::ForeignKeysDisabled;
        assert!(super::startup_refusal_message(&internal).is_none());
        // A newer user DB opens read-only (2.1-M410); only a race past that check reaches here.
        let newer = super::db::UserDbInitError::NewerSchemaVersion {
            found: 10,
            supported: 9,
        };
        assert!(super::startup_refusal_message(&newer).is_none());
    }

    #[test]
    fn a_fresh_data_folder_opens_as_current() {
        let data_dir = super::test_scratch::TestScratch::new("startup-fresh");

        let (user_db, [(_, health), _]) =
            super::services::health::open_stores(&data_dir).expect("a fresh folder opens");
        drop(user_db);

        assert!(health.status == StoreOpenStatus::Ready && health.notice.is_none());
    }

    /// Canopi 2.0 breaks stored data (ADR 0021): a user database from before
    /// 2.0 is renamed, since 2.0 needs its path, and the user is told once.
    #[test]
    fn an_earlier_user_database_is_moved_aside_and_reported_once() {
        let data_dir = super::test_scratch::TestScratch::new("startup-earlier-user-db");
        let connection = rusqlite::Connection::open(data_dir.join("user.db")).unwrap();
        connection
            .execute_batch(
                "CREATE TABLE settings (key TEXT PRIMARY KEY, value TEXT NOT NULL);
                 PRAGMA user_version = 8;",
            )
            .unwrap();
        drop(connection);

        let (user_db, [(_, health), _]) =
            super::services::health::open_stores(&data_dir).expect("earlier data opens");
        drop(user_db);
        assert_eq!(health.status, StoreOpenStatus::Ready);
        assert_eq!(health.notice, Some(StoreNotice::MovedAsidePre20));

        let (user_db, [(_, again), _]) =
            super::services::health::open_stores(&data_dir).expect("current data opens");
        drop(user_db);
        assert_eq!(again.notice, None, "told once");
    }

    /// Drafts in an earlier format and the retired 1.x autosave store stay
    /// where they are, unread and unchanged, on every start, and are not
    /// reported: only the renamed user database is (U59).
    #[test]
    fn earlier_drafts_and_autosave_stay_in_place_and_are_not_reported() {
        let data_dir = super::test_scratch::TestScratch::new("startup-earlier-drafts");
        let drafts = data_dir.join("drafts");
        std::fs::create_dir(&drafts).unwrap();
        let mut value = serde_json::to_value(super::design::format::create_new_design(
            "Preview",
            "2026-09-25T00:00:00Z",
        ))
        .unwrap();
        value["version"] = serde_json::json!(8);
        let older = value.to_string();
        std::fs::write(drafts.join("old.canopi"), &older).unwrap();
        let autosave = data_dir.join("autosave");
        std::fs::create_dir(&autosave).unwrap();
        std::fs::write(autosave.join("recovery.canopi"), "unsaved work").unwrap();

        for start in ["first", "second"] {
            let (user_db, [(_, health), _]) =
                super::services::health::open_stores(&data_dir).expect("the folder opens");
            drop(user_db);
            assert_eq!(health.notice, None, "{start} start");
            assert_eq!(
                std::fs::read_to_string(drafts.join("old.canopi")).unwrap(),
                older
            );
            assert_eq!(
                std::fs::read_to_string(autosave.join("recovery.canopi")).unwrap(),
                "unsaved work"
            );
            let mut entries = std::fs::read_dir(&data_dir)
                .unwrap()
                .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
                .filter(|name| !name.starts_with("user.db"))
                .collect::<Vec<_>>();
            entries.sort();
            assert_eq!(
                entries,
                ["autosave", "drafts"],
                "{start} start moves nothing"
            );
        }
    }

    /// 2.1-M54: a capability file that gains a permission fails this test, so
    /// a new grant to the webview is always a reviewed change.
    #[test]
    fn canopi_eon8_14_4_each_capability_file_grants_exactly_its_expected_permissions() {
        let manifest_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR"));
        let mut found = std::collections::BTreeMap::new();
        for folder in ["capabilities", "capabilities-dev"] {
            for entry in std::fs::read_dir(manifest_dir.join(folder)).unwrap() {
                let path = entry.unwrap().path();
                let file: serde_json::Value =
                    serde_json::from_str(&std::fs::read_to_string(&path).unwrap()).unwrap();
                let name = format!("{folder}/{}", path.file_name().unwrap().to_string_lossy());
                assert_eq!(file["windows"], serde_json::json!(["main"]), "{name}");
                found.insert(
                    (name, file["identifier"].as_str().unwrap().to_owned()),
                    file["permissions"].clone(),
                );
            }
        }
        let expected = std::collections::BTreeMap::from([
            (
                (
                    "capabilities/main-window.json".to_owned(),
                    "main-window".to_owned(),
                ),
                serde_json::json!([
                    "core:event:allow-listen",
                    "core:event:allow-unlisten",
                    "core:window:allow-start-dragging",
                    "core:window:allow-minimize",
                    "core:window:allow-toggle-maximize",
                    "core:window:allow-close",
                    "core:window:allow-destroy",
                    "dialog:allow-message",
                ]),
            ),
            (
                (
                    "capabilities-dev/mcp-bridge-dev.json".to_owned(),
                    "mcp-bridge-dev".to_owned(),
                ),
                serde_json::json!(["mcp-bridge:default", "core:event:allow-emit"]),
            ),
        ]);
        assert_eq!(found, expected);
    }

    /// 2.1-M171: the asset scope the app really builds (tauri.conf.json through
    /// a mock app) serves published display COGs and cached images, and
    /// refuses a display COG still being written in `display-cog-staging`
    /// and every other app data file. Paths are only matched, never created.
    #[test]
    fn canopi_eon8_14_4_asset_protocol_the_real_scope_serves_display_cogs_and_the_image_cache_and_refuses_display_cog_staging()
     {
        #[expect(
            clippy::disallowed_methods,
            reason = "Tauri's generated context builds itself on a startup thread it joins at once"
        )]
        let context = tauri::generate_context!(test = true);
        let app = tauri::test::mock_builder()
            .build(context)
            .expect("the mock app builds from the real configuration");
        use tauri::Manager as _;
        let scope = app.asset_protocol_scope();
        let data_dir = app.path().app_data_dir().expect("app data dir");
        let lidar = super::services::lidar::paths::library_root(&data_dir);

        for served in [
            lidar.join("display-cog").join("eon8-probe-3857.tif"),
            data_dir.join("image-cache").join("eon8-probe.jpg"),
            data_dir
                .join("image-cache")
                .join("ab")
                .join("eon8-probe.webp"),
        ] {
            assert!(scope.is_allowed(&served), "served: {}", served.display());
        }
        for refused in [
            lidar
                .join("display-cog-staging")
                .join("eon8-probe-3857.tif"),
            lidar
                .join("display-cog")
                .join("nested")
                .join("eon8-probe.tif"),
            lidar.join("display-cog").join("eon8-probe.json"),
            lidar.join("assets").join("eon8-probe").join("cog.tif"),
            lidar.join("lidar-library.sqlite"),
            data_dir.join("user.db"),
        ] {
            assert!(!scope.is_allowed(&refused), "{}", refused.display());
        }
    }

    /// 2.1-Q180: Tauri creates no window from the configuration; the app builds
    /// the one main window, with the navigation guard, from the real config.
    #[test]
    fn canopi_eon8_14_5_the_main_window_is_built_once_from_the_real_config_with_the_guard() {
        use tauri::Manager as _;
        #[expect(
            clippy::disallowed_methods,
            reason = "Tauri's generated context builds itself on a startup thread it joins at once"
        )]
        let context = tauri::generate_context!(test = true);
        let main = context
            .config()
            .app
            .windows
            .iter()
            .find(|window| window.label == "main")
            .expect("tauri.conf.json declares the main window");
        assert!(!main.create, "must not auto-create main window");
        let app = tauri::test::mock_builder()
            .build(context)
            .expect("the mock app builds from the real configuration");
        assert!(app.webview_windows().is_empty());

        let window = super::build_main_window(app.handle()).expect("the main window builds");

        assert_eq!(window.label(), "main");
        assert_eq!(
            app.webview_windows().keys().cloned().collect::<Vec<_>>(),
            ["main"]
        );
    }

    #[test]
    fn global_tauri_api_and_bridge_capability_exist_only_for_the_debug_bridge() {
        let context: tauri::Context<tauri::Wry> = tauri::generate_context!(test = true);
        let dev_bridge = cfg!(all(debug_assertions, feature = "mcp-bridge"));
        assert_eq!(context.config().app.with_global_tauri, dev_bridge);
        let capabilities = context
            .config()
            .app
            .security
            .capabilities
            .iter()
            .map(|capability| match capability {
                tauri::utils::config::CapabilityEntry::Reference(identifier) => identifier.clone(),
                tauri::utils::config::CapabilityEntry::Inlined(capability) => {
                    capability.identifier.clone()
                }
            })
            .collect::<Vec<_>>();
        let expected = if dev_bridge {
            vec!["main-window", "mcp-bridge-dev"]
        } else {
            vec!["main-window"]
        };
        assert_eq!(capabilities, expected);
    }
}
