use crate::config::find_in_path;
use crate::error::{ConvertError, ConvertResult};
use crate::transcribe::{SegmentSource, TranscriptSegment};
use std::path::Path;
use std::process::Command;

/// Format seconds as `HH:MM:SS`.
pub fn format_timestamp(seconds: f64) -> String {
    let total = seconds.max(0.0).floor() as u64;
    let h = total / 3600;
    let m = (total % 3600) / 60;
    let s = total % 60;
    format!("{h:02}:{m:02}:{s:02}")
}

/// Parse an SRT or WebVTT timestamp (`HH:MM:SS,mmm`, `HH:MM:SS.mmm`, or `MM:SS.mmm`) into seconds.
pub fn parse_timestamp(raw: &str) -> Option<f64> {
    // Strip WebVTT cue settings after timestamp (e.g. "00:00:05.000 align:start")
    let token = raw.split_whitespace().next()?;
    let normalized = token.replace(',', ".");
    let parts: Vec<&str> = normalized.split(':').collect();
    match parts.as_slice() {
        [h, m, s] => {
            let h: f64 = h.parse().ok()?;
            let m: f64 = m.parse().ok()?;
            let s: f64 = s.parse().ok()?;
            Some(h * 3600.0 + m * 60.0 + s)
        }
        [m, s] => {
            let m: f64 = m.parse().ok()?;
            let s: f64 = s.parse().ok()?;
            Some(m * 60.0 + s)
        }
        _ => None,
    }
}

/// Strip simple HTML / ASS inline formatting tags (`<i>`, `<b>`, `{\an8}`, etc.) from subtitle cues.
fn strip_subtitle_markup(input: &str) -> String {
    let mut out = String::with_capacity(input.len());
    let mut in_angle = false;
    let mut in_brace = false;

    for ch in input.chars() {
        match ch {
            '<' => in_angle = true,
            '>' if in_angle => in_angle = false,
            '{' => in_brace = true,
            '}' if in_brace => in_brace = false,
            _ if !in_angle && !in_brace => out.push(ch),
            _ => {}
        }
    }

    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

/// Parse SRT or WebVTT text into timestamped `TranscriptSegment` items.
pub fn parse_subtitle_str(content: &str) -> Vec<TranscriptSegment> {
    let normalized = content
        .trim_start_matches('\u{feff}')
        .replace("\r\n", "\n")
        .replace('\r', "\n");

    let mut segments = Vec::new();
    for block in normalized.split("\n\n") {
        let lines: Vec<&str> = block
            .lines()
            .map(str::trim)
            .filter(|l| !l.is_empty())
            .collect();
        if lines.is_empty() {
            continue;
        }

        let Some(time_idx) = lines.iter().position(|line| line.contains("-->")) else {
            continue;
        };

        let Some((start_raw, end_raw)) = lines[time_idx].split_once("-->") else {
            continue;
        };
        let Some(start_time) = parse_timestamp(start_raw.trim()) else {
            continue;
        };
        let end_time = parse_timestamp(end_raw.trim()).unwrap_or(start_time + 1.0);

        let raw_text = lines[time_idx + 1..].join(" ");
        let cleaned = strip_subtitle_markup(&raw_text);
        if !cleaned.is_empty() {
            segments.push(TranscriptSegment {
                start_time,
                end_time,
                text: cleaned,
                source: SegmentSource::Subtitle,
                confidence: 1.0,
            });
        }
    }

    segments
}

/// Check for sidecar subtitle files (`.srt`, `.vtt`) adjacent to a video file.
pub fn find_sidecar_subtitle(video_path: &Path) -> Option<std::path::PathBuf> {
    for ext in ["srt", "vtt", "ass", "ssa"] {
        let candidate = video_path.with_extension(ext);
        if candidate.is_file() {
            return Some(candidate);
        }
    }
    None
}

/// Read and parse a sidecar subtitle file if present.
pub fn extract_sidecar_subtitles(video_path: &Path) -> ConvertResult<Vec<TranscriptSegment>> {
    for ext in ["srt", "vtt"] {
        let candidate = video_path.with_extension(ext);
        if candidate.is_file() {
            let content = std::fs::read_to_string(&candidate)?;
            let segs = parse_subtitle_str(&content);
            if !segs.is_empty() {
                return Ok(segs);
            }
        }
    }

    // If only .ass/.ssa exists and ffmpeg is available, convert it via ffmpeg to SRT.
    for ext in ["ass", "ssa"] {
        let candidate = video_path.with_extension(ext);
        if candidate.is_file()
            && let Some(ffmpeg) = find_in_path("ffmpeg")
        {
            let output = Command::new(ffmpeg)
                .args(["-v", "error", "-i"])
                .arg(&candidate)
                .args(["-f", "srt", "-"])
                .output()?;
            if output.status.success() {
                let text = String::from_utf8_lossy(&output.stdout);
                let segs = parse_subtitle_str(&text);
                if !segs.is_empty() {
                    return Ok(segs);
                }
            }
        }
    }

    Ok(Vec::new())
}

/// Extract an embedded subtitle track from a video container using `ffmpeg`.
pub fn extract_embedded_subtitles(
    video_path: &Path,
    stream_index: usize,
) -> ConvertResult<Vec<TranscriptSegment>> {
    let ffmpeg =
        find_in_path("ffmpeg").ok_or_else(|| ConvertError::MissingTool("ffmpeg".into()))?;
    let output = Command::new(ffmpeg)
        .args(["-v", "error", "-i"])
        .arg(video_path)
        .args(["-map", &format!("0:{stream_index}"), "-f", "srt", "-"])
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ConvertError::ExternalTool {
            tool: "ffmpeg".into(),
            message: format!(
                "failed to extract subtitle stream #{stream_index}: {}",
                stderr.trim()
            ),
        });
    }

    let srt = String::from_utf8_lossy(&output.stdout);
    Ok(parse_subtitle_str(&srt))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_srt_and_strips_tags() {
        let srt = "\
1
00:00:01,500 --> 00:00:04,000
<i>Hello</i> world!

2
00:01:02,000 --> 00:01:05,250
{\\an8}Second line
continued
";
        let segs = parse_subtitle_str(srt);
        assert_eq!(segs.len(), 2);
        assert!((segs[0].start_time - 1.5).abs() < 1e-6);
        assert_eq!(segs[0].text, "Hello world!");
        assert!((segs[1].start_time - 62.0).abs() < 1e-6);
        assert_eq!(segs[1].text, "Second line continued");
    }

    #[test]
    fn parses_webvtt() {
        let vtt = "\
WEBVTT

00:05.000 --> 00:08.500 align:start
Welcome to Rust
";
        let segs = parse_subtitle_str(vtt);
        assert_eq!(segs.len(), 1);
        assert!((segs[0].start_time - 5.0).abs() < 1e-6);
        assert_eq!(segs[0].text, "Welcome to Rust");
    }
}
