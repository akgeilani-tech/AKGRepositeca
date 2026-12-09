use crate::error::{AppError, AppResult};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::RwLock;

const SERVICE: &str = "com.akgeilani.repositeca";
const USER: &str = "github-token";

pub struct TokenManager {
    memory: RwLock<Option<String>>,
    saved: AtomicBool,
}

impl Default for TokenManager {
    fn default() -> Self {
        Self::new()
    }
}

impl TokenManager {
    pub fn new() -> Self {
        Self {
            memory: RwLock::new(None),
            saved: AtomicBool::new(false),
        }
    }

    pub async fn load(&self) -> bool {
        let result = tokio::task::spawn_blocking(|| -> Result<String, String> {
            let entry = keyring::Entry::new(SERVICE, USER).map_err(|e| e.to_string())?;
            entry.get_password().map_err(|e| e.to_string())
        })
        .await;
        match result {
            Ok(Ok(token)) if !token.trim().is_empty() => {
                *self.memory.write().unwrap() = Some(token);
                self.saved.store(true, Ordering::SeqCst);
                true
            }
            _ => {
                self.saved.store(false, Ordering::SeqCst);
                false
            }
        }
    }

    pub fn get(&self) -> Option<String> {
        self.memory.read().unwrap().clone()
    }

    pub fn is_saved(&self) -> bool {
        self.saved.load(Ordering::SeqCst)
    }

    pub async fn set(&self, token: Option<String>) -> AppResult<bool> {
        match token.filter(|t| !t.trim().is_empty()) {
            Some(token) => {
                let token_for_memory = token.clone();
                let result = tokio::task::spawn_blocking(move || -> Result<(), String> {
                    let entry = keyring::Entry::new(SERVICE, USER).map_err(|e| e.to_string())?;
                    entry.set_password(&token).map_err(|e| e.to_string())
                })
                .await
                .map_err(|e| AppError::Keyring(e.to_string()))?;
                *self.memory.write().unwrap() = Some(token_for_memory);
                match result {
                    Ok(()) => {
                        self.saved.store(true, Ordering::SeqCst);
                        Ok(true)
                    }
                    Err(_) => {
                        self.saved.store(false, Ordering::SeqCst);
                        Ok(false)
                    }
                }
            }
            None => {
                let result = tokio::task::spawn_blocking(|| -> Result<(), String> {
                    let entry = keyring::Entry::new(SERVICE, USER).map_err(|e| e.to_string())?;
                    match entry.delete_credential() {
                        Ok(()) => Ok(()),
                        Err(keyring::Error::NoEntry) => Ok(()),
                        Err(e) => Err(e.to_string()),
                    }
                })
                .await
                .map_err(|e| AppError::Keyring(e.to_string()))?;
                *self.memory.write().unwrap() = None;
                self.saved.store(false, Ordering::SeqCst);
                let _ = result;
                Ok(false)
            }
        }
    }
}
