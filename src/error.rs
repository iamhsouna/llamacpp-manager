//! Typed errors for the `llamacpp-manager` CLI.

use std::path::Path;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum Error {
    #[error("config: {0}")]
    Config(String),

    #[error("io: {0}")]
    Io(#[from] std::io::Error),

    #[error("network: {0}")]
    Network(String),

    #[error("github api: {0}")]
    Api(String),

    #[error("github api rate-limited: {0}")]
    RateLimited(String),

    #[error("http status {0}: {1}")]
    HttpStatus(u16, String),

    #[error("no {what} asset found for {tag}")]
    NoAsset { what: String, tag: String },

    #[error("archive: {0}")]
    Archive(String),

    #[error("presets: {0}")]
    Presets(String),

    #[error("service: {0}")]
    Service(String),

    #[error("not implemented on this platform: {0}")]
    Unsupported(&'static str),

    #[error("invalid input: {0}")]
    InvalidInput(String),

    #[error("not found: {0}")]
    NotFound(String),
}

impl Error {
    pub fn config(msg: impl Into<String>) -> Self {
        Self::Config(msg.into())
    }
    pub fn network(msg: impl Into<String>) -> Self {
        Self::Network(msg.into())
    }
    pub fn api(msg: impl Into<String>) -> Self {
        Self::Api(msg.into())
    }
    pub fn archive(msg: impl Into<String>) -> Self {
        Self::Archive(msg.into())
    }
    pub fn presets(msg: impl Into<String>) -> Self {
        Self::Presets(msg.into())
    }
    pub fn service(msg: impl Into<String>) -> Self {
        Self::Service(msg.into())
    }
    pub fn invalid(msg: impl Into<String>) -> Self {
        Self::InvalidInput(msg.into())
    }
    pub fn not_found(msg: impl Into<String>) -> Self {
        Self::NotFound(msg.into())
    }
}

impl From<reqwest::Error> for Error {
    fn from(e: reqwest::Error) -> Self {
        if e.is_timeout() || e.is_connect() {
            Self::network(e.to_string())
        } else if let Some(status) = e.status() {
            Self::HttpStatus(status.as_u16(), e.to_string())
        } else {
            Self::network(e.to_string())
        }
    }
}

impl From<serde_json::Error> for Error {
    fn from(e: serde_json::Error) -> Self {
        Self::Api(format!("json: {e}"))
    }
}

pub type Result<T> = std::result::Result<T, Error>;

pub fn pretty_path(p: &Path) -> String {
    if let Some(home) = directories::UserDirs::new().map(|u| u.home_dir().to_path_buf()) {
        if let Ok(s) = p.strip_prefix(&home) {
            return format!("~/{}", s.display());
        }
    }
    p.display().to_string()
}
