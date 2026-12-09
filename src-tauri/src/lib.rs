pub mod app_state;
pub mod archive;
pub mod clone;
pub mod commands;
pub mod daemon;
pub mod db;
pub mod delete;
pub mod error;
pub mod export;
pub mod gitclone;
pub mod github;
pub mod library;
pub mod logging;
pub mod models;
pub mod notify;
pub mod paths;
pub mod readme;
pub mod sync;
pub mod token_store;

use app_state::{AppState, StartMode};
use std::sync::atomic::Ordering;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::{Emitter, Manager, WindowEvent};

pub fn run() {
    let log = logging::init();
    let args: Vec<String> = std::env::args().collect();
    if args.iter().any(|a| a == "--daemon-check") {
        let rt = match tokio::runtime::Runtime::new() {
            Ok(rt) => rt,
            Err(e) => {
                tracing::error!("no se pudo crear runtime: {e}");
                std::process::exit(1);
            }
        };
        match rt.block_on(daemon::run_daemon_check(log.clone())) {
            Ok(()) => {}
            Err(e) => {
                tracing::error!("daemon-check falló: {e}");
                std::process::exit(1);
            }
        }
        return;
    }

    let start_mode = if args.iter().any(|a| a == "--background-sync") {
        StartMode::BackgroundSync
    } else if args.iter().any(|a| a == "--sync-now") {
        StartMode::SyncNow
    } else {
        StartMode::Normal
    };

    tauri::Builder::default()
        .plugin(tauri_plugin_single_instance::init(|app, argv, _cwd| {
            let wants_sync = argv.iter().any(|a| a == "--background-sync");
            let wants_open_sync = argv.iter().any(|a| a == "--sync-now");
            if wants_sync {
                spawn_background_sync(app.clone());
            }
            if wants_open_sync {
                show_window(app);
                let _ = app.emit("open-sync", ());
            }
            if !wants_sync && !wants_open_sync {
                show_window(app);
            }
        }))
        .setup(move |app| {
            let state =
                tauri::async_runtime::block_on(AppState::initialize(start_mode, log.clone()))?;
            app.manage(state);
            let library = tauri::async_runtime::block_on(app.state::<AppState>().library());
            if let Some(lib) = &library {
                let _ = app.asset_protocol_scope().allow_directory(&lib.base, true);
            }
            if let Some(window) = app.get_webview_window("main") {
                if let Some(icon) = app.default_window_icon() {
                    let _ = window.set_icon(icon.clone());
                }
                if let Some(lib) = &library {
                    let _ = window.set_title(&format!("AKG Repositeca - {}", lib.name));
                }
            }
            match start_mode {
                StartMode::Normal => show_window(app.handle()),
                StartMode::SyncNow => {
                    show_window(app.handle());
                }
                StartMode::BackgroundSync => {
                    hide_window(app.handle());
                    match setup_tray(app) {
                        Ok(()) => {
                            if let Some(state) = app.try_state::<AppState>() {
                                state.tray_active.store(true, Ordering::SeqCst);
                            }
                        }
                        Err(e) => {
                            tracing::warn!("no se pudo crear la bandeja: {e}");
                        }
                    }
                    spawn_background_sync(app.handle().clone());
                }
            }
            Ok(())
        })
        .on_window_event(|window, event| {
            if let WindowEvent::CloseRequested { api, .. } = event {
                if let Some(state) = window.app_handle().try_state::<AppState>() {
                    if state.tray_active.load(Ordering::SeqCst) {
                        api.prevent_close();
                        let _ = window.hide();
                    }
                }
            }
        })
        .invoke_handler(tauri::generate_handler![
            commands::get_app_state,
            commands::list_repos,
            commands::inspect_library,
            commands::open_library,
            commands::close_library,
            commands::fetch_github_metadata,
            commands::add_repo,
            commands::update_repo,
            commands::delete_repo,
            commands::check_updates,
            commands::download_repo,
            commands::sync_all,
            commands::sync_repo,
            commands::clone_repo,
            commands::git_clone,
            commands::cancel_operation,
            commands::export_package,
            commands::get_readme,
            commands::pick_folder,
            commands::pick_save_file,
            commands::open_url,
            commands::open_repo_folder,
            commands::copy_text,
            commands::get_token_status,
            commands::get_settings,
            commands::save_settings,
            commands::add_quick_folder,
            commands::remove_quick_folder,
            commands::test_github_token,
            commands::get_daemon_status,
            commands::set_daemon_enabled,
            commands::rebuild_index,
            commands::get_app_info,
        ])
        .run(tauri::generate_context!())
        .expect("error al ejecutar AKG Repositeca");
}

fn show_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.show();
        let _ = window.unminimize();
        let _ = window.set_focus();
    }
}

fn hide_window(app: &tauri::AppHandle) {
    if let Some(window) = app.get_webview_window("main") {
        let _ = window.hide();
    }
}

fn setup_tray(app: &mut tauri::App) -> tauri::Result<()> {
    let open = MenuItem::with_id(app, "open", "Abrir AKG Repositeca", true, None::<&str>)?;
    let sync = MenuItem::with_id(app, "sync", "Sincronizar ahora", true, None::<&str>)?;
    let quit = MenuItem::with_id(app, "quit", "Salir", true, None::<&str>)?;
    let menu = Menu::with_items(app, &[&open, &sync, &quit])?;
    let mut builder = TrayIconBuilder::new()
        .menu(&menu)
        .tooltip("AKG Repositeca")
        .on_menu_event(|app, event| match event.id.as_ref() {
            "open" => show_window(app),
            "sync" => {
                let app = app.clone();
                tauri::async_runtime::spawn(async move {
                    let state = app.state::<AppState>();
                    match state.db.list_repos().await {
                        Ok(repos) => match commands::run_sync(&state, &app, repos).await {
                            Ok(summary) => {
                                let _ = notify::show_summary(summary.updated, summary.failed);
                            }
                            Err(e) => notify::show_error(&e.to_string()),
                        },
                        Err(e) => notify::show_error(&e.to_string()),
                    }
                });
            }
            "quit" => app.exit(0),
            _ => {}
        });
    if let Some(icon) = app.default_window_icon() {
        builder = builder.icon(icon.clone());
    }
    builder.build(app)?;
    Ok(())
}

fn spawn_background_sync(app: tauri::AppHandle) {
    tauri::async_runtime::spawn(async move {
        let state = app.state::<AppState>();
        let repos = match state.db.list_repos().await {
            Ok(repos) => repos,
            Err(e) => {
                notify::show_error(&e.to_string());
                if !state.tray_active.load(Ordering::SeqCst) {
                    app.exit(0);
                }
                return;
            }
        };
        match commands::run_sync(&state, &app, repos).await {
            Ok(summary) => {
                let _ = notify::show_summary(summary.updated, summary.failed);
                let _ = app.emit("sync-finished", &summary);
            }
            Err(e) => notify::show_error(&e.to_string()),
        }
        if !state.tray_active.load(Ordering::SeqCst) {
            app.exit(0);
        }
    });
}
