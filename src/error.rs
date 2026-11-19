use std::path::PathBuf;
use thiserror::Error;

#[derive(Debug, Error)]
pub enum ConvertError {
    #[error("Source path not found: {0}")]
    NotFound(PathBuf),

    #[error("Unsupported file format: {0}")]
    UnsupportedFormat(String),

    #[error("No content could be extracted from {path}: {reason}")]
    EmptyContent { path: PathBuf, reason: String },

    #[error("External tool '{tool}' failed: {message}")]
    ExternalTool { tool: String, message: String },

    #[error("Required external tool not found in PATH: {0}")]
    MissingTool(String),

    #[error("Invalid URL: {0}")]
    InvalidUrl(String),

    #[error("Network request failed: {0}")]
    Network(String),

    #[error("Parse error ({format}): {message}")]
    Parse { format: String, message: String },

    #[error("IO error: {0}")]
    Io(#[from] std::io::Error),
}

pub type ConvertResult<T> = Result<T, ConvertError>;
