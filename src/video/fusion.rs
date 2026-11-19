use crate::transcribe::{SegmentSource, TranscriptSegment};
use crate::video::VideoExtractionResult;
use crate::video::probe::VideoProbeResult;
use crate::video::subtitle::format_timestamp;
use similar::TextDiff;
use std::path::Path;

/// Compute normalized sequence similarity ratio in `0.0..=1.0` (analogous to Python `SequenceMatcher::ratio`).
pub fn text_similarity(a: &str, b: &str) -> f32 {
    if a.is_empty() || b.is_empty() {
        return 0.0;
    }
    let a_lower = a.to_lowercase();
    let b_lower = b.to_lowercase();
    TextDiff::from_chars(&a_lower, &b_lower).ratio()
}

fn time_overlaps(a: &TranscriptSegment, b: &TranscriptSegment, tolerance_sec: f64) -> bool {
    (a.start_time - b.start_time).abs() < tolerance_sec
}

/// Phase 4 (FUSE): Merge segments from subtitle, audio, and OCR sources with timeline alignment
/// and similarity-based deduplication. Priority: Subtitle > Audio > OCR.
pub fn fuse_segments(
    audio_segments: Vec<TranscriptSegment>,
    subtitle_segments: Vec<TranscriptSegment>,
    ocr_segments: Vec<TranscriptSegment>,
    similarity_threshold: f32,
) -> Vec<TranscriptSegment> {
    let mut fused: Vec<TranscriptSegment> = Vec::new();

    // 1. Subtitles have highest priority.
    for seg in &subtitle_segments {
        fused.push(seg.clone());
    }

    // 2. Audio transcription segments that do not duplicate subtitle cues.
    for seg in audio_segments {
        let is_dup = subtitle_segments.iter().any(|sub| {
            time_overlaps(&seg, sub, 2.0)
                && text_similarity(&seg.text, &sub.text) > similarity_threshold
        });
        if !is_dup {
            fused.push(seg);
        }
    }

    // 3. OCR segments that do not duplicate existing subtitle/audio or immediately preceding OCR text.
    for seg in ocr_segments {
        let is_dup = fused.iter().any(|existing| {
            let tolerance = if existing.source == SegmentSource::Ocr {
                10.0
            } else {
                2.0
            };
            time_overlaps(&seg, existing, tolerance)
                && text_similarity(&seg.text, &existing.text) > similarity_threshold
        });
        if !is_dup {
            fused.push(seg);
        }
    }

    fused.sort_by(|a, b| {
        a.start_time
            .partial_cmp(&b.start_time)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    fused
}

/// Render a structured Markdown transcript document from fused video extraction results.
pub fn render_video_markdown(
    video_path: &Path,
    result: &VideoExtractionResult,
    probe: &VideoProbeResult,
) -> String {
    let stem = video_path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("video");
    let file_name = video_path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("video");

    let mut lines = vec![
        format!("# Video Transcript: {stem}"),
        String::new(),
        "## Metadata".into(),
        String::new(),
        format!("- **Source**: `{file_name}`"),
        format!(
            "- **Duration**: {}",
            format_timestamp(probe.duration_seconds)
        ),
        format!("- **Strategy**: `{}`", result.strategy_used.as_str()),
        format!("- **Audio transcribed**: {}", result.audio_transcribed),
        format!("- **Subtitles extracted**: {}", result.subtitles_extracted),
        format!("- **Frames analyzed**: {}", result.frames_extracted),
        format!("- **Frames with text**: {}", result.frames_with_text),
        String::new(),
    ];

    if !result.transcript_segments.is_empty() {
        lines.push("## Transcript".into());
        lines.push(String::new());

        let mut current_source: Option<SegmentSource> = None;
        for seg in &result.transcript_segments {
            if current_source != Some(seg.source) {
                current_source = Some(seg.source);
                lines.push(format!("### {}", seg.source.display_heading()));
                lines.push(String::new());
            }
            lines.push(format!(
                "- [{}] {}",
                format_timestamp(seg.start_time),
                seg.text
            ));
        }
        lines.push(String::new());
    }

    if let Some(dir) = &result.images_dir
        && let Some(name) = dir.file_name().and_then(|n| n.to_str())
    {
        lines.push("## Extracted Frames".into());
        lines.push(String::new());
        lines.push(format!("Frames saved to: `{name}/`"));
        lines.push(String::new());
    }

    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn fuses_with_priority_and_dedup() {
        let sub = vec![TranscriptSegment {
            start_time: 1.0,
            end_time: 3.0,
            text: "Hello everyone welcome to the demo".into(),
            source: SegmentSource::Subtitle,
            confidence: 1.0,
        }];
        let audio = vec![
            TranscriptSegment {
                start_time: 1.2,
                end_time: 3.1,
                text: "hello everyone welcome to the demo".into(),
                source: SegmentSource::Audio,
                confidence: 0.95,
            },
            TranscriptSegment {
                start_time: 10.0,
                end_time: 12.0,
                text: "Unique audio segment".into(),
                source: SegmentSource::Audio,
                confidence: 0.95,
            },
        ];
        let ocr = vec![TranscriptSegment {
            start_time: 5.0,
            end_time: 6.0,
            text: "Slide Title: Rust Architecture".into(),
            source: SegmentSource::Ocr,
            confidence: 0.9,
        }];

        let fused = fuse_segments(audio, sub, ocr, 0.8);
        assert_eq!(fused.len(), 3);
        assert_eq!(fused[0].source, SegmentSource::Subtitle);
        assert_eq!(fused[1].source, SegmentSource::Ocr);
        assert_eq!(fused[2].source, SegmentSource::Audio);
    }
}
