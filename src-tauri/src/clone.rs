use crate::archive::{create_snapshot, SnapshotOptions};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::github::GithubClient;
use crate::models::*;
use crate::paths::{ensure_absolute, expand_tilde, home_dir};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

fn is_forbidden_target(path: &Path) -> bool {
    path == Path::new("/") || path == home_dir() || path.parent().is_none()
}

#[allow(clippy::too_many_arguments)]
pub async fn clone_repo(
    db: &Db,
    github: &GithubClient,
    repo: &Repo,
    settings: &Settings,
    token: Option<&str>,
    input: &CloneInput,
    operation_id: &str,
    cancel: Arc<AtomicBool>,
    progress: UnboundedSender<SyncProgress>,
) -> AppResult<SyncSummary> {
    if input.base_dir.trim().is_empty() {
        return Err(AppError::Path(
            "selecciona un directorio base para clonar".into(),
        ));
    }
    let base = ensure_absolute(&expand_tilde(&input.base_dir))?;
    if is_forbidden_target(&base) {
        return Err(AppError::Path(
            "no se puede clonar en / ni en el home del usuario".into(),
        ));
    }
    std::fs::create_dir_all(&base)?;
    let target = if input.create_subfolder {
        base.join(&repo.owner).join(&repo.name)
    } else {
        base.clone()
    };
    if is_forbidden_target(&target) {
        return Err(AppError::Path("destino de clonación no permitido".into()));
    }

    let now = chrono::Utc::now().to_rfc3339();
    let mut results = Vec::new();
    let mut updated = 0usize;

    match input.source.as_str() {
        "local" => {
            let source = repo
                .local_path
                .as_deref()
                .map(PathBuf::from)
                .ok_or(AppError::NotDownloaded)?;
            if !source.exists() {
                return Err(AppError::NotDownloaded);
            }
            if target == source {
                results.push(SyncResult {
                    repo_id: repo.id.clone(),
                    repo_name: repo.name.clone(),
                    state: STATE_UP_TO_DATE.to_string(),
                    message: "El repositorio ya está en esa ruta".to_string(),
                    updated: false,
                });
            } else {
                if target.starts_with(&source) {
                    return Err(AppError::Path(
                        "el destino no puede estar dentro de la instantánea de origen".into(),
                    ));
                }
                prepare_target(&target, repo)?;
                copy_snapshot(&source, &target)?;
                let legacy_zip = target.join("repo.zip");
                let canonical_zip = target.join(format!("{}.zip", repo.name));
                if legacy_zip.exists() && !canonical_zip.exists() {
                    std::fs::rename(&legacy_zip, &canonical_zip)?;
                }
                let mut metadata = read_metadata(&target)?;
                metadata.archive.file = format!("{}.zip", repo.name);
                let json = serde_json::to_vec_pretty(&metadata)?;
                crate::paths::write_atomic(&target.join("metadata.json"), &json)?;
                db.set_local_snapshot(
                    &repo.id,
                    &target.to_string_lossy(),
                    &metadata.readme.source_path,
                    STATE_UP_TO_DATE,
                    &metadata.commit_sha,
                    &metadata.archive.sha256,
                    metadata.archive.size as i64,
                    &now,
                    &now,
                )
                .await?;
                db.set_remote_updated_at(&repo.id, metadata.commit_date.as_deref())
                    .await?;
                updated = 1;
                results.push(SyncResult {
                    repo_id: repo.id.clone(),
                    repo_name: repo.name.clone(),
                    state: STATE_UP_TO_DATE.to_string(),
                    message: format!("Instantánea copiada a {}", target.display()),
                    updated: true,
                });
            }
        }
        _ => {
            let clone_settings = Settings {
                library_root: base.to_string_lossy().to_string(),
                ..settings.clone()
            };
            let snapshot = create_snapshot(
                github,
                SnapshotOptions {
                    repo,
                    settings: &clone_settings,
                    token,
                    target_sha: None,
                    operation_id,
                    create_subfolder: input.create_subfolder,
                    commit_date: None,
                    cancel: cancel.clone(),
                    progress,
                },
            )
            .await?;
            let metadata = &snapshot.metadata;
            db.set_local_snapshot(
                &repo.id,
                &snapshot.local_path.to_string_lossy(),
                &metadata.readme.source_path,
                STATE_UP_TO_DATE,
                &metadata.commit_sha,
                &metadata.archive.sha256,
                metadata.archive.size as i64,
                &now,
                &now,
            )
            .await?;
            db.set_remote_updated_at(&repo.id, metadata.commit_date.as_deref())
                .await?;
            updated = 1;
            results.push(SyncResult {
                repo_id: repo.id.clone(),
                repo_name: repo.name.clone(),
                state: STATE_UP_TO_DATE.to_string(),
                message: format!("Repositorio clonado en {}", snapshot.local_path.display()),
                updated: true,
            });
        }
    }

    if cancel.load(Ordering::SeqCst) {
        return Err(AppError::Cancelled);
    }

    Ok(SyncSummary {
        operation_id: operation_id.to_string(),
        total: 1,
        updated,
        up_to_date: if updated == 0 { 1 } else { 0 },
        failed: 0,
        cancelled: false,
        results,
    })
}

fn read_metadata(target: &Path) -> AppResult<MetadataFile> {
    let text = std::fs::read_to_string(target.join("metadata.json"))?;
    let metadata: MetadataFile = serde_json::from_str(&text)?;
    Ok(metadata)
}

fn prepare_target(target: &Path, repo: &Repo) -> AppResult<()> {
    if !target.exists() {
        return Ok(());
    }
    if target.is_dir() {
        let metadata_path = target.join("metadata.json");
        if metadata_path.exists() {
            let metadata = read_metadata(target)?;
            if metadata.url != repo.url {
                return Err(AppError::TargetExists(target.display().to_string()));
            }
            std::fs::remove_dir_all(target)?;
            return Ok(());
        }
        if std::fs::read_dir(target)?.next().is_some() {
            return Err(AppError::TargetExists(target.display().to_string()));
        }
    } else {
        return Err(AppError::TargetExists(target.display().to_string()));
    }
    Ok(())
}

fn copy_snapshot(source: &Path, target: &Path) -> AppResult<()> {
    std::fs::create_dir_all(target)?;
    let mut stack = vec![(source.to_path_buf(), target.to_path_buf())];
    while let Some((from, to)) = stack.pop() {
        for entry in std::fs::read_dir(&from)? {
            let entry = entry?;
            let name = entry.file_name();
            if name == ".tmp" || name == ".git" {
                continue;
            }
            let from_path = entry.path();
            let to_path = to.join(&name);
            let meta = std::fs::symlink_metadata(&from_path)?;
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                std::fs::create_dir_all(&to_path)?;
                stack.push((from_path, to_path));
            } else if meta.is_file() {
                std::fs::copy(&from_path, &to_path)?;
            }
        }
    }
    Ok(())
}
