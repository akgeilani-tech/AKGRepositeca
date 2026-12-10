use crate::archive::{create_snapshot, SnapshotOptions};
use crate::db::Db;
use crate::error::{AppError, AppResult};
use crate::github::GithubClient;
use crate::models::*;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use tokio::sync::mpsc::UnboundedSender;

fn now_iso() -> String {
    chrono::Utc::now().to_rfc3339()
}

fn send(
    tx: &UnboundedSender<SyncProgress>,
    operation_id: &str,
    repo: &Repo,
    phase: &str,
    message: &str,
) {
    let _ = tx.send(SyncProgress {
        operation_id: operation_id.to_string(),
        repo_id: repo.id.clone(),
        repo_name: repo.name.clone(),
        phase: phase.to_string(),
        current: 0,
        total: None,
        percent: None,
        estimated: false,
        message: message.to_string(),
    });
}

async fn resolve_remote(
    github: &GithubClient,
    repo: &Repo,
    branch: &str,
    token: Option<&str>,
) -> AppResult<crate::github::CommitInfo> {
    if github.use_git() {
        match github
            .remote_head(&repo.owner, &repo.name, branch, token)
            .await
        {
            Ok(info) => return Ok(info),
            Err(err) => {
                tracing::warn!(
                    "git ls-remote falló para {}; se usa la API: {err}",
                    repo.name
                );
            }
        }
    }
    github
        .fetch_commit_info(&repo.owner, &repo.name, branch, token)
        .await
}

async fn resolve_date(
    github: &GithubClient,
    repo: &Repo,
    branch: &str,
    token: Option<&str>,
    info: &crate::github::CommitInfo,
) -> Option<String> {
    if info.date.is_some() {
        return info.date.clone();
    }
    if !github.use_git() {
        return None;
    }
    github
        .fetch_commit_info(&repo.owner, &repo.name, branch, token)
        .await
        .ok()
        .and_then(|detail| detail.date)
}

pub async fn check_updates(
    db: &Db,
    github: &GithubClient,
    repos: &[Repo],
    token: Option<&str>,
    operation_id: &str,
    progress: &UnboundedSender<SyncProgress>,
) -> AppResult<CheckSummary> {
    let mut summary = CheckSummary {
        total: repos.len(),
        updates: 0,
        up_to_date: 0,
        not_downloaded: 0,
        errors: 0,
        results: Vec::new(),
    };

    for repo in repos {
        let branch = repo
            .default_branch
            .clone()
            .unwrap_or_else(|| "main".to_string());
        let local_ok = repo
            .local_path
            .as_deref()
            .map(|p| std::path::Path::new(p).join("README.md").exists())
            .unwrap_or(false);
        if !local_ok {
            summary.not_downloaded += 1;
            let _ = db
                .update_sync_state(
                    &repo.id,
                    STATE_NOT_DOWNLOADED,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                    None,
                )
                .await;
            summary.results.push(SyncResult {
                repo_id: repo.id.clone(),
                repo_name: repo.name.clone(),
                state: STATE_NOT_DOWNLOADED.to_string(),
                message: "Sin instantánea local".to_string(),
                updated: false,
            });
            continue;
        }

        send(
            progress,
            operation_id,
            repo,
            "check",
            &format!("Comprobando {}...", repo.name),
        );
        match resolve_remote(github, repo, &branch, token).await {
            Ok(remote) => {
                let up_to_date = repo.local_commit_sha.as_deref() == Some(remote.sha.as_str());
                let state = if up_to_date {
                    summary.up_to_date += 1;
                    STATE_UP_TO_DATE
                } else {
                    summary.updates += 1;
                    STATE_UPDATE_AVAILABLE
                };
                let _ = db
                    .update_sync_state(
                        &repo.id,
                        state,
                        Some(&remote.sha),
                        None,
                        None,
                        None,
                        Some(&now_iso()),
                        None,
                        None,
                    )
                    .await;
                if up_to_date {
                    if let Some(date) = remote.date.as_deref() {
                        let _ = db.set_remote_updated_at(&repo.id, Some(date)).await;
                    }
                } else {
                    let date = resolve_date(github, repo, &branch, token, &remote).await;
                    if let Some(date) = date.as_deref() {
                        let _ = db.set_remote_updated_at(&repo.id, Some(date)).await;
                    }
                }
                summary.results.push(SyncResult {
                    repo_id: repo.id.clone(),
                    repo_name: repo.name.clone(),
                    state: state.to_string(),
                    message: if up_to_date {
                        "Al día".to_string()
                    } else {
                        "Actualización disponible".to_string()
                    },
                    updated: false,
                });
            }
            Err(err) => {
                summary.errors += 1;
                let state = match &err {
                    AppError::Network(_) => STATE_UNKNOWN_OFFLINE,
                    _ => STATE_ERROR,
                };
                let message = err.to_string();
                let _ = db
                    .update_sync_state(
                        &repo.id,
                        state,
                        None,
                        None,
                        None,
                        None,
                        Some(&now_iso()),
                        None,
                        Some(&message),
                    )
                    .await;
                summary.results.push(SyncResult {
                    repo_id: repo.id.clone(),
                    repo_name: repo.name.clone(),
                    state: state.to_string(),
                    message,
                    updated: false,
                });
            }
        }
    }

    Ok(summary)
}

#[allow(clippy::too_many_arguments)]
pub async fn sync_repos(
    db: &Db,
    github: &GithubClient,
    repos: &[Repo],
    settings: &Settings,
    token: Option<&str>,
    operation_id: &str,
    cancel: Arc<AtomicBool>,
    progress: UnboundedSender<SyncProgress>,
) -> AppResult<SyncSummary> {
    let mut summary = SyncSummary {
        operation_id: operation_id.to_string(),
        total: repos.len(),
        updated: 0,
        up_to_date: 0,
        failed: 0,
        cancelled: false,
        results: Vec::new(),
    };

    for repo in repos {
        if cancel.load(Ordering::SeqCst) {
            summary.cancelled = true;
            break;
        }
        send(
            &progress,
            operation_id,
            repo,
            "start",
            &format!("Procesando {}...", repo.name),
        );

        let local_exists = repo
            .local_path
            .as_deref()
            .map(|p| std::path::Path::new(p).exists())
            .unwrap_or(false);

        let mut target_sha: Option<String> = None;
        let mut target_date: Option<String> = repo.remote_updated_at.clone();
        if local_exists {
            if repo.sync_state == STATE_UPDATE_AVAILABLE {
                target_sha = repo.remote_commit_sha.clone();
                target_date = repo.remote_updated_at.clone();
            }
            if target_sha.is_none() {
                let branch = repo
                    .default_branch
                    .clone()
                    .unwrap_or_else(|| "main".to_string());
                match resolve_remote(github, repo, &branch, token).await {
                    Ok(remote) => {
                        if repo.local_commit_sha.as_deref() == Some(remote.sha.as_str()) {
                            summary.up_to_date += 1;
                            let _ = db
                                .update_sync_state(
                                    &repo.id,
                                    STATE_UP_TO_DATE,
                                    Some(&remote.sha),
                                    None,
                                    None,
                                    None,
                                    Some(&now_iso()),
                                    None,
                                    None,
                                )
                                .await;
                            if let Some(date) = remote.date.as_deref() {
                                let _ = db.set_remote_updated_at(&repo.id, Some(date)).await;
                            }
                            summary.results.push(SyncResult {
                                repo_id: repo.id.clone(),
                                repo_name: repo.name.clone(),
                                state: STATE_UP_TO_DATE.to_string(),
                                message: "Al día".to_string(),
                                updated: false,
                            });
                            continue;
                        }
                        let date = resolve_date(github, repo, &branch, token, &remote).await;
                        target_sha = Some(remote.sha);
                        target_date = date.or_else(|| repo.remote_updated_at.clone());
                    }
                    Err(err) => {
                        summary.failed += 1;
                        let state = match &err {
                            AppError::Network(_) => STATE_UNKNOWN_OFFLINE,
                            _ => STATE_ERROR,
                        };
                        let message = err.to_string();
                        let _ = db
                            .update_sync_state(
                                &repo.id,
                                state,
                                None,
                                None,
                                None,
                                None,
                                Some(&now_iso()),
                                None,
                                Some(&message),
                            )
                            .await;
                        summary.results.push(SyncResult {
                            repo_id: repo.id.clone(),
                            repo_name: repo.name.clone(),
                            state: state.to_string(),
                            message,
                            updated: false,
                        });
                        continue;
                    }
                }
            }
        }

        let options = SnapshotOptions {
            repo,
            settings,
            token,
            target_sha: target_sha.as_deref(),
            operation_id,
            create_subfolder: true,
            commit_date: target_date,
            cancel: cancel.clone(),
            progress: progress.clone(),
        };

        match create_snapshot(github, options).await {
            Ok(snapshot) => {
                let now = now_iso();
                let metadata = &snapshot.metadata;
                let _ = db
                    .set_local_snapshot(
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
                    .await;
                if let Some(date) = metadata.commit_date.as_deref() {
                    let _ = db.set_remote_updated_at(&repo.id, Some(date)).await;
                }
                summary.updated += 1;
                summary.results.push(SyncResult {
                    repo_id: repo.id.clone(),
                    repo_name: repo.name.clone(),
                    state: STATE_UP_TO_DATE.to_string(),
                    message: format!(
                        "Instantánea actualizada en {}",
                        snapshot.local_path.display()
                    ),
                    updated: true,
                });
            }
            Err(AppError::Cancelled) => {
                summary.cancelled = true;
                break;
            }
            Err(err) => {
                summary.failed += 1;
                let message = err.to_string();
                let _ = db
                    .update_sync_state(
                        &repo.id,
                        STATE_ERROR,
                        None,
                        None,
                        None,
                        None,
                        Some(&now_iso()),
                        None,
                        Some(&message),
                    )
                    .await;
                summary.results.push(SyncResult {
                    repo_id: repo.id.clone(),
                    repo_name: repo.name.clone(),
                    state: STATE_ERROR.to_string(),
                    message,
                    updated: false,
                });
            }
        }
    }

    Ok(summary)
}
