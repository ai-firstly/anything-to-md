//! # Anything-to-MD (Rust)
//!
//! Convert local documents, media files, directories, and web/YouTube URLs
//! into clean, LLM-ready Markdown.
//!
//! Follows the Plan A hybrid Rust architecture:
//! - Pure-Rust document, spreadsheet, presentation, eBook, HTML, data, and text PDF engines
//! - Parallel directory batch conversion via `rayon`
//! - 4-phase Video Intelligent Router (PROBE → DECIDE → EXTRACT → FUSE)
//! - Official Rust MCP server via `rmcp`
//! - Optional in-process AI inference via Cargo features (`ocr-onnx`, `whisper`)
//! - Zero-config detection of optional external tools (`ffmpeg`, `mineru`, `tesseract`, `yt-dlp`, `whisper-cli`)

pub mod cli;
pub mod config;
pub mod converter;
pub mod error;
pub mod formats;
pub mod mcp;
pub mod ocr;
pub mod report;
pub mod transcribe;
pub mod types;
pub mod video;

pub use config::{BackendStatus, ConverterConfig};
pub use converter::AnythingToMd;
pub use error::{ConvertError, ConvertResult};
pub use types::{BatchResult, ConversionResult, SupportedFormats};
pub use video::{ExtractionStrategy, VideoExtractionResult, VideoRouter};
