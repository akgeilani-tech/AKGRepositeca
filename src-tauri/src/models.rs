use serde::{Deserialize, Serialize};

pub const APP_VERSION: &str = "1.1.6";
pub const SCHEMA_VERSION: u32 = 1;

pub const STATE_NOT_DOWNLOADED: &str = "not_downloaded";
pub const STATE_UP_TO_DATE: &str = "up_to_date";
pub const STATE_UPDATE_AVAILABLE: &str = "update_available";
pub const STATE_CHECKING: &str = "checking";
pub const STATE_ERROR: &str = "error";
pub const STATE_UNKNOWN_OFFLINE: &str = "unknown_offline";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Repo {
    pub id: String,
    pub owner: String,
    pub name: String,
    pub url: String,
    pub description: Option<String>,
    pub language: Option<String>,
    pub stars: i64,
    pub default_branch: Option<String>,
    pub local_path: Option<String>,
    pub readme_source_path: Option<String>,
    pub sync_state: String,
    pub remote_commit_sha: Option<String>,
    pub local_commit_sha: Option<String>,
    pub archive_sha256: Option<String>,
    pub archive_size: Option<i64>,
    pub last_checked_at: Option<String>,
    pub last_synced_at: Option<String>,
    pub last_error: Option<String>,
    pub favorite: bool,
    pub tags: Vec<String>,
    pub readme_preview: Option<String>,
    pub readme_preview_source: Option<String>,
    pub remote_updated_at: Option<String>,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Settings {
    pub library_root: String,
    pub sync_on_start: bool,
    pub daemon_enabled: bool,
    pub daily_sync_time: String,
    pub notify_only_updates: bool,
    pub github_token_saved: bool,
    pub github_login: Option<String>,
    pub last_prompt_date: Option<String>,
    pub zip_mode: String,
    #[serde(default)]
    pub quick_folders: Vec<String>,
}

impl Default for Settings {
    fn default() -> Self {
        let home = dirs::home_dir().unwrap_or_else(|| std::path::PathBuf::from("."));
        Self {
            library_root: home
                .join("Repositeca")
                .join("GitHub_Vault")
                .to_string_lossy()
                .to_string(),
            sync_on_start: false,
            daemon_enabled: false,
            daily_sync_time: "09:00".to_string(),
            notify_only_updates: true,
            github_token_saved: false,
            github_login: None,
            last_prompt_date: None,
            zip_mode: "full".to_string(),
            quick_folders: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GithubMetadata {
    pub name: String,
    pub owner: String,
    pub url: String,
    pub description: Option<String>,
    pub language: Option<String>,
    pub stars: i64,
    pub default_branch: String,
    pub updated_at: Option<String>,
    pub readme: Option<String>,
    pub readme_path: Option<String>,
    pub topics: Vec<String>,
    pub private: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AddRepoInput {
    pub url: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct UpdateRepoInput {
    pub id: String,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub favorite: bool,
    #[serde(default)]
    pub stars: Option<i64>,
    #[serde(default)]
    pub language: Option<String>,
    #[serde(default)]
    pub description: Option<String>,
    #[serde(default)]
    pub readme_preview: Option<String>,
    #[serde(default)]
    pub remote_updated_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AssetMeta {
    pub path: String,
    pub size: u64,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadmeMeta {
    pub file: String,
    pub source_path: String,
    pub sha256: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ArchiveMeta {
    pub file: String,
    pub sha256: String,
    pub size: u64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct MetadataFile {
    pub schema_version: u32,
    pub app_version: String,
    pub repo_id: String,
    pub name: String,
    pub owner: String,
    pub url: String,
    pub description: Option<String>,
    pub language: Option<String>,
    pub stars: i64,
    pub default_branch: String,
    pub commit_sha: String,
    pub commit_date: Option<String>,
    pub readme: ReadmeMeta,
    pub archive: ArchiveMeta,
    pub assets: Vec<AssetMeta>,
    pub tags: Vec<String>,
    pub favorite: bool,
    pub downloaded_at: String,
    pub checked_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ReadmePayload {
    pub raw: String,
    pub html: String,
    pub assets: Vec<String>,
    pub source: String,
    pub source_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncProgress {
    pub operation_id: String,
    pub repo_id: String,
    pub repo_name: String,
    pub phase: String,
    pub current: u64,
    pub total: Option<u64>,
    pub percent: Option<f64>,
    #[serde(default)]
    pub estimated: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncResult {
    pub repo_id: String,
    pub repo_name: String,
    pub state: String,
    pub message: String,
    pub updated: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SyncSummary {
    pub operation_id: String,
    pub total: usize,
    pub updated: usize,
    pub up_to_date: usize,
    pub failed: usize,
    pub cancelled: bool,
    pub results: Vec<SyncResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CheckSummary {
    pub total: usize,
    pub updates: usize,
    pub up_to_date: usize,
    pub not_downloaded: usize,
    pub errors: usize,
    pub results: Vec<SyncResult>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteResult {
    pub deleted_from_library: bool,
    pub deleted_from_disk: bool,
    pub local_path: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct GitCloneResult {
    pub path: String,
    pub source: String,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportResult {
    pub path: String,
    pub mode: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonStatus {
    pub enabled: bool,
    pub systemd_available: bool,
    pub next_run: Option<String>,
    pub unit_path: Option<String>,
    pub flatpak: bool,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenInfo {
    pub valid: bool,
    pub login: Option<String>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppInfo {
    pub name: String,
    pub version: String,
    pub author: String,
    pub repository: String,
    pub license: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AppStatePayload {
    pub repos: Vec<Repo>,
    pub settings: Settings,
    pub app_info: AppInfo,
    pub daemon_status: DaemonStatus,
    pub needs_setup: bool,
    pub has_library: bool,
    pub library_name: Option<String>,
    pub library_path: Option<String>,
    pub github_token_loaded: bool,
    pub background: bool,
    pub sync_now: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct TokenStatus {
    pub present: bool,
    pub valid: bool,
    pub login: Option<String>,
    pub message: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct OpenLibraryInput {
    pub path: String,
    #[serde(default)]
    pub create: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SaveSettingsInput {
    pub library_root: String,
    pub sync_on_start: bool,
    pub daemon_enabled: bool,
    pub daily_sync_time: String,
    pub notify_only_updates: bool,
    pub zip_mode: String,
    pub github_token: Option<String>,
    #[serde(default)]
    pub clear_token: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DeleteRepoInput {
    pub id: String,
    #[serde(default)]
    pub delete_from_disk: bool,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ExportInput {
    pub id: String,
    pub mode: String,
    pub destination: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct DaemonInput {
    pub enabled: bool,
    pub time: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct CloneInput {
    pub id: String,
    pub base_dir: String,
    pub create_subfolder: bool,
    pub source: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RebuildResult {
    pub imported: usize,
    pub skipped: usize,
    pub errors: usize,
}
