use serde::{Deserialize, Serialize};
use std::path::PathBuf;

/// Result of converting a single file or URL to Markdown.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConversionResult {
    pub source_path: String,
    pub target_path: Option<PathBuf>,
    pub success: bool,
    pub engine: Option<String>,
    pub markdown: Option<String>,
    pub error: Option<String>,
    pub skipped: bool,
    pub skip_reason: Option<String>,
    pub duration_ms: u64,
}

impl ConversionResult {
    pub fn ok(
        source: impl Into<String>,
        target: Option<PathBuf>,
        engine: impl Into<String>,
        markdown: String,
        duration_ms: u64,
    ) -> Self {
        Self {
            source_path: source.into(),
            target_path: target,
            success: true,
            engine: Some(engine.into()),
            markdown: Some(markdown),
            error: None,
            skipped: false,
            skip_reason: None,
            duration_ms,
        }
    }

    pub fn fail(
        source: impl Into<String>,
        target: Option<PathBuf>,
        error: impl Into<String>,
        duration_ms: u64,
    ) -> Self {
        Self {
            source_path: source.into(),
            target_path: target,
            success: false,
            engine: None,
            markdown: None,
            error: Some(error.into()),
            skipped: false,
            skip_reason: None,
            duration_ms,
        }
    }

    pub fn skipped(source: impl Into<String>, reason: impl Into<String>) -> Self {
        Self {
            source_path: source.into(),
            target_path: None,
            success: false,
            engine: None,
            markdown: None,
            error: None,
            skipped: true,
            skip_reason: Some(reason.into()),
            duration_ms: 0,
        }
    }
}

/// Summary of a batch directory conversion.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BatchResult {
    pub source_dir: PathBuf,
    pub target_dir: PathBuf,
    pub total_files: usize,
    pub converted: usize,
    pub skipped: usize,
    pub failed: usize,
    pub duration_ms: u64,
    pub results: Vec<ConversionResult>,
}

impl BatchResult {
    pub fn success_rate(&self) -> f64 {
        if self.total_files == 0 {
            0.0
        } else {
            (self.converted as f64 / self.total_files as f64) * 100.0
        }
    }
}

/// Categorized list of supported input formats.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SupportedFormats {
    pub documents: Vec<String>,
    pub web: Vec<String>,
    pub ebooks: Vec<String>,
    pub data: Vec<String>,
    pub images: Vec<String>,
    pub audio: Vec<String>,
    pub video: Vec<String>,
    pub code: Vec<String>,
    pub other: Vec<String>,
    pub urls: Vec<String>,
}

impl Default for SupportedFormats {
    fn default() -> Self {
        Self {
            documents: vec![
                ".pdf", ".docx", ".xlsx", ".xlsm", ".xls", ".xlsb", ".pptx", ".odt", ".ods", ".odp",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            web: vec![".html", ".htm", ".xhtml", ".rss", ".atom"]
                .into_iter()
                .map(String::from)
                .collect(),
            ebooks: vec![".epub"].into_iter().map(String::from).collect(),
            data: vec![".csv", ".tsv", ".json", ".xml", ".yaml", ".yml", ".toml"]
                .into_iter()
                .map(String::from)
                .collect(),
            images: vec![
                ".png", ".jpg", ".jpeg", ".gif", ".bmp", ".tiff", ".tif", ".webp",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            audio: vec![
                ".mp3", ".wav", ".m4a", ".flac", ".ogg", ".aac", ".opus", ".wma",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            video: vec![
                ".mp4", ".mkv", ".avi", ".mov", ".webm", ".wmv", ".m4v", ".flv",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            code: vec![
                ".rs", ".py", ".js", ".ts", ".tsx", ".jsx", ".go", ".java", ".c", ".cpp", ".h",
                ".hpp", ".rb", ".php", ".swift", ".kt", ".sh", ".sql",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            other: vec![
                ".txt",
                ".md",
                ".markdown",
                ".rst",
                ".ipynb",
                ".srt",
                ".vtt",
                ".rtf",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
            urls: vec![
                "https://youtube.com/watch?v=...",
                "https://youtu.be/...",
                "https://...",
            ]
            .into_iter()
            .map(String::from)
            .collect(),
        }
    }
}
