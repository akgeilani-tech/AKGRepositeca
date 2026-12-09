use crate::error::{AppError, AppResult};
use notify_rust::{Notification, Timeout};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

pub fn ask_sync(updates: usize, not_downloaded: usize) -> AppResult<bool> {
    let body = format!(
        "Hay {updates} repositorio(s) actualizables y {not_downloaded} sin descargar. \
         Si prefieres hacerlo más tarde, abre AKG Repositeca cuando quieras."
    );
    let accepted = Arc::new(AtomicBool::new(false));
    let accepted_clone = accepted.clone();
    let handle = Notification::new()
        .summary("AKG Repositeca")
        .body(&body)
        .icon("com.akgeilani.repositeca")
        .action("sync", "Sincronizar ahora")
        .action("later", "Más tarde")
        .timeout(Timeout::Never)
        .show()
        .map_err(|e| AppError::Notification(e.to_string()))?;
    handle.wait_for_action(|action| {
        if action == "sync" {
            accepted_clone.store(true, Ordering::SeqCst);
        }
    });
    Ok(accepted.load(Ordering::SeqCst))
}

pub fn show_summary(updated: usize, failed: usize) -> AppResult<()> {
    let body = if failed > 0 {
        format!("Sincronización completada: {updated} actualizados, {failed} con error.")
    } else {
        format!("Sincronización completada: {updated} repositorio(s) actualizados.")
    };
    Notification::new()
        .summary("AKG Repositeca")
        .body(&body)
        .icon("com.akgeilani.repositeca")
        .timeout(Timeout::Milliseconds(8000))
        .show()
        .map_err(|e| AppError::Notification(e.to_string()))?;
    Ok(())
}

pub fn show_error(message: &str) {
    let _ = Notification::new()
        .summary("AKG Repositeca — error")
        .body(message)
        .icon("com.akgeilani.repositeca")
        .timeout(Timeout::Milliseconds(10000))
        .show();
}
