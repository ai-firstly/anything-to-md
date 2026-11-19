use crate::config::{ConverterConfig, find_in_path};
use crate::error::{ConvertError, ConvertResult};
use crate::ocr::AutoOcr;
use crate::video::subtitle::find_sidecar_subtitle;
use serde::{Deserialize, Serialize};
use std::path::Path;
use std::process::Command;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MediaStreamInfo {
    pub index: usize,
    pub codec_type: String,
    pub codec_name: String,
    pub language: String,
}

/// Phase 1 (PROBE) output summarizing a video's audio, subtitle, and on-screen text signals.
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct VideoProbeResult {
    pub has_audio: bool,
    pub has_embedded_subtitle: bool,
    pub has_sidecar_subtitle: bool,
    pub has_visual_text: bool,
    pub duration_seconds: f64,
    pub subtitle_streams: Vec<MediaStreamInfo>,
    pub audio_streams: Vec<MediaStreamInfo>,
    pub sample_text_detected: String,
}

#[derive(Debug, Deserialize)]
struct FfprobeOutput {
    #[serde(default)]
    streams: Vec<FfprobeStream>,
    format: Option<FfprobeFormat>,
}

#[derive(Debug, Deserialize)]
struct FfprobeStream {
    index: Option<usize>,
    codec_type: Option<String>,
    codec_name: Option<String>,
    tags: Option<FfprobeTags>,
}

#[derive(Debug, Deserialize)]
struct FfprobeTags {
    language: Option<String>,
}

#[derive(Debug, Deserialize)]
struct FfprobeFormat {
    duration: Option<String>,
}

/// Probe a video file using `ffprobe`, sidecar file check, and 5-frame quick OCR sampling.
pub fn probe_video(
    video_path: &Path,
    config: &ConverterConfig,
    sample_frames: usize,
) -> ConvertResult<VideoProbeResult> {
    let mut result = VideoProbeResult::default();

    if let Some(ffprobe) = find_in_path("ffprobe") {
        let output = Command::new(ffprobe)
            .args([
                "-v",
                "error",
                "-show_streams",
                "-show_format",
                "-print_format",
                "json",
            ])
            .arg(video_path)
            .output()?;

        if output.status.success()
            && let Ok(parsed) = serde_json::from_slice::<FfprobeOutput>(&output.stdout)
        {
            for stream in parsed.streams {
                let codec_type = stream.codec_type.unwrap_or_default();
                let info = MediaStreamInfo {
                    index: stream.index.unwrap_or(0),
                    codec_type: codec_type.clone(),
                    codec_name: stream.codec_name.unwrap_or_else(|| "unknown".into()),
                    language: stream
                        .tags
                        .and_then(|t| t.language)
                        .unwrap_or_else(|| "und".into()),
                };
                match codec_type.as_str() {
                    "audio" => {
                        result.has_audio = true;
                        result.audio_streams.push(info);
                    }
                    "subtitle" => {
                        result.has_embedded_subtitle = true;
                        result.subtitle_streams.push(info);
                    }
                    _ => {}
                }
            }

            if let Some(dur) = parsed
                .format
                .and_then(|f| f.duration)
                .and_then(|d| d.parse::<f64>().ok())
            {
                result.duration_seconds = dur;
            }
        }
    } else {
        return Err(ConvertError::MissingTool("ffprobe".into()));
    }

    result.has_sidecar_subtitle = find_sidecar_subtitle(video_path).is_some();

    // Sample a few evenly distributed frames to detect whether on-screen text is present.
    if result.duration_seconds > 0.0 && sample_frames > 0 {
        let ocr = AutoOcr::from_config(config);
        if ocr.is_available()
            && let Ok(sample_text) =
                sample_frame_ocr(video_path, result.duration_seconds, sample_frames, &ocr)
        {
            result.has_visual_text = sample_text.trim().chars().count() > 10;
            result.sample_text_detected = sample_text;
        }
    }

    Ok(result)
}

fn sample_frame_ocr(
    video_path: &Path,
    duration: f64,
    num_samples: usize,
    ocr: &AutoOcr,
) -> ConvertResult<String> {
    let ffmpeg =
        find_in_path("ffmpeg").ok_or_else(|| ConvertError::MissingTool("ffmpeg".into()))?;
    let temp_dir = tempfile::tempdir()?;
    let mut collected = Vec::new();

    for i in 0..num_samples {
        let ts = duration * ((i + 1) as f64) / ((num_samples + 1) as f64);
        let frame_path = temp_dir.path().join(format!("probe_{i:03}.jpg"));

        let status = Command::new(&ffmpeg)
            .args(["-y", "-v", "error", "-ss", &format!("{ts:.3}"), "-i"])
            .arg(video_path)
            .args(["-vframes", "1", "-q:v", "2"])
            .arg(&frame_path)
            .status();

        if let Ok(st) = status
            && st.success()
            && frame_path.is_file()
            && let Ok(out) = ocr.recognize(&frame_path)
        {
            for line in out.text.lines() {
                let trimmed = line.trim();
                if trimmed.chars().count() > 2 {
                    collected.push(trimmed.to_string());
                }
            }
        }
    }

    collected.truncate(12);
    Ok(collected.join(" "))
}
