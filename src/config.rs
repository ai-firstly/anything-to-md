use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};

/// Runtime configuration for `AnythingToMd`.
#[derive(Debug, Clone)]
pub struct ConverterConfig {
    /// Emit progress / diagnostic messages to stderr.
    pub verbose: bool,
    /// Additional glob patterns to ignore during directory batch conversion.
    pub skip_patterns: Vec<String>,
    /// Maximum worker threads for directory batch conversion (0 = auto).
    pub jobs: usize,
    /// Allow calling external `mineru` CLI for PDFs when installed.
    pub enable_mineru: bool,
    /// Allow calling external `yt-dlp` CLI as YouTube fallback when installed.
    pub enable_yt_dlp: bool,
    /// Preferred subtitle / transcription languages in priority order.
    pub preferred_languages: Vec<String>,
    /// Optional path to a GGML Whisper model file (used by `whisper-rs` or `whisper-cli`).
    pub whisper_model_path: Option<PathBuf>,
    /// Optional directory containing PaddleOCR ONNX models (`det.onnx`, `rec.onnx`, `dict.txt`).
    pub ocr_model_dir: Option<PathBuf>,
    /// Maximum rows rendered per spreadsheet sheet (prevents giant output explosions).
    pub max_spreadsheet_rows: usize,
    /// Maximum keyframes to extract & OCR per video.
    pub max_video_frames: usize,
    /// Scene change detection threshold for `ffmpeg` (`0.0..1.0`, default `0.3`).
    pub video_scene_threshold: f32,
    /// Perceptual hash Hamming distance threshold below which frames are considered duplicates.
    pub frame_dedup_distance: u32,
    /// Save extracted video keyframes that contain OCR text to `<stem>_frames/`.
    pub save_video_frames: bool,
}

impl Default for ConverterConfig {
    fn default() -> Self {
        let whisper_model_path = std::env::var("ANYTHING_TO_MD_WHISPER_MODEL")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);
        let ocr_model_dir = std::env::var("ANYTHING_TO_MD_OCR_MODELS")
            .ok()
            .filter(|s| !s.is_empty())
            .map(PathBuf::from);

        Self {
            verbose: false,
            skip_patterns: Vec::new(),
            jobs: 0,
            enable_mineru: true,
            enable_yt_dlp: true,
            preferred_languages: vec![
                "zh-Hans".into(),
                "zh-Hant".into(),
                "zh-CN".into(),
                "zh".into(),
                "en".into(),
            ],
            whisper_model_path,
            ocr_model_dir,
            max_spreadsheet_rows: 500,
            max_video_frames: 150,
            video_scene_threshold: 0.30,
            frame_dedup_distance: 8,
            save_video_frames: true,
        }
    }
}

/// Snapshot of compiled Cargo features and detected external tools on this machine.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct BackendStatus {
    pub version: String,
    pub compiled_features: CompiledFeatures,
    pub external_tools: ExternalTools,
    pub env_paths: EnvModelPaths,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CompiledFeatures {
    pub pure_rust_documents: bool,
    pub ocr_onnx: bool,
    pub whisper_native: bool,
    pub mcp_server: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ExternalTools {
    pub ffmpeg: Option<String>,
    pub ffprobe: Option<String>,
    pub mineru: Option<String>,
    pub tesseract: Option<String>,
    pub yt_dlp: Option<String>,
    pub whisper_cli: Option<String>,
    pub pdftoppm: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EnvModelPaths {
    pub whisper_model: Option<String>,
    pub ocr_model_dir: Option<String>,
}

impl BackendStatus {
    pub fn detect(config: &ConverterConfig) -> Self {
        Self {
            version: env!("CARGO_PKG_VERSION").to_string(),
            compiled_features: CompiledFeatures {
                pure_rust_documents: true,
                ocr_onnx: cfg!(feature = "ocr-onnx"),
                whisper_native: cfg!(feature = "whisper"),
                mcp_server: true,
            },
            external_tools: ExternalTools {
                ffmpeg: find_in_path("ffmpeg").map(|p| p.display().to_string()),
                ffprobe: find_in_path("ffprobe").map(|p| p.display().to_string()),
                mineru: find_in_path("mineru").map(|p| p.display().to_string()),
                tesseract: find_in_path("tesseract").map(|p| p.display().to_string()),
                yt_dlp: find_in_path("yt-dlp").map(|p| p.display().to_string()),
                whisper_cli: find_first_in_path(&["whisper-cli", "whisper-cpp", "whisper"])
                    .map(|p| p.display().to_string()),
                pdftoppm: find_in_path("pdftoppm").map(|p| p.display().to_string()),
            },
            env_paths: EnvModelPaths {
                whisper_model: config
                    .whisper_model_path
                    .as_ref()
                    .map(|p| p.display().to_string()),
                ocr_model_dir: config
                    .ocr_model_dir
                    .as_ref()
                    .map(|p| p.display().to_string()),
            },
        }
    }
}

/// Locate an executable by name in `PATH` (cross-platform without extra crate dependencies).
pub fn find_in_path(binary: &str) -> Option<PathBuf> {
    let path_var = std::env::var_os("PATH")?;
    for dir in std::env::split_paths(&path_var) {
        let candidate = dir.join(binary);
        if is_executable(&candidate) {
            return Some(candidate);
        }
        #[cfg(windows)]
        {
            for ext in ["exe", "cmd", "bat"] {
                let with_ext = dir.join(format!("{binary}.{ext}"));
                if is_executable(&with_ext) {
                    return Some(with_ext);
                }
            }
        }
    }
    None
}

pub fn find_first_in_path(names: &[&str]) -> Option<PathBuf> {
    names.iter().find_map(|name| find_in_path(name))
}

fn is_executable(path: &Path) -> bool {
    if !path.is_file() {
        return false;
    }
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::metadata(path)
            .map(|m| m.permissions().mode() & 0o111 != 0)
            .unwrap_or(false)
    }
    #[cfg(not(unix))]
    {
        true
    }
}
