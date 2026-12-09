use crate::error::{AppError, AppResult};
use crate::models::*;
use rusqlite::{params, Connection, OptionalExtension, Row};
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

#[derive(Clone)]
pub struct Db {
    conn: Arc<Mutex<Arc<Mutex<Connection>>>>,
}

impl Db {
    pub fn open(path: &Path) -> AppResult<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let conn = Connection::open(path)?;
        Self::from_connection(conn, true)
    }

    pub fn in_memory() -> AppResult<Self> {
        let conn = Connection::open_in_memory()?;
        Self::from_connection(conn, false)
    }

    fn from_connection(conn: Connection, wal: bool) -> AppResult<Self> {
        conn.pragma_update(None, "foreign_keys", "ON")?;
        if wal {
            let _: String = conn.query_row("PRAGMA journal_mode=WAL", [], |r| r.get(0))?;
        }
        let version: i64 = conn.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version == 0 {
            conn.execute_batch(SCHEMA)?;
            conn.pragma_update(None, "user_version", 2)?;
        } else if version == 1 {
            conn.execute("ALTER TABLE repos ADD COLUMN remote_updated_at TEXT", [])?;
            conn.pragma_update(None, "user_version", 2)?;
        } else if version != 2 {
            return Err(AppError::Db(format!(
                "versión de esquema no soportada: {version}"
            )));
        }
        Ok(Self {
            conn: Arc::new(Mutex::new(Arc::new(Mutex::new(conn)))),
        })
    }

    pub fn replace_with(&self, other: &Db) -> AppResult<()> {
        let other_inner = other
            .conn
            .lock()
            .map_err(|_| AppError::Db("mutex envenenado".into()))?
            .clone();
        *self
            .conn
            .lock()
            .map_err(|_| AppError::Db("mutex envenenado".into()))? = other_inner;
        Ok(())
    }

    async fn with_conn<T, F>(&self, f: F) -> AppResult<T>
    where
        T: Send + 'static,
        F: FnOnce(&mut Connection) -> AppResult<T> + Send + 'static,
    {
        let conn = self
            .conn
            .lock()
            .map_err(|_| AppError::Db("mutex envenenado".into()))?
            .clone();
        tokio::task::spawn_blocking(move || {
            let mut guard = conn
                .lock()
                .map_err(|_| AppError::Db("mutex envenenado".into()))?;
            f(&mut guard)
        })
        .await
        .map_err(|e| AppError::Db(e.to_string()))?
    }

    pub async fn list_repos(&self) -> AppResult<Vec<Repo>> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare(
                "SELECT id, owner, name, url, description, language, stars, default_branch,
                        local_path, readme_source_path, sync_state, remote_commit_sha,
                        local_commit_sha, archive_sha256, archive_size, last_checked_at,
                        last_synced_at, last_error, favorite, readme_preview,
                        readme_preview_source, remote_updated_at, created_at, updated_at
                 FROM repos ORDER BY favorite DESC, name COLLATE NOCASE ASC",
            )?;
            let rows = stmt.query_map([], row_to_repo)?;
            let mut repos = Vec::new();
            for row in rows {
                let mut repo = row?;
                repo.tags = load_tags(conn, &repo.id)?;
                repos.push(repo);
            }
            Ok(repos)
        })
        .await
    }

    pub async fn get_repo(&self, id: &str) -> AppResult<Option<Repo>> {
        let id = id.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, owner, name, url, description, language, stars, default_branch,
                        local_path, readme_source_path, sync_state, remote_commit_sha,
                        local_commit_sha, archive_sha256, archive_size, last_checked_at,
                        last_synced_at, last_error, favorite, readme_preview,
                        readme_preview_source, remote_updated_at, created_at, updated_at
                 FROM repos WHERE id = ?1",
            )?;
            let mut repo = stmt.query_row(params![id], row_to_repo).optional()?;
            if let Some(ref mut r) = repo {
                r.tags = load_tags(conn, &r.id)?;
            }
            Ok(repo)
        })
        .await
    }

    pub async fn find_by_url(&self, url: &str) -> AppResult<Option<Repo>> {
        let url = url.to_string();
        self.with_conn(move |conn| {
            let mut stmt = conn.prepare(
                "SELECT id, owner, name, url, description, language, stars, default_branch,
                        local_path, readme_source_path, sync_state, remote_commit_sha,
                        local_commit_sha, archive_sha256, archive_size, last_checked_at,
                        last_synced_at, last_error, favorite, readme_preview,
                        readme_preview_source, remote_updated_at, created_at, updated_at
                 FROM repos WHERE url = ?1",
            )?;
            let mut repo = stmt.query_row(params![url], row_to_repo).optional()?;
            if let Some(ref mut r) = repo {
                r.tags = load_tags(conn, &r.id)?;
            }
            Ok(repo)
        })
        .await
    }

    pub async fn insert_repo(&self, repo: &Repo) -> AppResult<()> {
        let repo = repo.clone();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "INSERT INTO repos (
                    id, owner, name, url, description, language, stars, default_branch,
                    local_path, readme_source_path, sync_state, remote_commit_sha,
                    local_commit_sha, archive_sha256, archive_size, last_checked_at,
                    last_synced_at, last_error, favorite, readme_preview,
                    readme_preview_source, remote_updated_at, created_at, updated_at
                 ) VALUES (?1,?2,?3,?4,?5,?6,?7,?8,?9,?10,?11,?12,?13,?14,?15,?16,?17,?18,?19,?20,?21,?22,?23,?24)",
                params![
                    repo.id,
                    repo.owner,
                    repo.name,
                    repo.url,
                    repo.description,
                    repo.language,
                    repo.stars,
                    repo.default_branch,
                    repo.local_path,
                    repo.readme_source_path,
                    repo.sync_state,
                    repo.remote_commit_sha,
                    repo.local_commit_sha,
                    repo.archive_sha256,
                    repo.archive_size,
                    repo.last_checked_at,
                    repo.last_synced_at,
                    repo.last_error,
                    repo.favorite as i64,
                    repo.readme_preview,
                    repo.readme_preview_source,
                    repo.remote_updated_at,
                    repo.created_at,
                    repo.updated_at
                ],
            )?;
            set_tags(&tx, &repo.id, &repo.tags)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    pub async fn update_repo_meta(&self, repo: &Repo) -> AppResult<()> {
        let repo = repo.clone();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            tx.execute(
                "UPDATE repos SET description=?2, language=?3, stars=?4, default_branch=?5,
                    readme_preview=?6, readme_preview_source=?7, favorite=?8, updated_at=?9, remote_updated_at=?10
                 WHERE id=?1",
                params![
                    repo.id,
                    repo.description,
                    repo.language,
                    repo.stars,
                    repo.default_branch,
                    repo.readme_preview,
                    repo.readme_preview_source,
                    repo.favorite as i64,
                    repo.updated_at,
                    repo.remote_updated_at
                ],
            )?;
            set_tags(&tx, &repo.id, &repo.tags)?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn update_sync_state(
        &self,
        id: &str,
        state: &str,
        remote_sha: Option<&str>,
        local_sha: Option<&str>,
        archive_sha: Option<&str>,
        archive_size: Option<i64>,
        last_checked: Option<&str>,
        last_synced: Option<&str>,
        error: Option<&str>,
    ) -> AppResult<()> {
        let id = id.to_string();
        let state = state.to_string();
        let remote_sha = remote_sha.map(str::to_string);
        let local_sha = local_sha.map(str::to_string);
        let archive_sha = archive_sha.map(str::to_string);
        let last_checked = last_checked.map(str::to_string);
        let last_synced = last_synced.map(str::to_string);
        let error = error.map(str::to_string);
        self.with_conn(move |conn| {
            conn.execute(
                "UPDATE repos SET sync_state=?2, remote_commit_sha=COALESCE(?3, remote_commit_sha),
                    local_commit_sha=COALESCE(?4, local_commit_sha),
                    archive_sha256=COALESCE(?5, archive_sha256),
                    archive_size=COALESCE(?6, archive_size),
                    last_checked_at=COALESCE(?7, last_checked_at),
                    last_synced_at=COALESCE(?8, last_synced_at),
                    last_error=?9
                 WHERE id=?1",
                params![
                    id,
                    state,
                    remote_sha,
                    local_sha,
                    archive_sha,
                    archive_size,
                    last_checked,
                    last_synced,
                    error
                ],
            )?;
            Ok(())
        })
        .await
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn set_local_snapshot(
        &self,
        id: &str,
        local_path: &str,
        readme_source_path: &str,
        state: &str,
        commit_sha: &str,
        archive_sha: &str,
        archive_size: i64,
        synced_at: &str,
        checked_at: &str,
    ) -> AppResult<()> {
        let id = id.to_string();
        let local_path = local_path.to_string();
        let readme_source_path = readme_source_path.to_string();
        let state = state.to_string();
        let commit_sha = commit_sha.to_string();
        let archive_sha = archive_sha.to_string();
        let synced_at = synced_at.to_string();
        let checked_at = checked_at.to_string();
        self.with_conn(move |conn| {
            conn.execute(
                "UPDATE repos SET local_path=?2, readme_source_path=?3, sync_state=?4,
                    remote_commit_sha=?5, local_commit_sha=?5, archive_sha256=?6,
                    archive_size=?7, last_synced_at=?8, last_checked_at=?9,
                    last_error=NULL, updated_at=?8
                 WHERE id=?1",
                params![
                    id,
                    local_path,
                    readme_source_path,
                    state,
                    commit_sha,
                    archive_sha,
                    archive_size,
                    synced_at,
                    checked_at
                ],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn set_remote_updated_at(&self, id: &str, date: Option<&str>) -> AppResult<()> {
        let id = id.to_string();
        let date = date.map(str::to_string);
        self.with_conn(move |conn| {
            conn.execute(
                "UPDATE repos SET remote_updated_at=?2 WHERE id=?1",
                params![id, date],
            )?;
            Ok(())
        })
        .await
    }

    pub async fn rebase_library(&self, base: &Path) -> AppResult<()> {
        let base = base.to_path_buf();
        self.with_conn(move |conn| {
            let old: Option<String> = conn
                .query_row(
                    "SELECT value FROM settings WHERE key='library_root'",
                    [],
                    |row| row.get(0),
                )
                .optional()?;
            let old = old.unwrap_or_default();
            let old_path = PathBuf::from(&old);
            let mut stmt = conn.prepare("SELECT id, local_path FROM repos")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, Option<String>>(1)?))
            })?;
            let mut updates = Vec::new();
            for row in rows {
                let (id, path) = row?;
                if let Some(path) = path {
                    let path_buf = PathBuf::from(&path);
                    let rebased = if path_buf.is_absolute() {
                        if !old.is_empty() && path_buf.starts_with(&old_path) {
                            base.join(path_buf.strip_prefix(&old_path).unwrap_or(&path_buf))
                        } else {
                            path_buf
                        }
                    } else {
                        base.join(path_buf)
                    };
                    updates.push((id, rebased.to_string_lossy().to_string()));
                }
            }
            drop(stmt);
            let tx = conn.transaction()?;
            for (id, path) in updates {
                tx.execute(
                    "UPDATE repos SET local_path=?2 WHERE id=?1",
                    params![id, path],
                )?;
            }
            tx.execute(
                "INSERT INTO settings(key,value) VALUES('library_root',?1)
                 ON CONFLICT(key) DO UPDATE SET value=excluded.value",
                params![base.to_string_lossy().to_string()],
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    pub async fn delete_repo(&self, id: &str) -> AppResult<()> {
        let id = id.to_string();
        self.with_conn(move |conn| {
            conn.execute("DELETE FROM repos WHERE id=?1", params![id])?;
            Ok(())
        })
        .await
    }

    pub async fn get_settings(&self) -> AppResult<Settings> {
        self.with_conn(|conn| {
            let mut stmt = conn.prepare("SELECT key, value FROM settings")?;
            let rows = stmt.query_map([], |row| {
                Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
            })?;
            let mut map = HashMap::new();
            for row in rows {
                let (k, v) = row?;
                map.insert(k, v);
            }
            let mut settings = Settings::default();
            if let Some(v) = map.get("library_root") {
                settings.library_root = v.clone();
            }
            if let Some(v) = map.get("sync_on_start") {
                settings.sync_on_start = v == "true";
            }
            if let Some(v) = map.get("daemon_enabled") {
                settings.daemon_enabled = v == "true";
            }
            if let Some(v) = map.get("daily_sync_time") {
                settings.daily_sync_time = v.clone();
            }
            if let Some(v) = map.get("notify_only_updates") {
                settings.notify_only_updates = v == "true";
            }
            if let Some(v) = map.get("github_token_saved") {
                settings.github_token_saved = v == "true";
            }
            settings.github_login = map.get("github_login").cloned();
            settings.last_prompt_date = map.get("last_prompt_date").cloned();
            if let Some(v) = map.get("zip_mode") {
                settings.zip_mode = v.clone();
            }
            if let Some(v) = map.get("quick_folders") {
                settings.quick_folders = serde_json::from_str(v).unwrap_or_default();
            } else if !settings.library_root.is_empty() {
                settings.quick_folders = vec![settings.library_root.clone()];
            }
            Ok(settings)
        })
        .await
    }

    pub async fn save_settings(&self, settings: &Settings) -> AppResult<()> {
        let settings = settings.clone();
        self.with_conn(move |conn| {
            let tx = conn.transaction()?;
            upsert(&tx, "library_root", &settings.library_root)?;
            upsert(
                &tx,
                "sync_on_start",
                if settings.sync_on_start {
                    "true"
                } else {
                    "false"
                },
            )?;
            upsert(
                &tx,
                "daemon_enabled",
                if settings.daemon_enabled {
                    "true"
                } else {
                    "false"
                },
            )?;
            upsert(&tx, "daily_sync_time", &settings.daily_sync_time)?;
            upsert(
                &tx,
                "notify_only_updates",
                if settings.notify_only_updates {
                    "true"
                } else {
                    "false"
                },
            )?;
            upsert(
                &tx,
                "github_token_saved",
                if settings.github_token_saved {
                    "true"
                } else {
                    "false"
                },
            )?;
            upsert(
                &tx,
                "github_login",
                settings.github_login.as_deref().unwrap_or(""),
            )?;
            upsert(
                &tx,
                "last_prompt_date",
                settings.last_prompt_date.as_deref().unwrap_or(""),
            )?;
            upsert(&tx, "zip_mode", &settings.zip_mode)?;
            upsert(
                &tx,
                "quick_folders",
                &serde_json::to_string(&settings.quick_folders)
                    .map_err(|e| AppError::Db(e.to_string()))?,
            )?;
            tx.commit()?;
            Ok(())
        })
        .await
    }

    pub async fn set_setting(&self, key: &str, value: &str) -> AppResult<()> {
        let key = key.to_string();
        let value = value.to_string();
        self.with_conn(move |conn| {
            upsert(conn, &key, &value)?;
            Ok(())
        })
        .await
    }
}

fn upsert(conn: &Connection, key: &str, value: &str) -> AppResult<()> {
    conn.execute(
        "INSERT INTO settings(key, value) VALUES(?1, ?2)
         ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

fn set_tags(conn: &Connection, repo_id: &str, tags: &[String]) -> AppResult<()> {
    conn.execute("DELETE FROM repo_tags WHERE repo_id=?1", params![repo_id])?;
    for tag in tags {
        let tag = tag.trim().to_lowercase();
        if tag.is_empty() {
            continue;
        }
        conn.execute(
            "INSERT INTO tags(name) VALUES(?1) ON CONFLICT(name) DO NOTHING",
            params![tag],
        )?;
        conn.execute(
            "INSERT OR IGNORE INTO repo_tags(repo_id, tag_id)
             SELECT ?1, id FROM tags WHERE name=?2",
            params![repo_id, tag],
        )?;
    }
    Ok(())
}

fn load_tags(conn: &Connection, repo_id: &str) -> AppResult<Vec<String>> {
    let mut stmt = conn.prepare(
        "SELECT t.name FROM tags t JOIN repo_tags rt ON rt.tag_id=t.id
         WHERE rt.repo_id=?1 ORDER BY t.name",
    )?;
    let rows = stmt.query_map(params![repo_id], |row| row.get::<_, String>(0))?;
    let mut tags = Vec::new();
    for row in rows {
        tags.push(row?);
    }
    Ok(tags)
}

fn row_to_repo(row: &Row<'_>) -> rusqlite::Result<Repo> {
    Ok(Repo {
        id: row.get(0)?,
        owner: row.get(1)?,
        name: row.get(2)?,
        url: row.get(3)?,
        description: row.get(4)?,
        language: row.get(5)?,
        stars: row.get(6)?,
        default_branch: row.get(7)?,
        local_path: row.get(8)?,
        readme_source_path: row.get(9)?,
        sync_state: row.get(10)?,
        remote_commit_sha: row.get(11)?,
        local_commit_sha: row.get(12)?,
        archive_sha256: row.get(13)?,
        archive_size: row.get(14)?,
        last_checked_at: row.get(15)?,
        last_synced_at: row.get(16)?,
        last_error: row.get(17)?,
        favorite: row.get::<_, i64>(18)? != 0,
        tags: Vec::new(),
        readme_preview: row.get(19)?,
        readme_preview_source: row.get(20)?,
        remote_updated_at: row.get(21)?,
        created_at: row.get(22)?,
        updated_at: row.get(23)?,
    })
}

const SCHEMA: &str = r#"
CREATE TABLE repos (
  id TEXT PRIMARY KEY,
  owner TEXT NOT NULL,
  name TEXT NOT NULL,
  url TEXT NOT NULL UNIQUE,
  description TEXT,
  language TEXT,
  stars INTEGER NOT NULL DEFAULT 0,
  default_branch TEXT,
  local_path TEXT,
  readme_source_path TEXT,
  sync_state TEXT NOT NULL DEFAULT 'not_downloaded',
  remote_commit_sha TEXT,
  local_commit_sha TEXT,
  archive_sha256 TEXT,
  archive_size INTEGER,
  last_checked_at TEXT,
  last_synced_at TEXT,
  last_error TEXT,
  favorite INTEGER NOT NULL DEFAULT 0,
  readme_preview TEXT,
  readme_preview_source TEXT,
  remote_updated_at TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE tags (
  id INTEGER PRIMARY KEY,
  name TEXT NOT NULL UNIQUE
);

CREATE TABLE repo_tags (
  repo_id TEXT NOT NULL REFERENCES repos(id) ON DELETE CASCADE,
  tag_id INTEGER NOT NULL REFERENCES tags(id) ON DELETE CASCADE,
  PRIMARY KEY (repo_id, tag_id)
);

CREATE TABLE settings (
  key TEXT PRIMARY KEY,
  value TEXT NOT NULL
);

CREATE INDEX idx_repos_owner ON repos(owner);
CREATE INDEX idx_repos_state ON repos(sync_state);
CREATE INDEX idx_repos_favorite ON repos(favorite);
CREATE INDEX idx_repo_tags_tag ON repo_tags(tag_id);
"#;

#[cfg(test)]
mod tests {
    use super::*;

    fn sample_repo() -> Repo {
        let now = "2026-12-08T00:00:00Z".to_string();
        Repo {
            id: "id-1".into(),
            owner: "owner".into(),
            name: "repo".into(),
            url: "https://github.com/owner/repo".into(),
            description: None,
            language: Some("Rust".into()),
            stars: 10,
            default_branch: Some("main".into()),
            local_path: None,
            readme_source_path: None,
            sync_state: STATE_NOT_DOWNLOADED.into(),
            remote_commit_sha: None,
            local_commit_sha: None,
            archive_sha256: None,
            archive_size: None,
            last_checked_at: None,
            last_synced_at: None,
            last_error: None,
            favorite: true,
            tags: vec!["rust".into(), "tauri".into()],
            readme_preview: None,
            readme_preview_source: None,
            remote_updated_at: None,
            created_at: now.clone(),
            updated_at: now,
        }
    }

    #[tokio::test]
    async fn inserts_and_lists_repo() {
        let db = Db::in_memory().unwrap();
        let repo = sample_repo();
        db.insert_repo(&repo).await.unwrap();
        let all = db.list_repos().await.unwrap();
        assert_eq!(all.len(), 1);
        assert_eq!(all[0].tags, vec!["rust", "tauri"]);
        assert!(db.find_by_url(&repo.url).await.unwrap().is_some());
    }

    #[tokio::test]
    async fn settings_roundtrip() {
        let db = Db::in_memory().unwrap();
        let mut s = db.get_settings().await.unwrap();
        s.daemon_enabled = true;
        s.daily_sync_time = "08:30".into();
        db.save_settings(&s).await.unwrap();
        let loaded = db.get_settings().await.unwrap();
        assert!(loaded.daemon_enabled);
        assert_eq!(loaded.daily_sync_time, "08:30");
    }
}
