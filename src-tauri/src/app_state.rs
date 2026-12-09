use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::github::GithubClient;
use crate::library::{self, Library};
use crate::logging::SharedLog;
use crate::models::{AppInfo, Settings, APP_VERSION};
use crate::paths::config_dir;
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
    pub library: RwLock<Option<Library>>,
    pub db: Db,
    pub github: GithubClient,
    pub settings: RwLock<Settings>,
    pub token: TokenManager,
    pub sync_lock: Arc<tokio::sync::Mutex<()>>,
    pub operations: Mutex<HashMap<String, Arc<AtomicBool>>>,
    pub config_dir: PathBuf,
    pub start_mode: StartMode,
    pub tray_active: AtomicBool,
    pub log: SharedLog,
}

impl AppState {
    pub async fn initialize(start_mode: StartMode, log: SharedLog) -> AppResult<Self> {
        let config = config_dir();
        std::fs::create_dir_all(&config)?;
        let github = GithubClient::new()?;
        let token = TokenManager::new();
        token.load().await;

        let mut active_library = None;
        let mut settings = Settings::default();
        if let Some(base) = library::read_active() {
            match library::open_existing(&base) {
                Ok(lib) => {
                    if let Err(err) = lib.db.rebase_library(&lib.base).await {
                        tracing::warn!("no se pudo rebasar la biblioteca: {err}");
                    }
                    settings = lib.db.get_settings().await?;
                    log.set_file(Some(&library::log_path(&lib.base)))?;
                    active_library = Some(lib);
                }
                Err(err) => {
                    tracing::warn!("no se pudo abrir la biblioteca activa: {err}");
                }
            }
        }

        let db = match &active_library {
            Some(lib) => lib.db.clone(),
            None => Db::in_memory()?,
        };

        Ok(Self {
            library: RwLock::new(active_library),
            db,
            github,
            settings: RwLock::new(settings),
            token,
            sync_lock: Arc::new(tokio::sync::Mutex::new(())),
            operations: Mutex::new(HashMap::new()),
            config_dir: config,
            start_mode,
            tray_active: AtomicBool::new(false),
            log,
        })
    }

    pub async fn library(&self) -> Option<Library> {
        self.library.read().await.clone()
    }

    pub async fn require_library(&self) -> AppResult<Library> {
        self.library().await.ok_or(AppError::NoLibraryOpen)
    }

    pub async fn db(&self) -> AppResult<Db> {
        Ok(self.db.clone())
    }

    pub async fn library_base(&self) -> Option<PathBuf> {
        self.library().await.map(|lib| lib.base)
    }

    pub async fn library_name(&self) -> Option<String> {
        self.library().await.map(|lib| lib.name)
    }

    pub async fn set_library(&self, library: Option<Library>, settings: Settings) -> AppResult<()> {
        let log_path = library.as_ref().map(|lib| library::log_path(&lib.base));
        match &library {
            Some(lib) => self.db.replace_with(&lib.db)?,
            None => self.db.replace_with(&Db::in_memory()?)?,
        }
        *self.library.write().await = library;
        *self.settings.write().await = settings;
        self.log.set_file(log_path.as_deref())?;
        Ok(())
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
