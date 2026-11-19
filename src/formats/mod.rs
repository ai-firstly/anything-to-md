pub mod audio;
pub mod data;
pub mod image;
pub mod office;
pub mod pdf;
pub mod web;
pub mod youtube;

use std::path::Path;

/// Canonical classification of input file formats.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FormatKind {
    Pdf,
    Docx,
    Pptx,
    Spreadsheet,
    OdfDocument,
    Html,
    Epub,
    Csv,
    Tsv,
    Json,
    Xml,
    Ipynb,
    Subtitle,
    Rtf,
    Image,
    Audio,
    Video,
    TextOrCode,
    Unsupported,
}

impl FormatKind {
    pub fn from_path(path: &Path) -> Self {
        let ext = path
            .extension()
            .and_then(|e| e.to_str())
            .unwrap_or("")
            .to_lowercase();

        match ext.as_str() {
            "pdf" => Self::Pdf,
            "docx" => Self::Docx,
            "pptx" => Self::Pptx,
            "xlsx" | "xlsm" | "xls" | "xlsb" | "ods" => Self::Spreadsheet,
            "odt" | "odp" => Self::OdfDocument,
            "html" | "htm" | "xhtml" => Self::Html,
            "epub" => Self::Epub,
            "csv" => Self::Csv,
            "tsv" => Self::Tsv,
            "json" => Self::Json,
            "xml" | "rss" | "atom" => Self::Xml,
            "ipynb" => Self::Ipynb,
            "srt" | "vtt" => Self::Subtitle,
            "rtf" => Self::Rtf,
            "png" | "jpg" | "jpeg" | "gif" | "bmp" | "tiff" | "tif" | "webp" => Self::Image,
            "mp3" | "wav" | "m4a" | "flac" | "ogg" | "aac" | "opus" | "wma" => Self::Audio,
            "mp4" | "mkv" | "avi" | "mov" | "webm" | "wmv" | "m4v" | "flv" => Self::Video,
            "md" | "markdown" | "txt" | "rst" | "yaml" | "yml" | "toml" | "rs" | "py" | "js"
            | "ts" | "tsx" | "jsx" | "go" | "java" | "c" | "cpp" | "h" | "hpp" | "rb" | "php"
            | "swift" | "kt" | "sh" | "bash" | "zsh" | "sql" => Self::TextOrCode,
            _ => Self::Unsupported,
        }
    }
}

/// Extensions skipped by default during recursive directory batch conversion
/// (already plain text/markdown/code or non-convertible system binaries).
pub fn is_default_batch_skip_extension(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return true;
    };
    matches!(
        ext.to_lowercase().as_str(),
        "md" | "markdown"
            | "txt"
            | "rst"
            | "json"
            | "xml"
            | "yaml"
            | "yml"
            | "toml"
            | "ini"
            | "cfg"
            | "conf"
            | "lock"
            | "sum"
            | "py"
            | "js"
            | "ts"
            | "tsx"
            | "jsx"
            | "java"
            | "c"
            | "cpp"
            | "h"
            | "hpp"
            | "go"
            | "rs"
            | "rb"
            | "php"
            | "swift"
            | "kt"
            | "exe"
            | "dll"
            | "so"
            | "dylib"
            | "bin"
            | "o"
            | "a"
            | "zip"
            | "tar"
            | "gz"
            | "rar"
            | "7z"
            | "db"
            | "sqlite"
            | "sqlite3"
    )
}
