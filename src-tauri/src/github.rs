use crate::error::{AppError, AppResult};
use crate::models::GithubMetadata;
use base64::Engine;
use futures_util::StreamExt;
use reqwest::header::{ACCEPT, AUTHORIZATION, USER_AGENT};
use reqwest::{Client, Response, StatusCode};
use serde::Deserialize;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;
use tokio::io::AsyncWriteExt;
use url::Url;

const API_BASE: &str = "https://api.github.com";
const UA: &str = "AKG-Repositeca/1.1.5";

#[derive(Clone)]
pub struct GithubClient {
    http: Client,
    base: String,
    archive_base: Option<String>,
    use_git: bool,
}

#[derive(Debug, Deserialize)]
struct ApiRepo {
    name: String,
    owner: ApiOwner,
    html_url: String,
    description: Option<String>,
    language: Option<String>,
    stargazers_count: i64,
    default_branch: Option<String>,
    pushed_at: Option<String>,
    #[serde(default)]
    topics: Vec<String>,
    private: bool,
}

#[derive(Debug, Deserialize)]
struct ApiRepoSize {
    #[serde(default)]
    size: u64,
}

#[derive(Debug, Deserialize)]
struct ApiOwner {
    login: String,
}

#[derive(Debug, Deserialize)]
struct ApiReadme {
    content: String,
    encoding: String,
    path: String,
}

#[derive(Debug, Deserialize)]
struct ApiCommit {
    sha: String,
    #[serde(default)]
    commit: Option<ApiCommitDetails>,
}

#[derive(Debug, Deserialize)]
struct ApiCommitDetails {
    #[serde(default)]
    committer: Option<ApiGitActor>,
    #[serde(default)]
    author: Option<ApiGitActor>,
}

#[derive(Debug, Deserialize)]
struct ApiGitActor {
    date: Option<String>,
}

#[derive(Debug, Clone)]
pub struct CommitInfo {
    pub sha: String,
    pub date: Option<String>,
}

#[derive(Debug, Deserialize)]
struct ApiUser {
    login: String,
}

impl GithubClient {
    pub fn new() -> AppResult<Self> {
        Self::build(
            API_BASE.to_string(),
            Some("https://codeload.github.com".to_string()),
            true,
        )
    }

    pub fn with_base(base: String) -> AppResult<Self> {
        Self::build(base, None, false)
    }

    fn build(base: String, archive_base: Option<String>, use_git: bool) -> AppResult<Self> {
        let http = Client::builder()
            .user_agent(UA)
            .connect_timeout(Duration::from_secs(15))
            .timeout(Duration::from_secs(90))
            .redirect(reqwest::redirect::Policy::limited(10))
            .build()
            .map_err(|e| AppError::Network(e.to_string()))?;
        Ok(Self {
            http,
            base: base.trim_end_matches('/').to_string(),
            archive_base,
            use_git,
        })
    }

    pub fn use_git(&self) -> bool {
        self.use_git
    }

    pub async fn remote_head(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        token: Option<&str>,
    ) -> AppResult<CommitInfo> {
        let url = format!("https://github.com/{owner}/{repo}.git");
        let mut command = tokio::process::Command::new("git");
        command
            .arg("ls-remote")
            .arg(&url)
            .arg(format!("refs/heads/{branch}"));
        if let Some(token) = token.filter(|t| !t.trim().is_empty()) {
            command
                .env("GIT_CONFIG_COUNT", "1")
                .env("GIT_CONFIG_KEY_0", "http.extraHeader")
                .env(
                    "GIT_CONFIG_VALUE_0",
                    format!("Authorization: Bearer {token}"),
                );
        }
        let output = command
            .output()
            .await
            .map_err(|e| AppError::Io(format!("no se pudo ejecutar git ls-remote: {e}")))?;
        if !output.status.success() {
            return Err(AppError::Network(
                String::from_utf8_lossy(&output.stderr).trim().to_string(),
            ));
        }
        let stdout = String::from_utf8_lossy(&output.stdout);
        let line = stdout
            .lines()
            .next()
            .ok_or_else(|| AppError::GithubNotFound(format!("rama no encontrada: {branch}")))?;
        let sha = line
            .split_whitespace()
            .next()
            .ok_or_else(|| AppError::Internal("git ls-remote sin SHA".into()))?;
        Ok(CommitInfo {
            sha: sha.to_string(),
            date: None,
        })
    }

    fn with_auth(
        &self,
        req: reqwest::RequestBuilder,
        token: Option<&str>,
    ) -> reqwest::RequestBuilder {
        let req = req
            .header(
                ACCEPT,
                "application/vnd.github+json, application/vnd.github.mercy-preview+json",
            )
            .header("X-GitHub-Api-Version", "2022-11-28")
            .header(USER_AGENT, UA);
        match token.filter(|t| !t.trim().is_empty()) {
            Some(token) => req.header(AUTHORIZATION, format!("Bearer {token}")),
            None => req,
        }
    }

    async fn check_response(&self, response: Response) -> AppResult<Response> {
        let status = response.status();
        if status.is_success() {
            return Ok(response);
        }
        let remaining = response
            .headers()
            .get("x-ratelimit-remaining")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok());
        let reset = response
            .headers()
            .get("x-ratelimit-reset")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.parse::<i64>().ok())
            .and_then(|ts| chrono::DateTime::from_timestamp(ts, 0))
            .map(|dt| dt.format("%H:%M:%S UTC").to_string());
        let body = response.text().await.unwrap_or_default();
        let body = body.chars().take(300).collect::<String>();
        match status {
            StatusCode::UNAUTHORIZED => {
                Err(AppError::GithubAuth("token inválido o sin permisos".into()))
            }
            StatusCode::NOT_FOUND => Err(AppError::GithubNotFound(
                "no encontrado o privado sin token".into(),
            )),
            StatusCode::FORBIDDEN | StatusCode::TOO_MANY_REQUESTS
                if remaining == Some(0) || status == StatusCode::TOO_MANY_REQUESTS =>
            {
                let hint = reset
                    .map(|r| format!("; se restablece a las {r}"))
                    .unwrap_or_default();
                Err(AppError::RateLimit(hint))
            }
            StatusCode::FORBIDDEN => Err(AppError::GithubAuth(body)),
            _ => Err(AppError::Network(format!(
                "GitHub respondió {status}: {body}"
            ))),
        }
    }

    pub async fn fetch_repo_size(
        &self,
        owner: &str,
        repo: &str,
        token: Option<&str>,
    ) -> AppResult<u64> {
        let url = format!("{}/repos/{owner}/{repo}", self.base);
        let req = self.with_auth(self.http.get(&url), token);
        let response = self.check_response(req.send().await?).await?;
        let parsed: ApiRepoSize = response.json().await?;
        Ok(parsed.size)
    }

    pub async fn fetch_metadata(
        &self,
        owner: &str,
        repo: &str,
        token: Option<&str>,
    ) -> AppResult<GithubMetadata> {
        let url = format!("{}/repos/{owner}/{repo}", self.base);
        let req = self.with_auth(self.http.get(&url), token);
        let response = self.check_response(req.send().await?).await?;
        let parsed: ApiRepo = response.json().await?;
        Ok(GithubMetadata {
            name: parsed.name,
            owner: parsed.owner.login,
            url: parsed.html_url,
            description: parsed.description,
            language: parsed.language,
            stars: parsed.stargazers_count,
            default_branch: parsed.default_branch.unwrap_or_else(|| "main".into()),
            updated_at: parsed.pushed_at,
            readme: None,
            readme_path: None,
            topics: parsed.topics,
            private: parsed.private,
        })
    }

    pub async fn fetch_readme(
        &self,
        owner: &str,
        repo: &str,
        token: Option<&str>,
    ) -> AppResult<Option<(String, String)>> {
        let url = format!("{}/repos/{owner}/{repo}/readme", self.base);
        let req = self.with_auth(self.http.get(&url), token);
        let response = req.send().await?;
        if response.status() == StatusCode::NOT_FOUND {
            return Ok(None);
        }
        let response = self.check_response(response).await?;
        let parsed: ApiReadme = response.json().await?;
        if parsed.encoding != "base64" {
            return Err(AppError::Internal(format!(
                "codificación de README no soportada: {}",
                parsed.encoding
            )));
        }
        let cleaned: String = parsed
            .content
            .chars()
            .filter(|c| !c.is_whitespace())
            .collect();
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(cleaned)
            .map_err(|e| AppError::Internal(format!("README base64 inválido: {e}")))?;
        let text = String::from_utf8_lossy(&bytes).to_string();
        Ok(Some((text, parsed.path)))
    }

    pub async fn fetch_commit_info(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        token: Option<&str>,
    ) -> AppResult<CommitInfo> {
        let mut url = Url::parse(&self.base)?;
        {
            let mut segments = url
                .path_segments_mut()
                .map_err(|_| AppError::Internal("URL de API inválida".into()))?;
            segments
                .push("repos")
                .push(owner)
                .push(repo)
                .push("commits")
                .push(branch);
        }
        let req = self.with_auth(self.http.get(url), token);
        let response = self.check_response(req.send().await?).await?;
        let parsed: ApiCommit = response.json().await?;
        let date = parsed
            .commit
            .as_ref()
            .and_then(|c| c.committer.as_ref().or(c.author.as_ref()))
            .and_then(|a| a.date.clone());
        Ok(CommitInfo {
            sha: parsed.sha,
            date,
        })
    }

    pub async fn fetch_commit_sha(
        &self,
        owner: &str,
        repo: &str,
        branch: &str,
        token: Option<&str>,
    ) -> AppResult<String> {
        Ok(self
            .fetch_commit_info(owner, repo, branch, token)
            .await?
            .sha)
    }

    pub async fn test_token(&self, token: &str) -> AppResult<String> {
        let req = self.with_auth(self.http.get(format!("{}/user", self.base)), Some(token));
        let response = self.check_response(req.send().await?).await?;
        let parsed: ApiUser = response.json().await?;
        Ok(parsed.login)
    }

    #[allow(clippy::too_many_arguments)]
    pub async fn download_zip(
        &self,
        owner: &str,
        repo: &str,
        sha: &str,
        token: Option<&str>,
        destination: &Path,
        cancel: &AtomicBool,
        mut progress: impl FnMut(u64, Option<u64>),
    ) -> AppResult<u64> {
        let (url, api_fallback) = match &self.archive_base {
            Some(base) => (format!("{base}/{owner}/{repo}/zip/{sha}"), true),
            None => (
                format!("{}/repos/{owner}/{repo}/zipball/{sha}", self.base),
                false,
            ),
        };
        let response = self.with_auth(self.http.get(&url), token).send().await?;
        let response = if api_fallback && !response.status().is_success() && token.is_some() {
            let api_url = format!("{}/repos/{owner}/{repo}/zipball/{sha}", self.base);
            self.check_response(self.with_auth(self.http.get(api_url), token).send().await?)
                .await?
        } else {
            self.check_response(response).await?
        };
        let total = response.content_length();
        let mut file = tokio::fs::File::create(destination).await?;
        let mut stream = response.bytes_stream();
        let mut written = 0u64;
        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::SeqCst) {
                return Err(AppError::Cancelled);
            }
            let chunk = chunk.map_err(|e| AppError::Network(e.to_string()))?;
            file.write_all(&chunk).await?;
            written += chunk.len() as u64;
            progress(written, total);
        }
        file.flush().await?;
        Ok(written)
    }
}
