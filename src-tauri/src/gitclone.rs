use crate::error::{AppError, AppResult};
use crate::models::*;
use crate::paths::{ensure_absolute, expand_tilde, home_dir, normalize_relative};
use std::path::{Path, PathBuf};
use std::process::Stdio;
use tokio::sync::mpsc::UnboundedSender;
use zip::ZipArchive;

fn forbidden(path: &Path) -> bool {
    path == Path::new("/") || path == home_dir() || path.parent().is_none()
}

fn send(tx: &UnboundedSender<SyncProgress>, op: &str, repo: &Repo, message: &str) {
    let _ = tx.send(SyncProgress {
        operation_id: op.to_string(),
        repo_id: repo.id.clone(),
        repo_name: repo.name.clone(),
        phase: "clone".to_string(),
        current: 0,
        total: None,
        percent: None,
        estimated: false,
        message: message.to_string(),
    });
}

#[allow(clippy::too_many_arguments)]
pub async fn git_clone(
    repo: &Repo,
    input: &CloneInput,
    token: Option<&str>,
    operation_id: &str,
    progress: UnboundedSender<SyncProgress>,
) -> AppResult<GitCloneResult> {
    if input.base_dir.trim().is_empty() {
        return Err(AppError::Path(
            "selecciona un directorio base para clonar".into(),
        ));
    }
    let base = ensure_absolute(&expand_tilde(&input.base_dir))?;
    if forbidden(&base) {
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
    if forbidden(&target) {
        return Err(AppError::Path("destino de clonación no permitido".into()));
    }
    if target.exists() {
        if target.is_dir() && std::fs::read_dir(&target)?.next().is_none() {
            std::fs::remove_dir(&target)?;
        } else {
            return Err(AppError::TargetExists(target.display().to_string()));
        }
    }

    let parent = target.parent().unwrap_or(&base);
    std::fs::create_dir_all(parent)?;
    let temp = tempfile::Builder::new()
        .prefix(".akg-git-")
        .tempdir_in(parent)?;
    let temp_clone = temp.path().join("clone");

    let (source_path, source_label) = if input.source == "local" {
        let local = repo
            .local_path
            .as_deref()
            .map(PathBuf::from)
            .ok_or(AppError::NotDownloaded)?;
        if !local.exists() {
            return Err(AppError::NotDownloaded);
        }
        if local.join(".git").exists() {
            (local, "biblioteca local (Git)".to_string())
        } else {
            send(
                &progress,
                operation_id,
                repo,
                "Preparando repositorio Git desde la instantánea local...",
            );
            let zip_path = find_repo_zip(&local, &repo.name).ok_or(AppError::NotDownloaded)?;
            let temp_src = tempfile::Builder::new()
                .prefix(".akg-src-")
                .tempdir_in(parent)?;
            extract_zip_all(&zip_path, temp_src.path())?;
            init_local_git(temp_src.path(), &repo.name).await?;
            (temp_src.keep(), "biblioteca local (snapshot)".to_string())
        }
    } else {
        (
            PathBuf::from(format!("{}.git", repo.url.trim_end_matches(".git"))),
            "repositorio de origen (GitHub)".to_string(),
        )
    };

    send(
        &progress,
        operation_id,
        repo,
        &format!("Ejecutando git clone desde {source_label}..."),
    );

    let mut command = tokio::process::Command::new("git");
    command
        .arg("clone")
        .arg("--progress")
        .arg(&source_path)
        .arg(&temp_clone)
        .stdout(Stdio::null())
        .stderr(Stdio::piped());
    if input.source != "local" {
        if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
            command
                .env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                .env(
                    "GIT_CONFIG_VALUE_0",
                    format!("Authorization: Bearer {token}"),
                );
        }
    }
    let output = command
        .output()
        .await
        .map_err(|e| AppError::Io(format!("no se pudo ejecutar git clone: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let tail: String = stderr
            .chars()
            .rev()
            .take(1200)
            .collect::<String>()
            .chars()
            .rev()
            .collect();
        return Err(AppError::Internal(format!(
            "git clone falló: {}",
            tail.trim()
        )));
    }

    if target.exists() {
        std::fs::remove_dir_all(&target)?;
    }
    std::fs::rename(&temp_clone, &target)?;
    send(
        &progress,
        operation_id,
        repo,
        &format!("Clonación completada en {}", target.display()),
    );
    Ok(GitCloneResult {
        path: target.to_string_lossy().to_string(),
        source: source_label,
        message: format!("Repositorio clonado en {}", target.display()),
    })
}

fn find_repo_zip(local: &Path, repo_name: &str) -> Option<PathBuf> {
    let direct = local.join(format!("{repo_name}.zip"));
    if direct.exists() {
        return Some(direct);
    }
    let legacy = local.join("repo.zip");
    if legacy.exists() {
        return Some(legacy);
    }
    let metadata_path = local.join("metadata.json");
    if let Ok(text) = std::fs::read_to_string(&metadata_path) {
        if let Ok(metadata) = serde_json::from_str::<MetadataFile>(&text) {
            let candidate = local.join(metadata.archive.file);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

fn extract_zip_all(zip_path: &Path, dest: &Path) -> AppResult<()> {
    let file = std::fs::File::open(zip_path)?;
    let mut archive = ZipArchive::new(file)?;
    let prefix = detect_prefix(&mut archive)?;
    let mut total: u64 = 0;
    for i in 0..archive.len() {
        let mut entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        let name = entry.name().to_string();
        let Some(relative) = name.strip_prefix(&prefix) else {
            continue;
        };
        let Some(relative) = normalize_relative(relative) else {
            return Err(AppError::Zip(format!("ruta insegura en ZIP: {name}")));
        };
        if let Some(mode) = entry.unix_mode() {
            if mode & 0o170000 == 0o120000 {
                continue;
            }
        }
        total = total.saturating_add(entry.size());
        if total > 4 * 1024 * 1024 * 1024 {
            return Err(AppError::Zip("ZIP demasiado grande para clonar".into()));
        }
        let out = dest.join(&relative);
        if let Some(parent) = out.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let mut file = std::fs::File::create(&out)?;
        std::io::copy(&mut entry, &mut file)?;
    }
    Ok(())
}

fn detect_prefix(archive: &mut ZipArchive<std::fs::File>) -> AppResult<String> {
    let mut firsts = std::collections::HashSet::new();
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        if let Some(first) = entry.name().split('/').next() {
            if !first.is_empty() {
                firsts.insert(first.to_string());
            }
        }
    }
    if firsts.len() == 1 {
        let candidate = firsts.into_iter().next().unwrap();
        Ok(format!("{candidate}/"))
    } else {
        Ok(String::new())
    }
}

async fn init_local_git(dir: &Path, repo_name: &str) -> AppResult<()> {
    let run = |args: &[&str]| {
        let mut cmd = tokio::process::Command::new("git");
        cmd.current_dir(dir)
            .args(args)
            .stdout(Stdio::null())
            .stderr(Stdio::piped());
        cmd
    };
    let status = run(&["init", "-b", "main"])
        .status()
        .await
        .map_err(|e| AppError::Io(format!("no se pudo ejecutar git init: {e}")))?;
    if !status.success() {
        return Err(AppError::Internal("git init falló".into()));
    }
    let status = run(&["add", "-A"])
        .status()
        .await
        .map_err(|e| AppError::Io(format!("no se pudo ejecutar git add: {e}")))?;
    if !status.success() {
        return Err(AppError::Internal("git add falló".into()));
    }
    let status = run(&[
        "-c",
        "user.name=AKG Repositeca",
        "-c",
        "user.email=repositeca@localhost",
        "commit",
        "-m",
        &format!("Snapshot local de {repo_name}"),
    ])
    .status()
    .await
    .map_err(|e| AppError::Io(format!("no se pudo ejecutar git commit: {e}")))?;
    if !status.success() {
        return Err(AppError::Internal("git commit falló".into()));
    }
    Ok(())
}
