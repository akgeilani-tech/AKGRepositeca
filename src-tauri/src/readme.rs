use crate::error::{AppError, AppResult};
use crate::models::{AssetMeta, ReadmePayload};
use crate::paths::resolve_readme_relative;
use lol_html::{element, rewrite_str, RewriteStrSettings};
use pulldown_cmark::{html, Options, Parser};
use sha2::{Digest, Sha256};
use std::cell::RefCell;
use std::io::Read;
use std::path::Path;
use std::rc::Rc;
use zip::ZipArchive;

pub const MAX_README_BYTES: u64 = 5 * 1024 * 1024;
pub const MAX_ASSET_BYTES: u64 = 200 * 1024 * 1024;

pub fn render_markdown(raw: &str) -> String {
    let mut options = Options::empty();
    options.insert(Options::ENABLE_TABLES);
    options.insert(Options::ENABLE_FOOTNOTES);
    options.insert(Options::ENABLE_STRIKETHROUGH);
    options.insert(Options::ENABLE_TASKLISTS);
    options.insert(Options::ENABLE_SMART_PUNCTUATION);
    let parser = Parser::new_ext(raw, options);
    let mut output = String::new();
    html::push_html(&mut output, parser);
    output
}

pub fn collect_media_urls(rendered_html: &str) -> Vec<String> {
    let urls: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let mut settings = RewriteStrSettings::default();

    let urls_src = urls.clone();
    let urls_poster = urls.clone();
    let urls_srcset = urls.clone();

    settings.element_content_handlers = vec![
        element!("img[src], video[src], source[src]", move |el| {
            if let Some(src) = el.get_attribute("src") {
                urls_src.borrow_mut().push(src);
            }
            Ok(())
        }),
        element!("video[poster]", move |el| {
            if let Some(poster) = el.get_attribute("poster") {
                urls_poster.borrow_mut().push(poster);
            }
            Ok(())
        }),
        element!("img[srcset], source[srcset]", move |el| {
            if let Some(srcset) = el.get_attribute("srcset") {
                for candidate in parse_srcset(&srcset) {
                    urls_srcset.borrow_mut().push(candidate);
                }
            }
            Ok(())
        }),
    ];

    if rewrite_str(rendered_html, settings).is_err() {
        return Vec::new();
    }
    let out = urls.borrow().clone();
    out
}

fn parse_srcset(value: &str) -> Vec<String> {
    value
        .split(',')
        .filter_map(|part| part.split_whitespace().next())
        .filter(|s| !s.is_empty())
        .map(|s| s.to_string())
        .collect()
}

pub fn extract_assets(
    readme_text: &str,
    readme_source_path: &str,
    archive: &mut ZipArchive<std::fs::File>,
    prefix: &str,
    temp_dir: &Path,
) -> AppResult<Vec<AssetMeta>> {
    let html = render_markdown(readme_text);
    let urls = collect_media_urls(&html);
    let mut seen = std::collections::HashSet::new();
    let mut assets = Vec::new();

    for url in urls {
        let Some(relative) = resolve_readme_relative(readme_source_path, &url) else {
            continue;
        };
        if !seen.insert(relative.clone()) {
            continue;
        }
        let entry_name = format!("{prefix}{relative}");
        let mut entry = match archive.by_name(&entry_name) {
            Ok(entry) => entry,
            Err(_) => {
                tracing::warn!("medio referenciado no encontrado en el ZIP: {entry_name}");
                continue;
            }
        };
        if entry.is_dir() {
            continue;
        }
        if let Some(mode) = entry.unix_mode() {
            if mode & 0o170000 == 0o120000 {
                tracing::warn!("se omite enlace simbólico en el ZIP: {entry_name}");
                continue;
            }
        }
        if entry.size() > MAX_ASSET_BYTES {
            tracing::warn!(
                "medio demasiado grande, se omite: {entry_name} ({} bytes)",
                entry.size()
            );
            continue;
        }
        let mut bytes = Vec::with_capacity(entry.size() as usize);
        entry.read_to_end(&mut bytes)?;
        let dest = temp_dir.join(Path::new(&relative));
        if let Some(parent) = dest.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&dest, &bytes)?;
        let mut hasher = Sha256::new();
        hasher.update(&bytes);
        assets.push(AssetMeta {
            path: relative,
            size: bytes.len() as u64,
            sha256: hex::encode(hasher.finalize()),
        });
    }
    Ok(assets)
}

pub fn render_with_assets(
    raw: &str,
    readme_source_path: &str,
    asset_paths: &[String],
    repo_dir: &Path,
) -> AppResult<(String, Vec<String>)> {
    let html_in = render_markdown(raw);
    let assets: Rc<RefCell<Vec<String>>> = Rc::new(RefCell::new(Vec::new()));
    let known: Rc<std::collections::HashSet<String>> =
        Rc::new(asset_paths.iter().cloned().collect());
    let repo_dir = repo_dir.to_path_buf();
    let repo_dir = Rc::new(repo_dir);

    let mut settings = RewriteStrSettings::default();
    let assets_src = assets.clone();
    let known_src = known.clone();
    let repo_src = repo_dir.clone();
    let readme_path_src = readme_source_path.to_string();

    let assets_poster = assets.clone();
    let known_poster = known.clone();
    let repo_poster = repo_dir.clone();
    let readme_path_poster = readme_source_path.to_string();

    let assets_srcset = assets.clone();
    let known_srcset = known.clone();
    let repo_srcset = repo_dir.clone();
    let readme_path_srcset = readme_source_path.to_string();

    settings.element_content_handlers = vec![
        element!("img[src], video[src], source[src]", move |el| {
            if let Some(src) = el.get_attribute("src") {
                if let Some(rewritten) =
                    rewrite_url(&src, &readme_path_src, &known_src, &assets_src, &repo_src)
                {
                    let _ = el.set_attribute("src", &rewritten);
                }
            }
            Ok(())
        }),
        element!("video[poster]", move |el| {
            if let Some(src) = el.get_attribute("poster") {
                if let Some(rewritten) = rewrite_url(
                    &src,
                    &readme_path_poster,
                    &known_poster,
                    &assets_poster,
                    &repo_poster,
                ) {
                    let _ = el.set_attribute("poster", &rewritten);
                }
            }
            Ok(())
        }),
        element!("img[srcset], source[srcset]", move |el| {
            if let Some(srcset) = el.get_attribute("srcset") {
                let mut changed = false;
                let candidates: Vec<String> = srcset
                    .split(',')
                    .map(|part| {
                        let trimmed = part.trim();
                        let mut pieces = trimmed.splitn(2, char::is_whitespace);
                        let url = pieces.next().unwrap_or("");
                        let descriptor = pieces.next().unwrap_or("").trim();
                        match rewrite_url(
                            url,
                            &readme_path_srcset,
                            &known_srcset,
                            &assets_srcset,
                            &repo_srcset,
                        ) {
                            Some(new_url) => {
                                changed = true;
                                if descriptor.is_empty() {
                                    new_url
                                } else {
                                    format!("{new_url} {descriptor}")
                                }
                            }
                            None => trimmed.to_string(),
                        }
                    })
                    .collect();
                if changed {
                    let _ = el.set_attribute("srcset", &candidates.join(", "));
                }
            }
            Ok(())
        }),
    ];

    let rewritten = rewrite_str(&html_in, settings)
        .map_err(|e| AppError::Internal(format!("error reescribiendo README: {e}")))?;
    let assets = assets.borrow().clone();
    Ok((rewritten, assets))
}

fn rewrite_url(
    url: &str,
    readme_source_path: &str,
    known: &std::collections::HashSet<String>,
    assets: &Rc<RefCell<Vec<String>>>,
    repo_dir: &Path,
) -> Option<String> {
    let relative = resolve_readme_relative(readme_source_path, url)?;
    if !known.contains(&relative) {
        return None;
    }
    let absolute = repo_dir.join(Path::new(&relative));
    if !absolute.exists() {
        return None;
    }
    let mut list = assets.borrow_mut();
    let index = match list
        .iter()
        .position(|p| p == &absolute.to_string_lossy().to_string())
    {
        Some(index) => index,
        None => {
            list.push(absolute.to_string_lossy().to_string());
            list.len() - 1
        }
    };
    Some(format!("akgasset://{index}"))
}

pub fn build_readme_payload(
    raw: String,
    readme_source_path: Option<String>,
    asset_paths: &[String],
    repo_dir: &Path,
    source: &str,
) -> AppResult<ReadmePayload> {
    let path = readme_source_path.unwrap_or_else(|| "README.md".to_string());
    let (html, assets) = render_with_assets(&raw, &path, asset_paths, repo_dir)?;
    Ok(ReadmePayload {
        raw,
        html,
        assets,
        source: source.to_string(),
        source_path: Some(path),
    })
}

pub fn read_local_readme(repo_dir: &Path) -> AppResult<Option<(String, String)>> {
    let path = repo_dir.join("README.md");
    if !path.exists() {
        return Ok(None);
    }
    let meta = std::fs::metadata(&path)?;
    if meta.len() > MAX_README_BYTES {
        return Err(AppError::Io(format!(
            "README demasiado grande: {} bytes",
            meta.len()
        )));
    }
    let text = std::fs::read_to_string(&path)?;
    let mut hasher = Sha256::new();
    hasher.update(text.as_bytes());
    Ok(Some((text, hex::encode(hasher.finalize()))))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn collects_markdown_and_html_media() {
        let html = render_markdown(
            "![a](images/a.png)\n\n<img src=\"images/b.png\"><video poster=\"v/p.jpg\" src=\"v/demo.mp4\"></video>",
        );
        let urls = collect_media_urls(&html);
        assert!(urls.iter().any(|u| u == "images/a.png"));
        assert!(urls.iter().any(|u| u == "images/b.png"));
        assert!(urls.iter().any(|u| u == "v/demo.mp4"));
        assert!(urls.iter().any(|u| u == "v/p.jpg"));
    }

    #[test]
    fn renders_tables() {
        let html = render_markdown("| a | b |\n|---|---|\n| 1 | 2 |");
        assert!(html.contains("<table>"));
    }
}
