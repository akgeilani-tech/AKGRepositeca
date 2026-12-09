use crate::error::{AppError, AppResult};
use crate::github::GithubClient;
use crate::logging::SharedLog;
use crate::models::{DaemonStatus, MetadataFile};
use crate::notify;
use crate::paths::{expand_tilde, home_dir};
use crate::sync;
use crate::token_store::TokenManager;
use std::path::{Path, PathBuf};
use std::process::Command;

const SERVICE_NAME: &str = "akg-repositeca-sync.service";
const TIMER_NAME: &str = "akg-repositeca-sync.timer";

pub fn is_flatpak() -> bool {
    Path::new("/.flatpak-info").exists() || std::env::var_os("FLATPAK_ID").is_some()
}

fn systemd_user_dir() -> PathBuf {
    home_dir().join(".config").join("systemd").join("user")
}

fn wrapper_path() -> PathBuf {
    home_dir().join(".local").join("bin").join("akg-repositeca")
}

fn service_path() -> PathBuf {
    systemd_user_dir().join(SERVICE_NAME)
}

fn timer_path() -> PathBuf {
    systemd_user_dir().join(TIMER_NAME)
}

fn current_exe() -> PathBuf {
    std::env::current_exe().unwrap_or_else(|_| PathBuf::from("akg-repositeca"))
}

fn quote_path(path: &Path) -> String {
    path.to_string_lossy()
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
}

pub fn systemd_available() -> bool {
    Command::new("systemctl")
        .arg("--user")
        .arg("--version")
        .output()
        .map(|o| o.status.success())
        .unwrap_or(false)
}

fn run_systemctl(args: &[&str]) -> AppResult<std::process::Output> {
    let output = Command::new("systemctl")
        .arg("--user")
        .args(args)
        .output()
        .map_err(|e| AppError::Daemon(format!("no se pudo ejecutar systemctl: {e}")))?;
    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let stdout = String::from_utf8_lossy(&output.stdout);
        return Err(AppError::Daemon(format!(
            "systemctl --user {} falló: {}{}",
            args.join(" "),
            stdout.trim(),
            stderr.trim()
        )));
    }
    Ok(output)
}

pub fn status(settings_enabled: bool) -> DaemonStatus {
    let flatpak = is_flatpak();
    let systemd_available = systemd_available();
    let enabled =
        settings_enabled && service_path().exists() && timer_path().exists() && systemd_available;
    let next_run = if enabled {
        Command::new("systemctl")
            .args([
                "--user",
                "show",
                TIMER_NAME,
                "--property=NextElapseUSecRealtime",
                "--value",
            ])
            .output()
            .ok()
            .filter(|o| o.status.success())
            .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
            .filter(|s| !s.is_empty() && s != "n/a")
    } else {
        None
    };
    let message = if flatpak {
        "El demonio systemd no está disponible dentro de Flatpak. Usa la app manualmente o instala la versión .deb/.rpm.".to_string()
    } else if !systemd_available {
        "systemd de usuario no está disponible en este entorno.".to_string()
    } else if enabled {
        "Demonio activo: comprobación diaria al iniciar sesión.".to_string()
    } else {
        "Demonio desactivado.".to_string()
    };
    DaemonStatus {
        enabled,
        systemd_available,
        next_run,
        unit_path: if timer_path().exists() {
            Some(timer_path().to_string_lossy().to_string())
        } else {
            None
        },
        flatpak,
        message,
    }
}

pub fn install(time: &str) -> AppResult<DaemonStatus> {
    if is_flatpak() {
        return Err(AppError::Daemon(
            "el demonio systemd no está disponible dentro de Flatpak".into(),
        ));
    }
    if !valid_time(time) {
        return Err(AppError::Daemon(format!(
            "hora inválida: {time}; usa HH:MM"
        )));
    }
    if !systemd_available() {
        return Err(AppError::Daemon(
            "systemd de usuario no está disponible".into(),
        ));
    }
    let user_dir = systemd_user_dir();
    std::fs::create_dir_all(&user_dir)?;
    if let Some(parent) = wrapper_path().parent() {
        std::fs::create_dir_all(parent)?;
    }

    let exe = current_exe();
    let wrapper = format!("#!/bin/sh\nexec \"{}\" \"$@\"\n", quote_path(&exe));
    std::fs::write(wrapper_path(), wrapper)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(wrapper_path())?.permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(wrapper_path(), perms)?;
    }

    let service = format!(
        "[Unit]\nDescription=AKG Repositeca - comprobacion diaria\nAfter=network-online.target\nWants=network-online.target\n\n[Service]\nType=oneshot\nExecStart=\"{}\" --daemon-check\nEnvironment=DBUS_SESSION_BUS_ADDRESS=unix:path=/run/user/%U/bus\n",
        quote_path(&wrapper_path())
    );
    std::fs::write(service_path(), service)?;

    let timer = format!(
        "[Unit]\nDescription=AKG Repositeca - aviso diario de sincronizacion\n\n[Timer]\nOnCalendar=*-*-* {time}:00\nPersistent=true\nRandomizedDelaySec=300\n\n[Install]\nWantedBy=timers.target\n"
    );
    std::fs::write(timer_path(), timer)?;

    run_systemctl(&["daemon-reload"])?;
    run_systemctl(&["enable", "--now", TIMER_NAME])?;
    Ok(status(true))
}

pub fn disable() -> AppResult<DaemonStatus> {
    let _ = run_systemctl(&["disable", "--now", TIMER_NAME]);
    let _ = std::fs::remove_file(service_path());
    let _ = std::fs::remove_file(timer_path());
    let _ = run_systemctl(&["daemon-reload"]);
    Ok(status(false))
}

fn valid_time(time: &str) -> bool {
    let re = regex::Regex::new(r"^([01]\d|2[0-3]):[0-5]\d$").unwrap();
    re.is_match(time)
}

pub async fn run_daemon_check(log: SharedLog) -> AppResult<()> {
    if is_flatpak() {
        return Ok(());
    }
    let Some(base) = crate::library::read_active() else {
        return Ok(());
    };
    let library = crate::library::open_existing(&base)?;
    library.db.rebase_library(&library.base).await?;
    log.set_file(Some(&crate::library::log_path(&library.base)))?;
    let db = library.db.clone();
    let settings = db.get_settings().await?;
    if !settings.daemon_enabled {
        return Ok(());
    }
    let today = chrono::Local::now().format("%Y-%m-%d").to_string();
    if settings.last_prompt_date.as_deref() == Some(today.as_str()) {
        return Ok(());
    }
    let repos = db.list_repos().await?;
    if repos.is_empty() {
        return Ok(());
    }
    let token_manager = TokenManager::new();
    token_manager.load().await;
    let token = token_manager.get();
    let github = GithubClient::new()?;
    let (tx, _rx) = tokio::sync::mpsc::unbounded_channel();
    let summary =
        sync::check_updates(&db, &github, &repos, token.as_deref(), "daemon-check", &tx).await?;

    let pending = summary.updates + summary.not_downloaded;
    if pending == 0 {
        if summary.errors > 0 {
            notify::show_error(&format!(
                "No se pudieron comprobar {} repositorio(s). Abre AKG Repositeca para ver el detalle.",
                summary.errors
            ));
        }
        return Ok(());
    }

    let accepted = notify::ask_sync(summary.updates, summary.not_downloaded)?;
    db.set_setting("last_prompt_date", &today).await?;
    if accepted {
        let exe = current_exe();
        Command::new(exe)
            .arg("--background-sync")
            .spawn()
            .map_err(|e| AppError::Daemon(format!("no se pudo abrir la app: {e}")))?;
    }
    Ok(())
}

/// Reads metadata.json for tests and diagnostics.
pub fn read_snapshot_metadata(repo_dir: &Path) -> AppResult<MetadataFile> {
    let path = repo_dir.join("metadata.json");
    let text = std::fs::read_to_string(&path)?;
    let metadata: MetadataFile = serde_json::from_str(&text)?;
    Ok(metadata)
}

/// Ensures the library root exists (used by the first-run flow).
pub fn ensure_library_root(root: &str) -> AppResult<PathBuf> {
    let path = expand_tilde(root);
    std::fs::create_dir_all(&path)?;
    Ok(path)
}
