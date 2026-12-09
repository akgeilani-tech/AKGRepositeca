use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::paths::{
    active_library_file, ensure_absolute, expand_tilde, library_db_path, library_logs_dir,
};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

#[derive(Clone)]
pub struct Library {
    pub base: PathBuf,
    pub name: String,
    pub db: Db,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct LibraryInspection {
    pub path: String,
    pub name: String,
    pub has_db: bool,
    pub empty: bool,
}

pub fn name_for_base(base: &Path) -> AppResult<String> {
    base.file_name()
        .and_then(|name| name.to_str())
        .map(str::trim)
        .filter(|name| !name.is_empty())
        .map(ToString::to_string)
        .ok_or_else(|| {
            AppError::Path("la biblioteca debe estar dentro de un directorio con nombre".into())
        })
}

pub fn log_path(base: &Path) -> PathBuf {
    library_logs_dir(base).join("repositeca.log")
}

pub fn inspect(base: &Path) -> AppResult<LibraryInspection> {
    let base = ensure_absolute(&expand_tilde(&base.to_string_lossy()))?;
    let name = name_for_base(&base)?;
    let db_path = library_db_path(&base);
    let has_db = db_path.exists();
    let empty = if base.exists() {
        std::fs::read_dir(&base)?.next().is_none()
    } else {
        true
    };
    Ok(LibraryInspection {
        path: base.to_string_lossy().to_string(),
        name,
        has_db,
        empty,
    })
}

pub fn open_existing(base: &Path) -> AppResult<Library> {
    let base = ensure_absolute(&expand_tilde(&base.to_string_lossy()))?;
    let db_path = library_db_path(&base);
    if !db_path.exists() {
        return Err(AppError::LibraryNotFound(
            base.to_string_lossy().to_string(),
        ));
    }
    let name = name_for_base(&base)?;
    let db = Db::open(&db_path)?;
    Ok(Library { base, name, db })
}

pub fn create_new(base: &Path) -> AppResult<Library> {
    let base = ensure_absolute(&expand_tilde(&base.to_string_lossy()))?;
    let db_path = library_db_path(&base);
    if db_path.exists() {
        return Err(AppError::LibraryExists(base.to_string_lossy().to_string()));
    }
    let name = name_for_base(&base)?;
    std::fs::create_dir_all(&base)?;
    let db = Db::open(&db_path)?;
    Ok(Library { base, name, db })
}

pub async fn activate(library: &Library) -> AppResult<()> {
    let file = active_library_file();
    crate::paths::write_atomic(&file, library.base.to_string_lossy().as_bytes())?;
    library
        .db
        .set_setting("library_root", &library.base.to_string_lossy())
        .await?;
    Ok(())
}

pub fn clear_active() -> AppResult<()> {
    let file = active_library_file();
    if file.exists() {
        std::fs::remove_file(file)?;
    }
    Ok(())
}

pub fn read_active() -> Option<PathBuf> {
    let file = active_library_file();
    let text = std::fs::read_to_string(file).ok()?;
    let base = PathBuf::from(text.trim());
    if base.is_dir() && library_db_path(&base).exists() {
        Some(base)
    } else {
        None
    }
}
