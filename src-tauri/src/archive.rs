use crate::error::{AppError, AppResult};
use crate::github::GithubClient;
use crate::models::*;
use crate::paths::{expand_tilde, normalize_relative, repo_dir};
use crate::readme;
use sha2::{Digest, Sha256};
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;
use zip::ZipArchive;

const MAX_ENTRIES: usize = 100_000;

pub struct SnapshotResult {
    pub metadata: MetadataFile,
    pub local_path: PathBuf,
}

pub struct SnapshotOptions<'a> {
    pub repo: &'a Repo,
    pub settings: &'a Settings,
    pub token: Option<&'a str>,
    pub target_sha: Option<&'a str>,
    pub operation_id: &'a str,
    pub create_subfolder: bool,
    pub commit_date: Option<String>,
    pub cancel: Arc<AtomicBool>,
    pub progress: UnboundedSender<SyncProgress>,
}

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn send_progress(
    tx: &UnboundedSender<SyncProgress>,
    operation_id: &str,
    repo: &Repo,
    phase: &str,
    current: u64,
    total: Option<u64>,
    message: &str,
) {
    send_progress_ex(
        tx,
        operation_id,
        repo,
        phase,
        current,
        total,
        false,
        message,
    );
}

#[allow(clippy::too_many_arguments)]
fn send_progress_ex(
    tx: &UnboundedSender<SyncProgress>,
    operation_id: &str,
    repo: &Repo,
    phase: &str,
    current: u64,
    total: Option<u64>,
    estimated: bool,
    message: &str,
) {
    let percent = total
        .filter(|t| *t > 0)
        .map(|t| (current as f64 / t as f64) * 100.0);
    let _ = tx.send(SyncProgress {
        operation_id: operation_id.to_string(),
        repo_id: repo.id.clone(),
        repo_name: repo.name.clone(),
        phase: phase.to_string(),
        current,
        total,
        percent,
        estimated,
        message: message.to_string(),
    });
}

pub async fn create_snapshot(
    github: &GithubClient,
    options: SnapshotOptions<'_>,
) -> AppResult<SnapshotResult> {
    let repo = options.repo;
    let settings = options.settings;
    let library_root = expand_tilde(&settings.library_root);
    let target = if options.create_subfolder {
        repo_dir(&library_root, &repo.owner, &repo.name)?
    } else {
        library_root.clone()
    };
    if target == Path::new("/") || target == crate::paths::home_dir() {
        return Err(AppError::Path(
            "no se puede clonar directamente en / ni en el home del usuario".into(),
        ));
    }
    let tmp_base = if options.create_subfolder {
        library_root.join(".tmp")
    } else {
        target.parent().unwrap_or(&library_root).join(".tmp")
    };
    std::fs::create_dir_all(&tmp_base)?;

    if target.exists() {
        let metadata_path = target.join("metadata.json");
        if metadata_path.exists() {
            let text = std::fs::read_to_string(&metadata_path)?;
            let existing: MetadataFile = serde_json::from_str(&text)
                .map_err(|_| AppError::TargetExists(target.display().to_string()))?;
            if existing.url != repo.url {
                return Err(AppError::TargetExists(target.display().to_string()));
            }
        } else {
            let empty = std::fs::read_dir(&target)?.next().is_none();
            if !empty {
                return Err(AppError::TargetExists(target.display().to_string()));
            }
        }
    }

    let temp = tempfile::Builder::new()
        .prefix("akg-repo-")
        .tempdir_in(&tmp_base)?;
    let temp_path = temp.path().to_path_buf();
    let zip_name = format!("{}.zip", repo.name);
    let zip_part = temp_path.join(format!("{zip_name}.part"));
    let zip_final = temp_path.join(&zip_name);

    let branch = repo
        .default_branch
        .clone()
        .unwrap_or_else(|| "main".to_string());
    let mut commit_date = options.commit_date.clone();
    let commit_sha = match options.target_sha {
        Some(sha) if !sha.is_empty() => sha.to_string(),
        _ => {
            send_progress(
                &options.progress,
                options.operation_id,
                repo,
                "check",
                0,
                None,
                "Consultando el commit remoto...",
            );
            let info = if github.use_git() {
                match github
                    .remote_head(&repo.owner, &repo.name, &branch, options.token)
                    .await
                {
                    Ok(info) => info,
                    Err(err) => {
                        tracing::warn!(
                            "git ls-remote falló para {}; se usa la API: {err}",
                            repo.name
                        );
                        github
                            .fetch_commit_info(&repo.owner, &repo.name, &branch, options.token)
                            .await?
                    }
                }
            } else {
                github
                    .fetch_commit_info(&repo.owner, &repo.name, &branch, options.token)
                    .await?
            };
            commit_date = commit_date.or(info.date);
            info.sha
        }
    };

    let mut estimated_total: Option<u64> = repo
        .archive_size
        .and_then(|size| u64::try_from(size).ok())
        .filter(|size| *size > 0);
    if estimated_total.is_none() {
        if let Ok(size_kb) = github
            .fetch_repo_size(&repo.owner, &repo.name, options.token)
            .await
        {
            let bytes = size_kb.saturating_mul(1024);
            if bytes > 0 {
                estimated_total = Some(bytes);
            }
        }
    }

    send_progress(
        &options.progress,
        options.operation_id,
        repo,
        "download",
        0,
        None,
        "Conectando con GitHub...",
    );
    let tx_progress = options.progress.clone();
    let op_id = options.operation_id.to_string();
    let repo_clone = repo.clone();
    github
        .download_zip(
            &repo.owner,
            &repo.name,
            &commit_sha,
            options.token,
            &zip_part,
            &options.cancel,
            |written, total| {
                let exact_total = total.filter(|size| *size > 0);
                let display_total = exact_total.or(estimated_total);
                let estimated = exact_total.is_none() && display_total.is_some();
                send_progress_ex(
                    &tx_progress,
                    &op_id,
                    &repo_clone,
                    "download",
                    written,
                    display_total,
                    estimated,
                    "Descargando instantánea...",
                );
            },
        )
        .await?;
    if options.cancel.load(Ordering::SeqCst) {
        return Err(AppError::Cancelled);
    }
    std::fs::rename(&zip_part, &zip_final)?;

    send_progress(
        &options.progress,
        options.operation_id,
        repo,
        "extract",
        0,
        None,
        "Validando y extrayendo ZIP...",
    );
    let archive_sha = sha256_file(&zip_final)?;
    let archive_size = std::fs::metadata(&zip_final)?.len();

    let file = std::fs::File::open(&zip_final)?;
    let mut archive = ZipArchive::new(file)?;
    if archive.len() > MAX_ENTRIES {
        return Err(AppError::Zip(format!(
            "el ZIP contiene demasiadas entradas ({})",
            archive.len()
        )));
    }
    let mut names = Vec::with_capacity(archive.len());
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        let name = entry.name().to_string();
        if let Some(mode) = entry.unix_mode() {
            if mode & 0o170000 == 0o120000 {
                tracing::warn!("se omite enlace simbólico en el ZIP: {name}");
                continue;
            }
        }
        if !entry.is_dir() && normalize_relative(name.trim_end_matches('/')).is_none() {
            return Err(AppError::Zip(format!("ruta insegura en ZIP: {name}")));
        }
        names.push(name);
    }
    let prefix = detect_prefix(&names);

    let readme_path = find_readme_entry(&mut archive, &prefix, repo.readme_source_path.as_deref())?;
    let (readme_text, readme_source_path) = read_readme(&mut archive, &prefix, &readme_path)?;
    let readme_sha = sha256_bytes(readme_text.as_bytes());
    std::fs::write(temp_path.join("README.md"), readme_text.as_bytes())?;

    let assets = readme::extract_assets(
        &readme_text,
        &readme_source_path,
        &mut archive,
        &prefix,
        &temp_path,
    )?;
    drop(archive);

    let now = now_iso();
    let metadata = MetadataFile {
        schema_version: SCHEMA_VERSION,
        app_version: APP_VERSION.to_string(),
        repo_id: repo.id.clone(),
        name: repo.name.clone(),
        owner: repo.owner.clone(),
        url: repo.url.clone(),
        description: repo.description.clone(),
        language: repo.language.clone(),
        stars: repo.stars,
        default_branch: branch,
        commit_sha: commit_sha.clone(),
        commit_date,
        readme: ReadmeMeta {
            file: "README.md".to_string(),
            source_path: readme_source_path,
            sha256: readme_sha,
        },
        archive: ArchiveMeta {
            file: zip_name.clone(),
            sha256: archive_sha.clone(),
            size: archive_size,
        },
        assets,
        tags: repo.tags.clone(),
        favorite: repo.favorite,
        downloaded_at: now.clone(),
        checked_at: now,
    };
    let metadata_json = serde_json::to_vec_pretty(&metadata)?;
    crate::paths::write_atomic(&temp_path.join("metadata.json"), &metadata_json)?;

    send_progress(
        &options.progress,
        options.operation_id,
        repo,
        "replace",
        0,
        None,
        "Instalando instantánea...",
    );

    let persisted = temp.keep();
    if target.exists() {
        let old = target.with_file_name(format!(".{}.old-{}", repo.name, uuid::Uuid::new_v4()));
        std::fs::rename(&target, &old)?;
        if let Err(e) = std::fs::rename(&persisted, &target) {
            let _ = std::fs::rename(&old, &target);
            return Err(e.into());
        }
        let _ = std::fs::remove_dir_all(&old);
    } else {
        if let Some(parent) = target.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::rename(&persisted, &target)?;
    }

    Ok(SnapshotResult {
        metadata,
        local_path: target,
    })
}

pub fn sha256_file(path: &Path) -> AppResult<String> {
    let mut file = std::fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex::encode(hasher.finalize()))
}

pub fn sha256_bytes(bytes: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

fn detect_prefix(names: &[String]) -> String {
    let mut firsts = std::collections::HashSet::new();
    for name in names {
        if let Some(first) = name.split('/').next() {
            if !first.is_empty() {
                firsts.insert(first.to_string());
            }
        }
    }
    if firsts.len() == 1 {
        let candidate = firsts.into_iter().next().unwrap();
        if names
            .iter()
            .all(|n| n.starts_with(&format!("{candidate}/")))
        {
            return format!("{candidate}/");
        }
    }
    String::new()
}

fn find_readme_entry(
    archive: &mut ZipArchive<std::fs::File>,
    prefix: &str,
    preferred: Option<&str>,
) -> AppResult<String> {
    if let Some(preferred) = preferred {
        let candidate = format!("{prefix}{preferred}");
        if let Ok(entry) = archive.by_name(&candidate) {
            let is_symlink = entry
                .unix_mode()
                .map(|mode| mode & 0o170000 == 0o120000)
                .unwrap_or(false);
            if !is_symlink {
                return Ok(preferred.to_string());
            }
        }
    }
    let mut any: Option<String> = None;
    for i in 0..archive.len() {
        let entry = archive.by_index(i)?;
        if entry.is_dir() {
            continue;
        }
        if let Some(mode) = entry.unix_mode() {
            if mode & 0o170000 == 0o120000 {
                continue;
            }
        }
        let name = entry.name();
        let Some(relative) = name.strip_prefix(prefix) else {
            continue;
        };
        let lower = relative.to_ascii_lowercase();
        if lower == "readme.md" {
            return Ok(relative.to_string());
        }
        if lower.ends_with("/readme.md") && any.is_none() {
            any = Some(relative.to_string());
        }
    }
    any.ok_or_else(|| AppError::Zip("el repositorio no contiene README.md".into()))
}

fn read_readme(
    archive: &mut ZipArchive<std::fs::File>,
    prefix: &str,
    readme_path: &str,
) -> AppResult<(String, String)> {
    let entry_name = format!("{prefix}{readme_path}");
    let mut entry = archive.by_name(&entry_name)?;
    if entry.size() > readme::MAX_README_BYTES {
        return Err(AppError::Zip(format!(
            "README demasiado grande: {} bytes",
            entry.size()
        )));
    }
    let mut bytes = Vec::with_capacity(entry.size() as usize);
    entry.read_to_end(&mut bytes)?;
    let text = String::from_utf8_lossy(&bytes).to_string();
    Ok((text, readme_path.to_string()))
}
