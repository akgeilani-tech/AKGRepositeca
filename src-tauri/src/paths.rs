use crate::error::{AppError, AppResult};
use percent_encoding::percent_decode_str;
use std::path::{Component, Path, PathBuf};
use url::Url;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ParsedRepo {
    pub owner: String,
    pub name: String,
    pub url: String,
}

pub fn home_dir() -> PathBuf {
    dirs::home_dir().unwrap_or_else(|| PathBuf::from("."))
}

pub fn app_data_dir() -> PathBuf {
    dirs::data_dir()
        .unwrap_or_else(|| home_dir().join(".local").join("share"))
        .join("com.akgeilani.repositeca")
}

pub fn app_cache_dir() -> PathBuf {
    dirs::cache_dir()
        .unwrap_or_else(|| home_dir().join(".cache"))
        .join("com.akgeilani.repositeca")
}

pub fn config_dir() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| home_dir().join(".config"))
        .join("com.akgeilani.repositeca")
}

pub fn active_library_file() -> PathBuf {
    config_dir().join("active-library")
}

pub fn library_db_path(base: &Path) -> PathBuf {
    base.join("repositeca.db")
}

pub fn library_logs_dir(base: &Path) -> PathBuf {
    base.join("logs")
}

pub fn expand_tilde(input: &str) -> PathBuf {
    let trimmed = input.trim();
    if trimmed == "~" {
        return home_dir();
    }
    if let Some(rest) = trimmed.strip_prefix("~/") {
        return home_dir().join(rest);
    }
    PathBuf::from(trimmed)
}

pub fn default_library_root() -> PathBuf {
    home_dir().join("Repositeca").join("GitHub_Vault")
}

fn valid_owner(owner: &str) -> bool {
    if owner.is_empty() || owner.len() > 39 {
        return false;
    }
    let bytes = owner.as_bytes();
    if bytes.first() == Some(&b'-') || bytes.last() == Some(&b'-') {
        return false;
    }
    owner.chars().all(|c| c.is_ascii_alphanumeric() || c == '-')
}

fn valid_repo_name(name: &str) -> bool {
    if name.is_empty() || name.len() > 100 || name == "." || name == ".." {
        return false;
    }
    if name.starts_with('.') || name.ends_with('.') {
        return false;
    }
    name.chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '.'))
}

pub fn parse_github_url(raw: &str) -> AppResult<ParsedRepo> {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return Err(AppError::InvalidUrl("la URL está vacía".into()));
    }
    let parsed =
        Url::parse(trimmed).map_err(|_| AppError::InvalidUrl("no es una URL válida".into()))?;
    if parsed.scheme() != "https" {
        return Err(AppError::InvalidUrl(
            "solo se admite https://github.com/owner/repo".into(),
        ));
    }
    if parsed.username() != "" || parsed.password().is_some() {
        return Err(AppError::InvalidUrl(
            "la URL no debe contener credenciales".into(),
        ));
    }
    let host = parsed
        .host_str()
        .ok_or_else(|| AppError::InvalidUrl("falta el host".into()))?
        .to_ascii_lowercase();
    if host != "github.com" && host != "www.github.com" {
        return Err(AppError::InvalidUrl(
            "solo se admiten repositorios de github.com".into(),
        ));
    }

    let segments: Vec<&str> = parsed
        .path_segments()
        .map(|s| s.filter(|p| !p.is_empty()).collect())
        .unwrap_or_default();
    if segments.len() != 2 {
        return Err(AppError::InvalidUrl(
            "la ruta debe ser https://github.com/owner/repo".into(),
        ));
    }
    let owner = segments[0].to_string();
    let mut name = segments[1].to_string();
    if let Some(stripped) = name.strip_suffix(".git") {
        name = stripped.to_string();
    }
    if !valid_owner(&owner) {
        return Err(AppError::InvalidUrl(format!(
            "propietario no válido: {owner}"
        )));
    }
    if !valid_repo_name(&name) {
        return Err(AppError::InvalidUrl(format!(
            "nombre de repositorio no válido: {name}"
        )));
    }
    Ok(ParsedRepo {
        owner: owner.clone(),
        name: name.clone(),
        url: format!("https://github.com/{owner}/{name}"),
    })
}

pub fn repo_dir(library_root: &Path, owner: &str, name: &str) -> AppResult<PathBuf> {
    if !valid_owner(owner) {
        return Err(AppError::Path(format!("propietario no válido: {owner}")));
    }
    if !valid_repo_name(name) {
        return Err(AppError::Path(format!("repositorio no válido: {name}")));
    }
    Ok(library_root.join(owner).join(name))
}

pub fn ensure_absolute(path: &Path) -> AppResult<PathBuf> {
    if path.is_absolute() {
        Ok(path.to_path_buf())
    } else {
        Ok(std::env::current_dir()?.join(path))
    }
}

/// Returns true when `candidate` is inside `root` after resolving symlinks.
pub fn is_within(root: &Path, candidate: &Path) -> AppResult<bool> {
    let root = ensure_absolute(root)?;
    let candidate = ensure_absolute(candidate)?;
    let root_real = if root.exists() {
        std::fs::canonicalize(&root)?
    } else {
        root.clone()
    };
    let candidate_real = if candidate.exists() {
        std::fs::canonicalize(&candidate)?
    } else if let Some(parent) = candidate.parent() {
        if parent.exists() {
            std::fs::canonicalize(parent)?.join(
                candidate
                    .file_name()
                    .unwrap_or_else(|| std::ffi::OsStr::new("")),
            )
        } else {
            candidate.clone()
        }
    } else {
        candidate.clone()
    };
    Ok(candidate_real.starts_with(&root_real))
}

pub fn assert_within(root: &Path, candidate: &Path) -> AppResult<()> {
    if !is_within(root, candidate)? {
        return Err(AppError::Path(format!(
            "la ruta {} queda fuera de la biblioteca {}",
            candidate.display(),
            root.display()
        )));
    }
    Ok(())
}

pub fn assert_not_symlink(path: &Path) -> AppResult<()> {
    match std::fs::symlink_metadata(path) {
        Ok(meta) if meta.file_type().is_symlink() => Err(AppError::Path(format!(
            "{} es un enlace simbólico; no se permite",
            path.display()
        ))),
        Ok(_) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Err(e) => Err(e.into()),
    }
}

pub fn write_atomic(path: &Path, bytes: &[u8]) -> AppResult<()> {
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    let tmp = path.with_file_name(format!(
        ".{}.tmp-{}",
        path.file_name()
            .unwrap_or_else(|| std::ffi::OsStr::new("file"))
            .to_string_lossy(),
        uuid::Uuid::new_v4()
    ));
    std::fs::write(&tmp, bytes)?;
    if path.exists() {
        #[cfg(unix)]
        {
            // rename(2) replaces atomically on Unix.
            std::fs::rename(&tmp, path)?;
        }
        #[cfg(not(unix))]
        {
            std::fs::remove_file(path)?;
            std::fs::rename(&tmp, path)?;
        }
    } else {
        std::fs::rename(&tmp, path)?;
    }
    Ok(())
}

pub fn strip_query_fragment(value: &str) -> &str {
    let end = value.find(['?', '#']).unwrap_or(value.len());
    &value[..end]
}

pub fn url_decode(value: &str) -> String {
    percent_decode_str(value).decode_utf8_lossy().to_string()
}

/// Normalizes a relative path inside a repository. Returns a `/`-separated
/// path, or None if it is absolute or escapes via `..`.
pub fn normalize_relative(value: &str) -> Option<String> {
    let cleaned = value.replace('\\', "/");
    if cleaned.starts_with('/') || cleaned.contains('\0') {
        return None;
    }
    let mut out: Vec<String> = Vec::new();
    for component in Path::new(&cleaned).components() {
        match component {
            Component::Normal(part) => out.push(part.to_string_lossy().to_string()),
            Component::CurDir => {}
            Component::ParentDir => {
                out.pop()?;
            }
            Component::RootDir | Component::Prefix(_) => return None,
        }
    }
    if out.is_empty() {
        None
    } else {
        Some(out.join("/"))
    }
}

pub fn resolve_readme_relative(readme_source_path: &str, url: &str) -> Option<String> {
    let url = strip_query_fragment(url);
    let decoded = url_decode(url);
    let trimmed = decoded.trim();
    if trimmed.is_empty()
        || trimmed.starts_with('#')
        || trimmed.starts_with("data:")
        || trimmed.starts_with("mailto:")
        || trimmed.starts_with("http://")
        || trimmed.starts_with("https://")
        || trimmed.starts_with("akgasset:")
    {
        return None;
    }
    let readme_dir = Path::new(readme_source_path)
        .parent()
        .map(|p| p.to_string_lossy().to_string())
        .unwrap_or_default();
    let combined = if trimmed.starts_with('/') {
        trimmed.trim_start_matches('/').to_string()
    } else if readme_dir.is_empty() {
        trimmed.to_string()
    } else {
        format!("{readme_dir}/{trimmed}")
    };
    normalize_relative(&combined)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_github_urls() {
        let p = parse_github_url("https://github.com/AKGeilani-tech/AKGRepositeca.git").unwrap();
        assert_eq!(p.owner, "AKGeilani-tech");
        assert_eq!(p.name, "AKGRepositeca");
        assert_eq!(p.url, "https://github.com/AKGeilani-tech/AKGRepositeca");
        assert!(parse_github_url("http://github.com/a/b").is_err());
        assert!(parse_github_url("https://github.com/a/b/tree/main").is_err());
        assert!(parse_github_url("https://gitlab.com/a/b").is_err());
        assert!(parse_github_url("https://user:pass@github.com/a/b").is_err());
    }

    #[test]
    fn normalizes_relative_paths() {
        assert_eq!(
            normalize_relative("images/foo.png").as_deref(),
            Some("images/foo.png")
        );
        assert_eq!(normalize_relative("./a/../b.png").as_deref(), Some("b.png"));
        assert_eq!(normalize_relative("../b.png"), None);
        assert_eq!(normalize_relative("/etc/passwd"), None);
    }

    #[test]
    fn resolves_readme_media() {
        assert_eq!(
            resolve_readme_relative("docs/README.md", "images/foo.png").as_deref(),
            Some("docs/images/foo.png")
        );
        assert_eq!(
            resolve_readme_relative("README.md", "./images/foo.png").as_deref(),
            Some("images/foo.png")
        );
        assert_eq!(
            resolve_readme_relative("README.md", "https://x/y.png"),
            None
        );
    }
}
