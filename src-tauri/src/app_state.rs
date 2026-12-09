use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::github::GithubClient;
use crate::models::{AppInfo, Settings, APP_VERSION};
use crate::paths::app_data_dir;
use crate::token_store::TokenManager;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use tokio::sync::RwLock;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartMode {
    Normal,
    BackgroundSync,
    SyncNow,
}

pub struct AppState {
    pub db: Db,
    pub github: GithubClient,
    pub settings: RwLock<Settings>,
    pub token: TokenManager,
    pub sync_lock: Arc<tokio::sync::Mutex<()>>,
    pub operations: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub app_data_dir: PathBuf,
    pub start_mode: StartMode,
    pub tray_active: AtomicBool,
}

impl AppState {
    pub async fn initialize(start_mode: StartMode) -> AppResult<Self> {
        let data = app_data_dir();
        std::fs::create_dir_all(&data)?;
        let db = Db::open(&data.join("repositeca.db"))?;
        let mut settings = db.get_settings().await?;
        let token = TokenManager::new();
        let saved = token.load().await;
        settings.github_token_saved = saved;
        if saved && settings.github_login.is_none() {
            // Login will be refreshed when the user tests the token.
        }
        let github = GithubClient::new()?;
        Ok(Self {
            db,
            github,
            settings: RwLock::new(settings),
            token,
            sync_lock: Arc::new(tokio::sync::Mutex::new(())),
            operations: Mutex::new(HashMap::new()),
            app_data_dir: data,
            start_mode,
            tray_active: AtomicBool::new(false),
        })
    }

    pub async fn settings_snapshot(&self) -> Settings {
        self.settings.read().await.clone()
    }

    pub async fn update_settings(&self, settings: Settings) {
        *self.settings.write().await = settings;
    }

    pub fn register_operation(&self, id: &str) -> Arc<AtomicBool> {
        let cancel = Arc::new(AtomicBool::new(false));
        self.operations
            .lock()
            .unwrap()
            .insert(id.to_string(), cancel.clone());
        cancel
    }

    pub fn cancel_operation(&self, id: &str) -> bool {
        if let Some(flag) = self.operations.lock().unwrap().get(id) {
            flag.store(true, Ordering::SeqCst);
            true
        } else {
            false
        }
    }

    pub fn finish_operation(&self, id: &str) {
        self.operations.lock().unwrap().remove(id);
    }

    pub fn app_info(&self) -> AppInfo {
        AppInfo {
            name: "AKG Repositeca".to_string(),
            version: APP_VERSION.to_string(),
            author: "Ahmed Geilani".to_string(),
            repository: "https://github.com/akgeilani-tech/AKGRepositeca".to_string(),
            license: "MIT".to_string(),
        }
    }

    pub fn require_token(&self) -> AppResult<Option<String>> {
        Ok(self.token.get())
    }
}

pub fn ensure_not_flatpak_daemon() -> AppResult<()> {
    if crate::daemon::is_flatpak() {
        return Err(AppError::Daemon(
            "el demonio no está disponible dentro de Flatpak".into(),
        ));
    }
    Ok(())
}
