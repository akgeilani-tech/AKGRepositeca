use akg_repositeca_lib::archive::{create_snapshot, SnapshotOptions};
use akg_repositeca_lib::clone;
use akg_repositeca_lib::db::Db;
use akg_repositeca_lib::export;
use akg_repositeca_lib::gitclone;
use akg_repositeca_lib::github::GithubClient;
use akg_repositeca_lib::library;
use akg_repositeca_lib::models::*;
use akg_repositeca_lib::sync;
use httpmock::prelude::*;
use std::io::Write;
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

const SHA: &str = "abc123def456";

fn fake_zip() -> Vec<u8> {
    let mut cursor = std::io::Cursor::new(Vec::new());
    {
        let mut writer = zip::ZipWriter::new(&mut cursor);
        let options = zip::write::SimpleFileOptions::default();
        writer
            .start_file("owner-repo-abc123/README.md", options)
            .unwrap();
        writer
            .write_all(
                b"# Demo\n\n![logo](images/logo.png)\n\n<video src=\"videos/demo.mp4\" controls></video>\n",
            )
            .unwrap();
        writer
            .start_file("owner-repo-abc123/images/logo.png", options)
            .unwrap();
        writer.write_all(b"\x89PNG\r\n\x1a\nfake-image").unwrap();
        writer
            .start_file("owner-repo-abc123/videos/demo.mp4", options)
            .unwrap();
        writer.write_all(b"fake-mp4-data").unwrap();
        writer
            .add_symlink(
                "owner-repo-abc123/benchmark/locomo/claudecode/import_to_ov.py",
                "../../../../README.md",
                options,
            )
            .unwrap();
        writer.finish().unwrap();
    }
    cursor.into_inner()
}

fn sample_repo() -> Repo {
    let now = "2026-12-08T00:00:00Z".to_string();
    Repo {
        id: "repo-1".to_string(),
        owner: "owner".to_string(),
        name: "repo".to_string(),
        url: "https://github.com/owner/repo".to_string(),
        description: Some("Demo".to_string()),
        language: Some("Rust".to_string()),
        stars: 42,
        default_branch: Some("main".to_string()),
        local_path: None,
        readme_source_path: None,
        sync_state: STATE_NOT_DOWNLOADED.to_string(),
        remote_commit_sha: None,
        local_commit_sha: None,
        archive_sha256: None,
        archive_size: None,
        last_checked_at: None,
        last_synced_at: None,
        last_error: None,
        favorite: true,
        tags: vec!["demo".to_string()],
        readme_preview: None,
        readme_preview_source: None,
        remote_updated_at: None,
        created_at: now.clone(),
        updated_at: now,
    }
}

fn mock_github(
    server: &MockServer,
) -> (httpmock::Mock<'_>, httpmock::Mock<'_>, httpmock::Mock<'_>) {
    let meta = server.mock(|when, then| {
        when.method(GET).path("/repos/owner/repo");
        then.status(200)
            .header("content-type", "application/json")
            .body(
                r#"{
                  "name":"repo",
                  "owner":{"login":"owner"},
                  "html_url":"https://github.com/owner/repo",
                  "description":"Demo",
                  "language":"Rust",
                  "stargazers_count":42,
                  "default_branch":"main",
                  "pushed_at":"2026-12-08T00:00:00Z",
                  "private":false
                }"#,
            );
    });
    let commit = server.mock(|when, then| {
        when.method(GET).path("/repos/owner/repo/commits/main");
        then.status(200)
            .header("content-type", "application/json")
            .body(format!(r#"{{"sha":"{SHA}"}}"#));
    });
    let zip = server.mock(|when, then| {
        when.method(GET)
            .path(format!("/repos/owner/repo/zipball/{SHA}"));
        then.status(200)
            .header("content-type", "application/zip")
            .body(fake_zip());
    });
    (meta, commit, zip)
}

#[tokio::test]
async fn creates_snapshot_with_readme_and_media() {
    let server = MockServer::start();
    let (_meta, _commit, _zip) = mock_github(&server);
    let github = GithubClient::with_base(server.base_url()).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings {
        library_root: temp.path().to_string_lossy().to_string(),
        ..Settings::default()
    };
    let repo = sample_repo();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let result = create_snapshot(
        &github,
        SnapshotOptions {
            repo: &repo,
            settings: &settings,
            token: None,
            target_sha: Some(SHA),
            operation_id: "test",
            create_subfolder: true,
            commit_date: None,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: tx,
        },
    )
    .await
    .unwrap();

    let target = result.local_path;
    assert!(target.join("README.md").exists());
    assert!(target.join("metadata.json").exists());
    assert!(target.join("repo.zip").exists());
    assert!(target.join("images/logo.png").exists());
    assert!(target.join("videos/demo.mp4").exists());
    assert!(!target
        .join("benchmark/locomo/claudecode/import_to_ov.py")
        .exists());

    let metadata: MetadataFile =
        serde_json::from_str(&std::fs::read_to_string(target.join("metadata.json")).unwrap())
            .unwrap();
    assert_eq!(metadata.commit_sha, SHA);
    assert_eq!(metadata.assets.len(), 2);
    assert_eq!(metadata.tags, vec!["demo"]);
    assert!(metadata.favorite);
}

#[tokio::test]
async fn sync_updates_db_and_skips_when_up_to_date() {
    let server = MockServer::start();
    let (_meta, _commit, zip) = mock_github(&server);
    let github = GithubClient::with_base(server.base_url()).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings {
        library_root: temp.path().to_string_lossy().to_string(),
        ..Settings::default()
    };
    let repo = sample_repo();
    let db = Db::in_memory().unwrap();
    db.insert_repo(&repo).await.unwrap();

    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let summary = sync::sync_repos(
        &db,
        &github,
        std::slice::from_ref(&repo),
        &settings,
        None,
        "test",
        Arc::new(AtomicBool::new(false)),
        tx,
    )
    .await
    .unwrap();
    assert_eq!(summary.updated, 1);
    assert_eq!(zip.hits(), 1);
    let stored = db.get_repo(&repo.id).await.unwrap().unwrap();
    assert_eq!(stored.sync_state, STATE_UP_TO_DATE);
    assert_eq!(stored.local_commit_sha.as_deref(), Some(SHA));
    assert!(stored.local_path.is_some());

    let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
    let summary2 = sync::sync_repos(
        &db,
        &github,
        &[stored],
        &settings,
        None,
        "test-2",
        Arc::new(AtomicBool::new(false)),
        tx2,
    )
    .await
    .unwrap();
    assert_eq!(summary2.updated, 0);
    assert_eq!(zip.hits(), 1);
}

#[tokio::test]
async fn clone_supports_subfolder_and_local_source() {
    let server = MockServer::start();
    let (_meta, _commit, zip) = mock_github(&server);
    let github = GithubClient::with_base(server.base_url()).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings {
        library_root: temp.path().to_string_lossy().to_string(),
        ..Settings::default()
    };
    let repo = sample_repo();
    let db = Db::in_memory().unwrap();
    db.insert_repo(&repo).await.unwrap();

    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let remote_base = tempfile::tempdir().unwrap();
    let input = CloneInput {
        id: repo.id.clone(),
        base_dir: remote_base.path().to_string_lossy().to_string(),
        create_subfolder: true,
        source: "remote".to_string(),
    };
    let summary = clone::clone_repo(
        &db,
        &github,
        &repo,
        &settings,
        None,
        &input,
        "clone-remote",
        Arc::new(AtomicBool::new(false)),
        tx,
    )
    .await
    .unwrap();
    assert_eq!(summary.updated, 1);
    let remote_target = remote_base.path().join("owner").join("repo");
    assert!(remote_target.join("README.md").exists());
    assert!(remote_target.join("repo.zip").exists());
    assert!(remote_target.join("metadata.json").exists());

    let stored = db.get_repo(&repo.id).await.unwrap().unwrap();
    assert_eq!(
        stored.local_path.as_deref(),
        Some(remote_target.to_string_lossy().as_ref())
    );

    let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
    let local_base = tempfile::tempdir().unwrap();
    let input2 = CloneInput {
        id: repo.id.clone(),
        base_dir: local_base.path().to_string_lossy().to_string(),
        create_subfolder: false,
        source: "local".to_string(),
    };
    let summary2 = clone::clone_repo(
        &db,
        &github,
        &stored,
        &settings,
        None,
        &input2,
        "clone-local",
        Arc::new(AtomicBool::new(false)),
        tx2,
    )
    .await
    .unwrap();
    assert_eq!(summary2.updated, 1);
    assert!(local_base.path().join("README.md").exists());
    assert!(local_base.path().join("repo.zip").exists());
    assert!(local_base.path().join("metadata.json").exists());
    assert_eq!(
        zip.hits(),
        1,
        "la clonación local no debe descargar de GitHub"
    );
}

#[test]
fn export_finds_legacy_and_canonical_zip() {
    let temp = tempfile::tempdir().unwrap();
    let local = temp.path().join("legacy");
    std::fs::create_dir_all(&local).unwrap();
    std::fs::write(local.join("repo.zip"), b"legacy-zip").unwrap();
    let mut repo = sample_repo();
    repo.name = "legacy".to_string();
    repo.local_path = Some(local.to_string_lossy().to_string());
    let dest = temp.path().join("legacy-export.zip");
    export::export_package(&repo, "clean", &dest.to_string_lossy()).unwrap();
    assert_eq!(std::fs::read(&dest).unwrap(), b"legacy-zip");

    let canonical_local = temp.path().join("canonical");
    std::fs::create_dir_all(&canonical_local).unwrap();
    std::fs::write(canonical_local.join("canonical.zip"), b"canonical-zip").unwrap();
    repo.name = "canonical".to_string();
    repo.local_path = Some(canonical_local.to_string_lossy().to_string());
    let dest2 = temp.path().join("canonical-export.zip");
    export::export_package(&repo, "clean", &dest2.to_string_lossy()).unwrap();
    assert_eq!(std::fs::read(&dest2).unwrap(), b"canonical-zip");
}

#[tokio::test]
async fn git_clone_creates_real_repository_from_snapshot() {
    let server = MockServer::start();
    let (_meta, _commit, _zip) = mock_github(&server);
    let github = GithubClient::with_base(server.base_url()).unwrap();
    let temp = tempfile::tempdir().unwrap();
    let settings = Settings {
        library_root: temp.path().to_string_lossy().to_string(),
        ..Settings::default()
    };
    let repo = sample_repo();
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let snapshot = create_snapshot(
        &github,
        SnapshotOptions {
            repo: &repo,
            settings: &settings,
            token: None,
            target_sha: Some(SHA),
            operation_id: "snapshot",
            create_subfolder: true,
            commit_date: None,
            cancel: Arc::new(AtomicBool::new(false)),
            progress: tx,
        },
    )
    .await
    .unwrap();
    let mut stored = repo.clone();
    stored.local_path = Some(snapshot.local_path.to_string_lossy().to_string());

    let destination = tempfile::tempdir().unwrap();
    let input = CloneInput {
        id: stored.id.clone(),
        base_dir: destination.path().to_string_lossy().to_string(),
        create_subfolder: false,
        source: "local".to_string(),
    };
    let (tx2, _rx2) = tokio::sync::mpsc::unbounded_channel();
    let result = gitclone::git_clone(&stored, &input, None, "git-clone", tx2)
        .await
        .unwrap();
    assert_eq!(
        result.path,
        destination.path().to_string_lossy().to_string()
    );
    assert!(destination.path().join(".git").exists());
    assert!(destination.path().join("README.md").exists());
    let output = std::process::Command::new("git")
        .args([
            "-C",
            &destination.path().to_string_lossy(),
            "rev-parse",
            "--is-inside-work-tree",
        ])
        .output()
        .unwrap();
    assert!(output.status.success());
}

#[tokio::test]
async fn library_db_lives_in_base_and_rebases_paths() {
    let temp = tempfile::tempdir().unwrap();
    let base = temp.path().join("MiBiblioteca");
    std::fs::create_dir_all(&base).unwrap();
    let lib = library::create_new(&base).unwrap();
    assert_eq!(lib.name, "MiBiblioteca");
    assert!(base.join("repositeca.db").exists());

    let old_base = temp.path().join("OldLib");
    let mut repo = sample_repo();
    repo.local_path = Some(old_base.join("owner/repo").to_string_lossy().to_string());
    lib.db.insert_repo(&repo).await.unwrap();
    lib.db
        .set_setting("library_root", &old_base.to_string_lossy())
        .await
        .unwrap();
    lib.db.rebase_library(&base).await.unwrap();
    let loaded = lib.db.get_repo(&repo.id).await.unwrap().unwrap();
    assert_eq!(
        loaded.local_path,
        Some(base.join("owner/repo").to_string_lossy().to_string())
    );
}
