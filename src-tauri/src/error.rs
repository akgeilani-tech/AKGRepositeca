use std::fmt;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("URL inválida: {0}")]
    InvalidUrl(String),
    #[error("El repositorio ya existe en la biblioteca")]
    Duplicate,
    #[error("Repositorio no encontrado o privado: {0}")]
    GithubNotFound(String),
    #[error("Error de autenticación con GitHub: {0}")]
    GithubAuth(String),
    #[error("Límite de peticiones de GitHub alcanzado{0}")]
    RateLimit(String),
    #[error("Error de red: {0}")]
    Network(String),
    #[error("Error de disco: {0}")]
    Io(String),
    #[error("ZIP inválido: {0}")]
    Zip(String),
    #[error("Ruta no permitida: {0}")]
    Path(String),
    #[error("Error de base de datos: {0}")]
    Db(String),
    #[error("Llavero no disponible: {0}")]
    Keyring(String),
    #[error("Error del demonio: {0}")]
    Daemon(String),
    #[error("Error de notificación: {0}")]
    Notification(String),
    #[error("Operación cancelada")]
    Cancelled,
    #[error("Conflicto: {0}")]
    Conflict(String),
    #[error("El destino ya existe y no es un snapshot de este repositorio: {0}")]
    TargetExists(String),
    #[error("El repositorio no tiene una instantánea local")]
    NotDownloaded,
    #[error("No hay ninguna biblioteca abierta")]
    NoLibraryOpen,
    #[error("No se encontró la biblioteca: {0}")]
    LibraryNotFound(String),
    #[error("Ya existe una biblioteca en: {0}")]
    LibraryExists(String),
    #[error("Error de exportación: {0}")]
    Export(String),
    #[error("Error interno: {0}")]
    Internal(String),
}

pub type AppResult<T> = Result<T, AppError>;

impl From<std::io::Error> for AppError {
    fn from(e: std::io::Error) -> Self {
        AppError::Io(e.to_string())
    }
}

impl From<rusqlite::Error> for AppError {
    fn from(e: rusqlite::Error) -> Self {
        AppError::Db(e.to_string())
    }
}

impl From<zip::result::ZipError> for AppError {
    fn from(e: zip::result::ZipError) -> Self {
        AppError::Zip(e.to_string())
    }
}

impl From<reqwest::Error> for AppError {
    fn from(e: reqwest::Error) -> Self {
        AppError::Network(e.to_string())
    }
}

impl From<serde_json::Error> for AppError {
    fn from(e: serde_json::Error) -> Self {
        AppError::Internal(e.to_string())
    }
}

impl From<url::ParseError> for AppError {
    fn from(e: url::ParseError) -> Self {
        AppError::InvalidUrl(e.to_string())
    }
}

pub struct Redacted<'a>(pub &'a str);

impl fmt::Debug for Redacted<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.0.is_empty() {
            write!(f, "<vacío>")
        } else {
            write!(f, "<redactado:{}>", self.0.len())
        }
    }
}
