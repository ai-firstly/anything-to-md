use crate::config::{ConverterConfig, find_first_in_path, find_in_path};
use crate::error::{ConvertError, ConvertResult};
use crate::video::subtitle::parse_subtitle_str;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::process::Command;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SegmentSource {
    Subtitle,
    Audio,
    Ocr,
}

impl SegmentSource {
    pub fn display_heading(self) -> &'static str {
        match self {
            Self::Subtitle => "Subtitles",
            Self::Audio => "Audio Transcription",
            Self::Ocr => "On-Screen Text (OCR)",
        }
    }
}

/// A timestamped segment of extracted text (from subtitle track, audio ASR, or frame OCR).
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct TranscriptSegment {
    pub start_time: f64,
    pub end_time: f64,
    pub text: String,
    pub source: SegmentSource,
    pub confidence: f32,
}

#[derive(Debug, Clone)]
pub struct TranscribeOutput {
    pub segments: Vec<TranscriptSegment>,
    pub engine: String,
}

/// Extract audio track from any media file into 16kHz mono PCM WAV via `ffmpeg`.
pub fn extract_audio_to_wav_16k(source: &Path, wav_out: &Path) -> ConvertResult<()> {
    let ffmpeg =
        find_in_path("ffmpeg").ok_or_else(|| ConvertError::MissingTool("ffmpeg".into()))?;
    let output = Command::new(ffmpeg)
        .args(["-y", "-v", "error", "-i"])
        .arg(source)
        .args(["-vn", "-ac", "1", "-ar", "16000", "-c:a", "pcm_s16le"])
        .arg(wav_out)
        .output()?;

    if !output.status.success() || !wav_out.is_file() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ConvertError::ExternalTool {
            tool: "ffmpeg".into(),
            message: format!("failed to extract 16kHz WAV audio: {}", stderr.trim()),
        });
    }
    Ok(())
}

/// Optional native in-process Whisper backend via `whisper-rs` (whisper.cpp).
#[cfg(feature = "whisper")]
pub struct WhisperRsTranscriber {
    model_path: PathBuf,
}

#[cfg(feature = "whisper")]
impl WhisperRsTranscriber {
    pub fn new(model_path: PathBuf) -> Self {
        Self { model_path }
    }

    pub fn is_available(&self) -> bool {
        self.model_path.is_file()
    }

    pub fn transcribe_wav_16k(
        &self,
        wav_path: &Path,
        language: Option<&str>,
    ) -> ConvertResult<Vec<TranscriptSegment>> {
        use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

        let mut reader = hound::WavReader::open(wav_path).map_err(|e| ConvertError::Parse {
            format: "wav".into(),
            message: e.to_string(),
        })?;

        let samples_i16: Vec<i16> = reader
            .samples::<i16>()
            .collect::<Result<Vec<_>, _>>()
            .map_err(|e| ConvertError::Parse {
                format: "wav".into(),
                message: e.to_string(),
            })?;

        let mut samples_f32 = vec![0.0f32; samples_i16.len()];
        whisper_rs::convert_integer_to_float_audio(&samples_i16, &mut samples_f32).map_err(
            |e| ConvertError::ExternalTool {
                tool: "whisper-rs".into(),
                message: e.to_string(),
            },
        )?;

        let ctx = WhisperContext::new_with_params(
            self.model_path.to_string_lossy().as_ref(),
            WhisperContextParameters::default(),
        )
        .map_err(|e| ConvertError::ExternalTool {
            tool: "whisper-rs".into(),
            message: format!("failed to load Whisper model: {e}"),
        })?;

        let mut state = ctx.create_state().map_err(|e| ConvertError::ExternalTool {
            tool: "whisper-rs".into(),
            message: e.to_string(),
        })?;

        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        if let Some(lang) = language {
            params.set_language(Some(lang));
        }

        state
            .full(params, &samples_f32)
            .map_err(|e| ConvertError::ExternalTool {
                tool: "whisper-rs".into(),
                message: format!("whisper inference failed: {e}"),
            })?;

        let mut segments = Vec::new();
        for seg in state.as_iter() {
            let text = seg.to_str_lossy().unwrap_or_default().trim().to_string();
            if text.is_empty() {
                continue;
            }
            // whisper.cpp timestamps are in centiseconds (10ms units)
            let start_time = seg.start_timestamp() as f64 / 100.0;
            let end_time = seg.end_timestamp() as f64 / 100.0;
            segments.push(TranscriptSegment {
                start_time,
                end_time,
                text,
                source: SegmentSource::Audio,
                confidence: 1.0,
            });
        }
        Ok(segments)
    }
}

/// External CLI Whisper fallback (`whisper-cli`, `whisper-cpp`, or Python `whisper`).
pub struct WhisperCliTranscriber {
    binary: Option<PathBuf>,
    model_path: Option<PathBuf>,
}

impl WhisperCliTranscriber {
    pub fn from_config(config: &ConverterConfig) -> Self {
        Self {
            binary: find_first_in_path(&["whisper-cli", "whisper-cpp", "whisper"]),
            model_path: config.whisper_model_path.clone(),
        }
    }

    pub fn is_available(&self) -> bool {
        let Some(bin) = &self.binary else {
            return false;
        };
        let name = bin.file_name().and_then(|n| n.to_str()).unwrap_or_default();
        if name.contains("whisper-cli") || name.contains("whisper-cpp") {
            self.model_path.as_ref().is_some_and(|p| p.is_file())
        } else {
            true
        }
    }

    pub fn transcribe_wav_16k(
        &self,
        wav_path: &Path,
        language: Option<&str>,
    ) -> ConvertResult<Vec<TranscriptSegment>> {
        let Some(binary) = &self.binary else {
            return Err(ConvertError::MissingTool("whisper-cli / whisper".into()));
        };

        let temp_dir = tempfile::tempdir()?;
        let bin_name = binary
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or_default();

        if bin_name.contains("whisper-cli") || bin_name.contains("whisper-cpp") {
            let model = self
                .model_path
                .as_ref()
                .ok_or_else(|| ConvertError::ExternalTool {
                    tool: bin_name.into(),
                    message: "ANYTHING_TO_MD_WHISPER_MODEL must be set to a GGML .bin model path"
                        .into(),
                })?;
            let out_base = temp_dir.path().join("transcript");
            let mut cmd = Command::new(binary);
            cmd.arg("-m")
                .arg(model)
                .arg("-f")
                .arg(wav_path)
                .arg("-osrt")
                .arg("-of")
                .arg(&out_base);
            if let Some(lang) = language {
                cmd.args(["-l", lang]);
            }
            let output = cmd.output()?;
            if !output.status.success() {
                return Err(ConvertError::ExternalTool {
                    tool: bin_name.into(),
                    message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
                });
            }
            let srt_path = temp_dir.path().join("transcript.srt");
            let content = std::fs::read_to_string(&srt_path)?;
            let mut segs = parse_subtitle_str(&content);
            for s in &mut segs {
                s.source = SegmentSource::Audio;
            }
            Ok(segs)
        } else {
            // Standard OpenAI whisper CLI
            let mut cmd = Command::new(binary);
            cmd.arg(wav_path)
                .args(["--output_format", "srt", "--output_dir"])
                .arg(temp_dir.path());
            if let Some(lang) = language {
                cmd.args(["--language", lang]);
            }
            let output = cmd.output()?;
            if !output.status.success() {
                return Err(ConvertError::ExternalTool {
                    tool: bin_name.into(),
                    message: String::from_utf8_lossy(&output.stderr).trim().to_string(),
                });
            }
            let stem = wav_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("audio");
            let srt_path = temp_dir.path().join(format!("{stem}.srt"));
            let content = std::fs::read_to_string(&srt_path)?;
            let mut segs = parse_subtitle_str(&content);
            for s in &mut segs {
                s.source = SegmentSource::Audio;
            }
            Ok(segs)
        }
    }
}

/// Automatic audio transcription dispatcher:
/// 1. Native `whisper-rs` (if compiled with `--features whisper` & model configured)
/// 2. External `whisper-cli` / `whisper-cpp` / `whisper`
pub struct AutoTranscriber {
    #[cfg(feature = "whisper")]
    native: Option<WhisperRsTranscriber>,
    cli: WhisperCliTranscriber,
}

impl AutoTranscriber {
    pub fn from_config(config: &ConverterConfig) -> Self {
        #[cfg(feature = "whisper")]
        let native = config
            .whisper_model_path
            .clone()
            .map(WhisperRsTranscriber::new);

        Self {
            #[cfg(feature = "whisper")]
            native,
            cli: WhisperCliTranscriber::from_config(config),
        }
    }

    pub fn is_available(&self) -> bool {
        #[cfg(feature = "whisper")]
        if self
            .native
            .as_ref()
            .is_some_and(WhisperRsTranscriber::is_available)
        {
            return true;
        }
        self.cli.is_available()
    }

    /// Transcribe any audio/video file by normalizing it to 16kHz mono WAV first.
    pub fn transcribe_media(
        &self,
        media_path: &Path,
        language: Option<&str>,
    ) -> ConvertResult<TranscribeOutput> {
        if !self.is_available() {
            return Err(ConvertError::MissingTool(
                "Whisper engine (build with `--features whisper` + set ANYTHING_TO_MD_WHISPER_MODEL, or install `whisper-cli`)"
                    .into(),
            ));
        }

        let temp_dir = tempfile::tempdir()?;
        let wav_path = temp_dir.path().join("audio_16k.wav");
        extract_audio_to_wav_16k(media_path, &wav_path)?;

        #[cfg(feature = "whisper")]
        if let Some(native) = &self.native
            && native.is_available()
        {
            match native.transcribe_wav_16k(&wav_path, language) {
                Ok(segments) => {
                    return Ok(TranscribeOutput {
                        segments,
                        engine: "whisper-rs (native)".into(),
                    });
                }
                Err(err) => {
                    tracing::warn!("whisper-rs failed, falling back to CLI: {err}");
                }
            }
        }

        let segments = self.cli.transcribe_wav_16k(&wav_path, language)?;
        Ok(TranscribeOutput {
            segments,
            engine: "whisper-cli".into(),
        })
    }
}
