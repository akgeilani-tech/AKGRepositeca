use crate::app_state::AppState;
use crate::daemon;
use crate::db::Db;
use crate::delete;
use crate::error::{AppError, AppResult};
use crate::export;
use crate::github::GithubClient;
use crate::models::*;
use crate::paths::{expand_tilde, parse_github_url, repo_dir};
use crate::readme;
use crate::sync;
use std::path::{Path, PathBuf};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;
use tauri::{AppHandle, Emitter, Manager, State};
use tokio::sync::mpsc::unbounded_channel;

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

#[tauri::command]
pub async fn get_app_state(state: State<'_, AppState>) -> Result<AppStatePayload, String> {
    inner_get_app_state(&state).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn list_repos(state: State<'_, AppState>) -> Result<Vec<Repo>, String> {
    let db = state.db().await.map_err(|e| e.to_string())?;
    db.list_repos().await.map_err(|e| e.to_string())
}

fn set_window_title(app: &AppHandle, library_name: Option<&str>) {
    if let Some(window) = app.get_webview_window("main") {
        let title = match library_name {
            Some(name) => format!("AKG Repositeca - {name}"),
            None => "AKG Repositeca".to_string(),
        };
        let _ = window.set_title(&title);
    }
}

#[tauri::command]
pub async fn inspect_library(path: String) -> Result<crate::library::LibraryInspection, String> {
    crate::library::inspect(&expand_tilde(&path)).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_library(
    state: State<'_, AppState>,
    app: AppHandle,
    input: OpenLibraryInput,
) -> Result<AppStatePayload, String> {
    let _guard = state.sync_lock.lock().await;
    let path = expand_tilde(&input.path);
    let inspection = crate::library::inspect(&path).map_err(|e| e.to_string())?;
    let library = if inspection.has_db {
        crate::library::open_existing(&path).map_err(|e| e.to_string())?
    } else if input.create {
        crate::library::create_new(&path).map_err(|e| e.to_string())?
    } else {
        return Err("No se encontró repositeca.db en esa carpeta".to_string());
    };
    library
        .db
        .rebase_library(&library.base)
        .await
        .map_err(|e| e.to_string())?;
    crate::library::activate(&library)
        .await
        .map_err(|e| e.to_string())?;
    let settings = library.db.get_settings().await.map_err(|e| e.to_string())?;
    state
        .set_library(Some(library.clone()), settings)
        .await
        .map_err(|e| e.to_string())?;
    let _ = app
        .asset_protocol_scope()
        .allow_directory(&library.base, true);
    if input.create {
        let _ = inner_rebuild_index(&state).await;
    }
    set_window_title(&app, Some(&library.name));
    inner_get_app_state(&state).await.map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn close_library(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<AppStatePayload, String> {
    let _guard = state.sync_lock.lock().await;
    crate::library::clear_active().map_err(|e| e.to_string())?;
    state
        .set_library(None, Settings::default())
        .await
        .map_err(|e| e.to_string())?;
    set_window_title(&app, None);
    inner_get_app_state(&state).await.map_err(|e| e.to_string())
}

async fn inner_get_app_state(state: &AppState) -> AppResult<AppStatePayload> {
    let library = state.library().await;
    let (repos, settings, has_library, library_name, library_path) = if let Some(lib) = library {
        (
            lib.db.list_repos().await?,
            state.settings_snapshot().await,
            true,
            Some(lib.name),
            Some(lib.base.to_string_lossy().to_string()),
        )
    } else {
        (Vec::new(), Settings::default(), false, None, None)
    };
    let daemon_status = daemon::status(settings.daemon_enabled);
    let needs_setup = !has_library;
    Ok(AppStatePayload {
        repos,
        settings,
        app_info: state.app_info(),
        daemon_status,
        needs_setup,
        has_library,
        library_name,
        library_path,
        github_token_loaded: state.token.get().is_some(),
        background: state.start_mode == crate::app_state::StartMode::BackgroundSync,
        sync_now: state.start_mode == crate::app_state::StartMode::SyncNow,
    })
}

#[tauri::command]
pub async fn fetch_github_metadata(
    state: State<'_, AppState>,
    url: String,
    readme: Option<bool>,
) -> Result<GithubMetadata, String> {
    inner_fetch_metadata(&state, &url, readme.unwrap_or(true))
        .await
        .map_err(|e| e.to_string())
}

async fn inner_fetch_metadata(
    state: &AppState,
    url: &str,
    include_readme: bool,
) -> AppResult<GithubMetadata> {
    let parsed = parse_github_url(url)?;
    let token = state.token.get();
    let mut metadata = state
        .github
        .fetch_metadata(&parsed.owner, &parsed.name, token.as_deref())
        .await?;
    if include_readme {
        if let Ok(Some((text, path))) = state
            .github
            .fetch_readme(&parsed.owner, &parsed.name, token.as_deref())
            .await
        {
            metadata.readme = Some(text);
            metadata.readme_path = Some(path);
        }
    }
    Ok(metadata)
}

#[tauri::command]
pub async fn add_repo(state: State<'_, AppState>, input: AddRepoInput) -> Result<Repo, String> {
    inner_add_repo(&state, input)
        .await
        .map_err(|e| e.to_string())
}

async fn inner_add_repo(state: &AppState, input: AddRepoInput) -> AppResult<Repo> {
    let parsed = parse_github_url(&input.url)?;
    let library = state.require_library().await?;
    if library.db.find_by_url(&parsed.url).await?.is_some() {
        return Err(AppError::Duplicate);
    }
    let token = state.token.get();
    let now = now_iso();

    let (metadata, readme_preview, readme_source, last_error) = match state
        .github
        .fetch_metadata(&parsed.owner, &parsed.name, token.as_deref())
        .await
    {
        Ok(metadata) => (metadata, None, None, None::<String>),
        Err(err) => {
            let message = err.to_string();
            let metadata = GithubMetadata {
                name: parsed.name.clone(),
                owner: parsed.owner.clone(),
                url: parsed.url.clone(),
                description: None,
                language: None,
                stars: 0,
                default_branch: "main".to_string(),
                updated_at: None,
                readme: None,
                readme_path: None,
                topics: Vec::new(),
                private: false,
            };
            (metadata, None, None, Some(message))
        }
    };

    let target = repo_dir(&library.base, &metadata.owner, &metadata.name)?;
    let repo = Repo {
        id: uuid::Uuid::new_v4().to_string(),
        owner: metadata.owner.clone(),
        name: metadata.name.clone(),
        url: parsed.url,
        description: metadata.description,
        language: metadata.language,
        stars: metadata.stars,
        default_branch: Some(metadata.default_branch),
        local_path: if target.exists() {
            Some(target.to_string_lossy().to_string())
        } else {
            None
        },
        readme_source_path: metadata.readme_path,
        sync_state: STATE_NOT_DOWNLOADED.to_string(),
        remote_commit_sha: None,
        local_commit_sha: None,
        archive_sha256: None,
        archive_size: None,
        last_checked_at: None,
        last_synced_at: None,
        last_error,
        favorite: input.favorite,
        tags: {
            let mut tags = input.tags;
            tags.extend(metadata.topics.clone());
            normalize_tags(tags)
        },
        readme_preview,
        readme_preview_source: readme_source,
        remote_updated_at: metadata.updated_at.clone(),
        created_at: now.clone(),
        updated_at: now,
    };
    library.db.insert_repo(&repo).await?;
    Ok(repo)
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut out: Vec<String> = tags
        .into_iter()
        .map(|t| t.trim().to_lowercase())
        .filter(|t| !t.is_empty())
        .collect();
    out.sort();
    out.dedup();
    out
}

#[tauri::command]
pub async fn update_repo(
    state: State<'_, AppState>,
    input: UpdateRepoInput,
) -> Result<Repo, String> {
    inner_update_repo(&state, input)
        .await
        .map_err(|e| e.to_string())
}

async fn inner_update_repo(state: &AppState, input: UpdateRepoInput) -> AppResult<Repo> {
    let mut repo = state
        .db
        .get_repo(&input.id)
        .await?
        .ok_or_else(|| AppError::Internal("repositorio no encontrado".into()))?;
    repo.tags = normalize_tags(input.tags);
    repo.favorite = input.favorite;
    if let Some(stars) = input.stars {
        repo.stars = stars.max(0);
    }
    if let Some(language) = input.language {
        let language = language.trim();
        repo.language = if language.is_empty() {
            None
        } else {
            Some(language.to_string())
        };
    }
    if let Some(description) = input.description {
        let description = description.trim();
        repo.description = if description.is_empty() {
            None
        } else {
            Some(description.to_string())
        };
    }
    if let Some(readme) = input.readme_preview {
        if readme.trim().is_empty() {
            repo.readme_preview = None;
        } else {
            repo.readme_preview = Some(readme);
            repo.readme_preview_source = Some("github".to_string());
        }
    }
    if let Some(date) = input.remote_updated_at {
        if !date.trim().is_empty() {
            repo.remote_updated_at = Some(date);
        }
    }
    repo.updated_at = now_iso();
    state.db.update_repo_meta(&repo).await?;
    if let Some(local) = repo.local_path.as_deref() {
        update_local_metadata(Path::new(local), &repo)?;
    }
    Ok(repo)
}

fn update_local_metadata(repo_dir: &Path, repo: &Repo) -> AppResult<()> {
    let path = repo_dir.join("metadata.json");
    if !path.exists() {
        return Ok(());
    }
    let text = std::fs::read_to_string(&path)?;
    let mut metadata: MetadataFile = serde_json::from_str(&text)?;
    metadata.description = repo.description.clone();
    metadata.language = repo.language.clone();
    metadata.stars = repo.stars;
    metadata.tags = repo.tags.clone();
    metadata.favorite = repo.favorite;
    let json = serde_json::to_vec_pretty(&metadata)?;
    crate::paths::write_atomic(&path, &json)?;
    Ok(())
}

#[tauri::command]
pub async fn delete_repo(
    state: State<'_, AppState>,
    input: DeleteRepoInput,
) -> Result<DeleteResult, String> {
    let _guard = state.sync_lock.lock().await;
    let repo = state
        .db
        .get_repo(&input.id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "repositorio no encontrado".to_string())?;
    let library = state.require_library().await.map_err(|e| e.to_string())?;
    let library_root = library.base;
    delete::delete_repo(&state.db, &repo, input.delete_from_disk, &library_root)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn check_updates(
    state: State<'_, AppState>,
    app: AppHandle,
) -> Result<CheckSummary, String> {
    let repos = state.db.list_repos().await.map_err(|e| e.to_string())?;
    let settings = state.settings_snapshot().await;
    let token = state.token.get();
    let op_id = uuid::Uuid::new_v4().to_string();
    let (_tx, mut rx) = unbounded_channel::<SyncProgress>();
    let forward_app = app.clone();
    let forward = tauri::async_runtime::spawn(async move {
        while let Some(p) = rx.recv().await {
            let _ = forward_app.emit("sync-progress", p);
        }
    });
    let summary = sync::check_updates(
        &state.db,
        &state.github,
        &repos,
        token.as_deref(),
        &op_id,
        &_tx,
    )
    .await
    .map_err(|e| e.to_string())?;
    drop(_tx);
    let _ = forward.await;
    let _ = settings;
    Ok(summary)
}

#[tauri::command]
pub async fn download_repo(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> Result<SyncSummary, String> {
    inner_download(&state, &app, &id)
        .await
        .map_err(|e| e.to_string())
}

async fn inner_download(state: &AppState, app: &AppHandle, id: &str) -> AppResult<SyncSummary> {
    let _guard = state.sync_lock.lock().await;
    let repo = state
        .db
        .get_repo(id)
        .await?
        .ok_or_else(|| AppError::Internal("repositorio no encontrado".into()))?;
    run_sync(state, app, vec![repo]).await
}

#[tauri::command]
pub async fn sync_all(state: State<'_, AppState>, app: AppHandle) -> Result<SyncSummary, String> {
    let _guard = state.sync_lock.lock().await;
    let repos = state.db.list_repos().await.map_err(|e| e.to_string())?;
    run_sync(&state, &app, repos)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn sync_repo(
    state: State<'_, AppState>,
    app: AppHandle,
    id: String,
) -> Result<SyncSummary, String> {
    inner_download(&state, &app, &id)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn clone_repo(
    state: State<'_, AppState>,
    app: AppHandle,
    input: CloneInput,
) -> Result<SyncSummary, String> {
    let _guard = state.sync_lock.lock().await;
    let repo = state
        .db
        .get_repo(&input.id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "repositorio no encontrado".to_string())?;
    let settings = state.settings_snapshot().await;
    let token = state.token.get();
    let op_id = uuid::Uuid::new_v4().to_string();
    let cancel = state.register_operation(&op_id);
    let (tx, mut rx) = unbounded_channel::<SyncProgress>();
    let forward_app = app.clone();
    let forward = tauri::async_runtime::spawn(async move {
        while let Some(progress) = rx.recv().await {
            let _ = forward_app.emit("sync-progress", progress);
        }
    });
    let result = crate::clone::clone_repo(
        &state.db,
        &state.github,
        &repo,
        &settings,
        token.as_deref(),
        &input,
        &op_id,
        cancel,
        tx.clone(),
    )
    .await;
    drop(tx);
    let _ = forward.await;
    state.finish_operation(&op_id);
    result.map_err(|e| e.to_string())
}

pub(crate) async fn run_sync(
    state: &AppState,
    app: &AppHandle,
    repos: Vec<Repo>,
) -> AppResult<SyncSummary> {
    let settings = state.settings_snapshot().await;
    let token = state.token.get();
    let op_id = uuid::Uuid::new_v4().to_string();
    let cancel = state.register_operation(&op_id);
    let (tx, mut rx) = unbounded_channel::<SyncProgress>();
    let forward_app = app.clone();
    let forward = tauri::async_runtime::spawn(async move {
        while let Some(p) = rx.recv().await {
            let _ = forward_app.emit("sync-progress", p);
        }
    });
    let summary = sync::sync_repos(
        &state.db,
        &state.github,
        &repos,
        &settings,
        token.as_deref(),
        &op_id,
        cancel,
        tx.clone(),
    )
    .await;
    drop(tx);
    let _ = forward.await;
    state.finish_operation(&op_id);
    summary
}

#[tauri::command]
pub async fn git_clone(
    state: State<'_, AppState>,
    app: AppHandle,
    input: CloneInput,
) -> Result<GitCloneResult, String> {
    let _guard = state.sync_lock.lock().await;
    let repo = state
        .db
        .get_repo(&input.id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "repositorio no encontrado".to_string())?;
    let token = state.token.get();
    let op_id = uuid::Uuid::new_v4().to_string();
    let (tx, mut rx) = unbounded_channel::<SyncProgress>();
    let forward_app = app.clone();
    let forward = tauri::async_runtime::spawn(async move {
        while let Some(progress) = rx.recv().await {
            let _ = forward_app.emit("sync-progress", progress);
        }
    });
    let result =
        crate::gitclone::git_clone(&repo, &input, token.as_deref(), &op_id, tx.clone()).await;
    drop(tx);
    let _ = forward.await;
    result.map_err(|e| e.to_string())
}

#[tauri::command]
pub fn cancel_operation(state: State<'_, AppState>, operation_id: String) -> bool {
    state.cancel_operation(&operation_id)
}

#[tauri::command]
pub async fn export_package(
    state: State<'_, AppState>,
    input: ExportInput,
) -> Result<ExportResult, String> {
    let repo = state
        .db
        .get_repo(&input.id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "repositorio no encontrado".to_string())?;
    export::export_package(&repo, &input.mode, &input.destination).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_readme(state: State<'_, AppState>, id: String) -> Result<ReadmePayload, String> {
    let repo = state
        .db
        .get_repo(&id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "repositorio no encontrado".to_string())?;
    if let Some(local) = repo.local_path.as_deref() {
        let local = Path::new(local);
        if local.join("README.md").exists() {
            let (raw, _hash) = readme::read_local_readme(local)
                .map_err(|e| e.to_string())?
                .ok_or_else(|| "README local no encontrado".to_string())?;
            let (asset_paths, source_path) =
                local_snapshot_assets(local, &repo).map_err(|e| e.to_string())?;
            let payload = readme::build_readme_payload(
                raw,
                Some(source_path),
                &asset_paths,
                local,
                "snapshot",
            )
            .map_err(|e| e.to_string())?;
            return Ok(payload);
        }
    }
    if let Some(preview) = repo.readme_preview.clone() {
        let html = readme::render_markdown(&preview);
        return Ok(ReadmePayload {
            raw: preview,
            html,
            assets: Vec::new(),
            source: "github".to_string(),
            source_path: repo.readme_source_path.clone(),
        });
    }
    Err("El repositorio no tiene README disponible. Descárgalo para verlo.".to_string())
}

fn local_snapshot_assets(local: &Path, repo: &Repo) -> AppResult<(Vec<String>, String)> {
    let path = local.join("metadata.json");
    if path.exists() {
        let text = std::fs::read_to_string(&path)?;
        let metadata: MetadataFile = serde_json::from_str(&text)?;
        return Ok((
            metadata.assets.into_iter().map(|a| a.path).collect(),
            metadata.readme.source_path,
        ));
    }
    Ok((
        Vec::new(),
        repo.readme_source_path
            .clone()
            .unwrap_or_else(|| "README.md".to_string()),
    ))
}

#[tauri::command]
pub async fn pick_folder(default_path: Option<String>) -> Result<Option<String>, String> {
    let mut dialog = rfd::AsyncFileDialog::new();
    if let Some(path) = default_path {
        if !path.trim().is_empty() {
            dialog = dialog.set_directory(expand_tilde(&path));
        }
    }
    Ok(dialog
        .pick_folder()
        .await
        .map(|handle| handle.path().to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn pick_save_file(default_name: String) -> Result<Option<String>, String> {
    Ok(rfd::AsyncFileDialog::new()
        .set_file_name(&default_name)
        .save_file()
        .await
        .map(|handle| handle.path().to_string_lossy().to_string()))
}

#[tauri::command]
pub fn open_url(url: String) -> Result<(), String> {
    let parsed = url::Url::parse(&url).map_err(|e| e.to_string())?;
    if !matches!(parsed.scheme(), "http" | "https") {
        return Err("solo se pueden abrir enlaces http/https".to_string());
    }
    open::that(parsed.as_str()).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn open_repo_folder(state: State<'_, AppState>, id: String) -> Result<(), String> {
    let repo = state
        .db
        .get_repo(&id)
        .await
        .map_err(|e| e.to_string())?
        .ok_or_else(|| "repositorio no encontrado".to_string())?;
    let path = repo
        .local_path
        .ok_or_else(|| "el repositorio no está descargado".to_string())?;
    open::that(path).map_err(|e| e.to_string())
}

#[tauri::command]
pub fn copy_text(text: String) -> Result<(), String> {
    let mut clipboard = arboard::Clipboard::new().map_err(|e| e.to_string())?;
    clipboard.set_text(text).map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn get_settings(state: State<'_, AppState>) -> Result<Settings, String> {
    Ok(state.settings_snapshot().await)
}

#[tauri::command]
pub async fn save_settings(
    state: State<'_, AppState>,
    app: AppHandle,
    input: SaveSettingsInput,
) -> Result<Settings, String> {
    let settings = inner_save_settings(&state, input)
        .await
        .map_err(|e| e.to_string())?;
    let root = expand_tilde(&settings.library_root);
    if root.exists() {
        let _ = app.asset_protocol_scope().allow_directory(&root, true);
    }
    Ok(settings)
}

async fn inner_save_settings(state: &AppState, input: SaveSettingsInput) -> AppResult<Settings> {
    if input.daily_sync_time.is_empty() {
        return Err(AppError::Internal("hora de sincronización vacía".into()));
    }
    let library = state.require_library().await?;
    let root = library.base.clone();

    let mut settings = state.settings_snapshot().await;
    let old_daemon = settings.daemon_enabled;
    let old_time = settings.daily_sync_time.clone();

    let mut login = settings.github_login.clone();
    let mut token_saved = settings.github_token_saved;
    if input.clear_token {
        state.token.set(None).await?;
        token_saved = false;
        login = None;
    } else if let Some(token) = input.github_token.clone().filter(|t| !t.trim().is_empty()) {
        let login_name = state.github.test_token(&token).await?;
        token_saved = state.token.set(Some(token)).await?;
        login = Some(login_name);
    }

    settings.library_root = root.to_string_lossy().to_string();
    settings.sync_on_start = input.sync_on_start;
    settings.daemon_enabled = input.daemon_enabled;
    settings.daily_sync_time = input.daily_sync_time.clone();
    settings.notify_only_updates = input.notify_only_updates;
    settings.zip_mode = input.zip_mode;
    settings.github_token_saved = token_saved;
    settings.github_login = login;

    if input.daemon_enabled {
        daemon::install(&settings.daily_sync_time)?;
    } else if old_daemon || old_time != settings.daily_sync_time {
        daemon::disable()?;
    }

    state.db.save_settings(&settings).await?;
    state.update_settings(settings.clone()).await;
    Ok(settings)
}

#[tauri::command]
pub async fn add_quick_folder(
    state: State<'_, AppState>,
    path: String,
) -> Result<Settings, String> {
    let mut settings = state.settings_snapshot().await;
    let path = path.trim().to_string();
    if path.is_empty() {
        return Err("ruta vacía".to_string());
    }
    if !settings.quick_folders.iter().any(|p| p == &path) {
        settings.quick_folders.push(path);
        if settings.quick_folders.len() > 12 {
            settings.quick_folders.remove(0);
        }
        state
            .db
            .save_settings(&settings)
            .await
            .map_err(|e| e.to_string())?;
        state.update_settings(settings.clone()).await;
    }
    Ok(settings)
}

#[tauri::command]
pub async fn remove_quick_folder(
    state: State<'_, AppState>,
    path: String,
) -> Result<Settings, String> {
    let mut settings = state.settings_snapshot().await;
    settings.quick_folders.retain(|p| p != &path);
    state
        .db
        .save_settings(&settings)
        .await
        .map_err(|e| e.to_string())?;
    state.update_settings(settings.clone()).await;
    Ok(settings)
}

#[tauri::command]
pub async fn get_token_status(state: State<'_, AppState>) -> Result<TokenStatus, String> {
    let Some(token) = state.token.get() else {
        return Ok(TokenStatus {
            present: false,
            valid: false,
            login: None,
            message: "Sin token cargado".to_string(),
        });
    };
    let saved_login = state.settings_snapshot().await.github_login;
    match state.github.test_token(&token).await {
        Ok(login) => Ok(TokenStatus {
            present: true,
            valid: true,
            login: Some(login),
            message: "Token válido".to_string(),
        }),
        Err(AppError::GithubAuth(_)) => Ok(TokenStatus {
            present: true,
            valid: false,
            login: saved_login,
            message: "Token caducado o inválido".to_string(),
        }),
        Err(err) => Ok(TokenStatus {
            present: true,
            valid: false,
            login: saved_login,
            message: format!("Token cargado; no se pudo verificar: {err}"),
        }),
    }
}

#[tauri::command]
pub async fn test_github_token(
    state: State<'_, AppState>,
    token: String,
) -> Result<TokenInfo, String> {
    if token.trim().is_empty() {
        return Ok(TokenInfo {
            valid: false,
            login: None,
            message: "Token vacío".to_string(),
        });
    }
    match state.github.test_token(&token).await {
        Ok(login) => Ok(TokenInfo {
            valid: true,
            login: Some(login.clone()),
            message: format!("Token válido para @{login}"),
        }),
        Err(err) => Ok(TokenInfo {
            valid: false,
            login: None,
            message: err.to_string(),
        }),
    }
}

#[tauri::command]
pub async fn get_daemon_status(state: State<'_, AppState>) -> Result<DaemonStatus, String> {
    let settings = state.settings_snapshot().await;
    Ok(daemon::status(settings.daemon_enabled))
}

#[tauri::command]
pub async fn set_daemon_enabled(
    state: State<'_, AppState>,
    input: DaemonInput,
) -> Result<DaemonStatus, String> {
    inner_set_daemon(&state, input)
        .await
        .map_err(|e| e.to_string())
}

async fn inner_set_daemon(state: &AppState, input: DaemonInput) -> AppResult<DaemonStatus> {
    let mut settings = state.settings_snapshot().await;
    if input.enabled {
        daemon::install(&input.time)?;
    } else {
        daemon::disable()?;
    }
    settings.daemon_enabled = input.enabled;
    settings.daily_sync_time = input.time;
    state.db.save_settings(&settings).await?;
    state.update_settings(settings.clone()).await;
    Ok(daemon::status(settings.daemon_enabled))
}

#[tauri::command]
pub async fn rebuild_index(state: State<'_, AppState>) -> Result<RebuildResult, String> {
    inner_rebuild_index(&state).await.map_err(|e| e.to_string())
}

async fn inner_rebuild_index(state: &AppState) -> AppResult<RebuildResult> {
    let library = state.require_library().await?;
    let root = library.base;
    let mut result = RebuildResult {
        imported: 0,
        skipped: 0,
        errors: 0,
    };
    if !root.exists() {
        return Ok(result);
    }
    for owner_entry in std::fs::read_dir(&root)? {
        let owner_entry = match owner_entry {
            Ok(e) => e,
            Err(_) => {
                result.errors += 1;
                continue;
            }
        };
        if !owner_entry.file_type()?.is_dir() {
            continue;
        }
        for repo_entry in std::fs::read_dir(owner_entry.path())? {
            let repo_entry = match repo_entry {
                Ok(e) => e,
                Err(_) => {
                    result.errors += 1;
                    continue;
                }
            };
            if !repo_entry.file_type()?.is_dir() {
                continue;
            }
            let metadata_path = repo_entry.path().join("metadata.json");
            if !metadata_path.exists() {
                continue;
            }
            let text = match std::fs::read_to_string(&metadata_path) {
                Ok(t) => t,
                Err(_) => {
                    result.errors += 1;
                    continue;
                }
            };
            let metadata: MetadataFile = match serde_json::from_str(&text) {
                Ok(m) => m,
                Err(_) => {
                    result.errors += 1;
                    continue;
                }
            };
            if state.db.find_by_url(&metadata.url).await?.is_some() {
                result.skipped += 1;
                continue;
            }
            let now = now_iso();
            let repo = Repo {
                id: metadata.repo_id,
                owner: metadata.owner,
                name: metadata.name,
                url: metadata.url,
                description: metadata.description,
                language: metadata.language,
                stars: metadata.stars,
                default_branch: Some(metadata.default_branch),
                local_path: Some(repo_entry.path().to_string_lossy().to_string()),
                readme_source_path: Some(metadata.readme.source_path),
                sync_state: STATE_UP_TO_DATE.to_string(),
                remote_commit_sha: Some(metadata.commit_sha.clone()),
                local_commit_sha: Some(metadata.commit_sha),
                archive_sha256: Some(metadata.archive.sha256),
                archive_size: Some(metadata.archive.size as i64),
                last_checked_at: Some(metadata.checked_at),
                last_synced_at: Some(metadata.downloaded_at),
                last_error: None,
                favorite: metadata.favorite,
                tags: metadata.tags,
                readme_preview: None,
                readme_preview_source: None,
                remote_updated_at: metadata.commit_date.clone(),
                created_at: now.clone(),
                updated_at: now,
            };
            state.db.insert_repo(&repo).await?;
            result.imported += 1;
        }
    }
    Ok(result)
}

#[tauri::command]
pub fn get_app_info(state: State<'_, AppState>) -> AppInfo {
    state.app_info()
}

// Keep imports used by generated command wrappers.
#[allow(dead_code)]
fn _type_helpers(_db: &Db, _github: &GithubClient, _cancel: Arc<AtomicBool>, _p: PathBuf) {}
