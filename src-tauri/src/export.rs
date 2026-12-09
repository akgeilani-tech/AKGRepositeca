use crate::error::{AppError, AppResult};
use crate::models::{ExportResult, Repo};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use zip::write::SimpleFileOptions;
use zip::{CompressionMethod, ZipArchive, ZipWriter};

pub fn export_package(repo: &Repo, mode: &str, destination: &str) -> AppResult<ExportResult> {
    let local = repo
        .local_path
        .as_deref()
        .map(PathBuf::from)
        .ok_or(AppError::NotDownloaded)?;
    if !local.exists() {
        return Err(AppError::NotDownloaded);
    }
    let destination = ensure_zip_extension(destination);
    if let Some(parent) = destination.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let repo_zip = find_repo_zip(&local, &repo.name).ok_or_else(|| {
        AppError::Export(format!(
            "no se encontró el ZIP del repositorio en {} (se esperaba {}.zip o repo.zip)",
            local.display(),
            repo.name
        ))
    })?;

    match mode {
        "clean" => {
            copy_atomic(&repo_zip, &destination)?;
        }
        "docs" => {
            write_docs_zip(&local, &destination)?;
        }
        _ => {
            write_full_zip(&local, &repo_zip, &destination)?;
        }
    }

    Ok(ExportResult {
        path: destination.to_string_lossy().to_string(),
        mode: mode.to_string(),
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
        if let Ok(metadata) = serde_json::from_str::<crate::models::MetadataFile>(&text) {
            let candidate = local.join(metadata.archive.file);
            if candidate.exists() {
                return Some(candidate);
            }
        }
    }
    None
}

fn ensure_zip_extension(destination: &str) -> PathBuf {
    let path = PathBuf::from(destination);
    if path
        .extension()
        .map(|e| e.eq_ignore_ascii_case("zip"))
        .unwrap_or(false)
    {
        path
    } else {
        PathBuf::from(format!("{destination}.zip"))
    }
}

fn temp_path(destination: &Path) -> PathBuf {
    destination.with_file_name(format!(
        ".{}.tmp-{}",
        destination
            .file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("export"))
            .to_string_lossy(),
        uuid::Uuid::new_v4()
    ))
}

fn copy_atomic(source: &Path, destination: &Path) -> AppResult<()> {
    let tmp = temp_path(destination);
    std::fs::copy(source, &tmp)?;
    std::fs::rename(&tmp, destination)?;
    Ok(())
}

fn write_docs_zip(local: &Path, destination: &Path) -> AppResult<()> {
    let tmp = temp_path(destination);
    {
        let file = std::fs::File::create(&tmp)?;
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        add_file(&mut writer, "README.md", &local.join("README.md"), options)?;
        add_file(
            &mut writer,
            "metadata.json",
            &local.join("metadata.json"),
            options,
        )?;
        writer.finish()?;
    }
    std::fs::rename(&tmp, destination)?;
    Ok(())
}

fn write_full_zip(local: &Path, repo_zip: &Path, destination: &Path) -> AppResult<()> {
    let tmp = temp_path(destination);
    {
        let file = std::fs::File::create(&tmp)?;
        let mut writer = ZipWriter::new(file);
        let options = SimpleFileOptions::default().compression_method(CompressionMethod::Deflated);
        let archive_file = std::fs::File::open(repo_zip)?;
        let mut archive = ZipArchive::new(archive_file)?;
        let prefix = detect_prefix(&mut archive)?;
        let mut added: std::collections::HashSet<String> = std::collections::HashSet::new();
        for i in 0..archive.len() {
            let mut entry = archive.by_index(i)?;
            if entry.is_dir() {
                continue;
            }
            let name = entry.name().to_string();
            let Some(relative) = name.strip_prefix(&prefix) else {
                continue;
            };
            if relative.is_empty() || relative.ends_with('/') {
                continue;
            }
            if relative == "README.md" || relative == "metadata.json" {
                continue;
            }
            if !added.insert(relative.to_string()) {
                continue;
            }
            writer.start_file(relative, options)?;
            std::io::copy(&mut entry, &mut writer)?;
        }
        add_file(&mut writer, "README.md", &local.join("README.md"), options)?;
        add_file(
            &mut writer,
            "metadata.json",
            &local.join("metadata.json"),
            options,
        )?;
        writer.finish()?;
    }
    std::fs::rename(&tmp, destination)?;
    Ok(())
}

fn add_file(
    writer: &mut ZipWriter<std::fs::File>,
    name: &str,
    source: &Path,
    options: SimpleFileOptions,
) -> AppResult<()> {
    if !source.exists() {
        return Ok(());
    }
    writer.start_file(name, options)?;
    let mut file = std::fs::File::open(source)?;
    let mut buf = [0u8; 64 * 1024];
    loop {
        let n = file.read(&mut buf)?;
        if n == 0 {
            break;
        }
        writer.write_all(&buf[..n])?;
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
