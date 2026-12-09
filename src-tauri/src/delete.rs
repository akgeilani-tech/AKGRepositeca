use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::models::{DeleteResult, MetadataFile, Repo};
use crate::paths::{assert_not_symlink, expand_tilde, repo_dir};
use std::path::{Path, PathBuf};

pub async fn delete_repo(
    db: &Db,
    repo: &Repo,
    delete_from_disk: bool,
    library_root: &Path,
) -> AppResult<DeleteResult> {
    let root = expand_tilde(&library_root.to_string_lossy());
    let path = repo
        .local_path
        .as_deref()
        .map(PathBuf::from)
        .unwrap_or(repo_dir(&root, &repo.owner, &repo.name)?);

    let mut deleted_from_disk = false;
    if delete_from_disk && path.exists() {
        let home = crate::paths::home_dir();
        if path == root || path == home || path == Path::new("/") || path.parent().is_none() {
            return Err(AppError::Path(
                "la ruta no es un directorio de repositorio válido para borrar".into(),
            ));
        }
        assert_not_symlink(&path)?;
        let metadata_path = path.join("metadata.json");
        if !metadata_path.exists() {
            return Err(AppError::Path(format!(
                "no se encontró metadata.json en {}; no se borra",
                path.display()
            )));
        }
        let text = std::fs::read_to_string(&metadata_path)?;
        let metadata: MetadataFile = serde_json::from_str(&text)
            .map_err(|_| AppError::Path("metadata.json inválido; no se borra".into()))?;
        if metadata.repo_id != repo.id || metadata.url != repo.url {
            return Err(AppError::Path(
                "metadata.json no coincide con el repositorio; no se borra".into(),
            ));
        }
        std::fs::remove_dir_all(&path)?;
        deleted_from_disk = true;
    }

    db.delete_repo(&repo.id).await?;
    Ok(DeleteResult {
        deleted_from_library: true,
        deleted_from_disk,
        local_path: if path.exists() {
            Some(path.to_string_lossy().to_string())
        } else {
            None
        },
    })
}
