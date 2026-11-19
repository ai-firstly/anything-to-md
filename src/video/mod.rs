pub mod frames;
pub mod fusion;
pub mod probe;
pub mod subtitle;

use crate::config::ConverterConfig;
use crate::error::ConvertResult;
use crate::transcribe::{AutoTranscriber, TranscriptSegment};
use frames::{extract_keyframes, ocr_keyframes};
use fusion::{fuse_segments, render_video_markdown};
use probe::{VideoProbeResult, probe_video};
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use subtitle::{extract_embedded_subtitles, extract_sidecar_subtitles};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ExtractionStrategy {
    EmbeddedSubtitle,
    SidecarSubtitle,
    AudioTranscribe,
    VisualOcr,
    Hybrid,
    FullPipeline,
}

impl ExtractionStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::EmbeddedSubtitle => "embedded_subtitle",
            Self::SidecarSubtitle => "sidecar_subtitle",
            Self::AudioTranscribe => "audio_transcribe",
            Self::VisualOcr => "visual_ocr",
            Self::Hybrid => "hybrid",
            Self::FullPipeline => "full_pipeline",
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VideoExtractionResult {
    pub strategy_used: ExtractionStrategy,
    pub transcript_segments: Vec<TranscriptSegment>,
    pub frames_extracted: usize,
    pub frames_with_text: usize,
    pub audio_transcribed: bool,
    pub subtitles_extracted: bool,
    pub markdown: String,
    pub images_dir: Option<PathBuf>,
}

/// Intelligent 4-stage video content router: PROBE → DECIDE → EXTRACT → FUSE.
pub struct VideoRouter<'a> {
    config: &'a ConverterConfig,
}

impl<'a> VideoRouter<'a> {
    pub fn new(config: &'a ConverterConfig) -> Self {
        Self { config }
    }

    /// Phase 2 (DECIDE): Choose optimal extraction strategy from probe results.
    pub fn decide_strategy(probe: &VideoProbeResult) -> ExtractionStrategy {
        if probe.has_embedded_subtitle && !probe.has_visual_text {
            return ExtractionStrategy::EmbeddedSubtitle;
        }
        if probe.has_sidecar_subtitle && !probe.has_visual_text {
            return ExtractionStrategy::SidecarSubtitle;
        }
        if probe.has_audio && probe.has_visual_text {
            return ExtractionStrategy::Hybrid;
        }
        if probe.has_audio && !probe.has_visual_text {
            return ExtractionStrategy::AudioTranscribe;
        }
        if probe.has_visual_text && !probe.has_audio {
            return ExtractionStrategy::VisualOcr;
        }
        ExtractionStrategy::FullPipeline
    }

    pub fn extract(
        &self,
        video_path: &Path,
        output_dir: Option<&Path>,
        override_strategy: Option<ExtractionStrategy>,
        language: Option<&str>,
    ) -> ConvertResult<VideoExtractionResult> {
        // Phase 1: PROBE
        let probe = probe_video(video_path, self.config, 5)?;

        // Phase 2: DECIDE
        let strategy = override_strategy.unwrap_or_else(|| Self::decide_strategy(&probe));

        let mut subtitle_segments: Vec<TranscriptSegment> = Vec::new();
        let mut audio_segments: Vec<TranscriptSegment> = Vec::new();
        let mut ocr_segments: Vec<TranscriptSegment> = Vec::new();

        let temp_frames_dir = tempfile::tempdir()?;
        let mut frames_extracted = 0usize;
        let mut frames_with_text = 0usize;

        // Phase 3: EXTRACT
        let want_subtitles = matches!(
            strategy,
            ExtractionStrategy::EmbeddedSubtitle
                | ExtractionStrategy::SidecarSubtitle
                | ExtractionStrategy::Hybrid
                | ExtractionStrategy::FullPipeline
        );
        if want_subtitles {
            subtitle_segments = self.extract_all_subtitles(video_path, &probe);
        }

        let want_audio = matches!(
            strategy,
            ExtractionStrategy::AudioTranscribe
                | ExtractionStrategy::Hybrid
                | ExtractionStrategy::FullPipeline
        );
        if want_audio && probe.has_audio {
            let transcriber = AutoTranscriber::from_config(self.config);
            if transcriber.is_available() {
                if let Ok(out) = transcriber.transcribe_media(video_path, language) {
                    audio_segments = out.segments;
                }
            } else {
                tracing::debug!(
                    "No Whisper engine available for audio transcription of {}",
                    video_path.display()
                );
            }
        }

        let want_visual = matches!(
            strategy,
            ExtractionStrategy::VisualOcr
                | ExtractionStrategy::Hybrid
                | ExtractionStrategy::FullPipeline
        );
        if want_visual
            && let Ok(keyframes) = extract_keyframes(
                video_path,
                temp_frames_dir.path(),
                probe.duration_seconds,
                self.config,
            )
        {
            frames_extracted = keyframes.len();
            if !keyframes.is_empty() {
                ocr_segments = ocr_keyframes(&keyframes, self.config, 3);
                frames_with_text = ocr_segments.len();
            }
        }

        // Phase 4: FUSE
        let subtitles_extracted = !subtitle_segments.is_empty();
        let audio_transcribed = !audio_segments.is_empty();
        let transcript_segments =
            fuse_segments(audio_segments, subtitle_segments, ocr_segments, 0.80);

        let mut images_dir = None;
        if frames_with_text > 0
            && self.config.save_video_frames
            && let Some(out_dir) = output_dir
        {
            let stem = video_path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("video");
            let dst_frames = out_dir.join(format!("{stem}_frames"));
            if std::fs::create_dir_all(&dst_frames).is_ok() {
                if let Ok(entries) = std::fs::read_dir(temp_frames_dir.path()) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file()
                            && let Some(name) = p.file_name()
                        {
                            let _ = std::fs::copy(&p, dst_frames.join(name));
                        }
                    }
                }
                images_dir = Some(dst_frames);
            }
        }

        let mut result = VideoExtractionResult {
            strategy_used: strategy,
            transcript_segments,
            frames_extracted,
            frames_with_text,
            audio_transcribed,
            subtitles_extracted,
            markdown: String::new(),
            images_dir,
        };

        result.markdown = render_video_markdown(video_path, &result, &probe);
        Ok(result)
    }

    fn extract_all_subtitles(
        &self,
        video_path: &Path,
        probe: &VideoProbeResult,
    ) -> Vec<TranscriptSegment> {
        if let Ok(sidecar) = extract_sidecar_subtitles(video_path)
            && !sidecar.is_empty()
        {
            return sidecar;
        }

        for stream in &probe.subtitle_streams {
            if let Ok(embedded) = extract_embedded_subtitles(video_path, stream.index)
                && !embedded.is_empty()
            {
                return embedded;
            }
        }

        Vec::new()
    }
}
