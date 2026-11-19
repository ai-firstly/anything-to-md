use crate::config::{ConverterConfig, find_in_path};
use crate::error::{ConvertError, ConvertResult};
use crate::ocr::AutoOcr;
use crate::transcribe::{SegmentSource, TranscriptSegment};
use image_hasher::{HashAlg, HasherConfig, ImageHash};
use std::path::{Path, PathBuf};
use std::process::Command;

/// Extract visually distinct keyframes using `ffmpeg` scene-change detection + DCT perceptual hash dedup.
/// Falls back to evenly-spaced sampling if scene detection yields no frames (e.g. static slide decks).
pub fn extract_keyframes(
    video_path: &Path,
    output_dir: &Path,
    duration_seconds: f64,
    config: &ConverterConfig,
) -> ConvertResult<Vec<(PathBuf, f64)>> {
    let ffmpeg =
        find_in_path("ffmpeg").ok_or_else(|| ConvertError::MissingTool("ffmpeg".into()))?;
    std::fs::create_dir_all(output_dir)?;

    let raw_dir = tempfile::tempdir()?;
    let raw_pattern = raw_dir.path().join("scene_%05d.jpg");

    // First attempt: ffmpeg's native scene-change filter with showinfo timestamps.
    let filter = format!(
        "select='eq(n,0)+gt(scene,{:.2})',showinfo",
        config.video_scene_threshold.clamp(0.05, 0.95)
    );
    let output = Command::new(&ffmpeg)
        .args(["-y", "-i"])
        .arg(video_path)
        .args(["-vf", &filter, "-vsync", "vfr", "-q:v", "2"])
        .arg(&raw_pattern)
        .output()?;

    let mut candidates = Vec::new();
    if output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        let timestamps = parse_showinfo_pts_times(&stderr);

        let mut files: Vec<PathBuf> = std::fs::read_dir(raw_dir.path())?
            .filter_map(|e| e.ok().map(|e| e.path()))
            .filter(|p| p.extension().is_some_and(|e| e == "jpg"))
            .collect();
        files.sort();

        for (idx, path) in files.into_iter().enumerate() {
            let fallback_ts = if duration_seconds > 0.0 {
                (idx as f64) * 2.0
            } else {
                0.0
            };
            let ts = timestamps.get(idx).copied().unwrap_or(fallback_ts);
            candidates.push((path, ts));
        }
    }

    // Fallback: evenly sample frames across duration if scene detection produced < 2 frames.
    if candidates.len() < 2 && duration_seconds > 0.0 {
        candidates = extract_evenly_spaced(
            &ffmpeg,
            video_path,
            raw_dir.path(),
            duration_seconds,
            config.max_video_frames.min(30),
        )?;
    }

    // Subsample evenly if candidate count exceeds max_video_frames.
    if candidates.len() > config.max_video_frames && config.max_video_frames > 0 {
        let step = candidates.len() as f64 / config.max_video_frames as f64;
        candidates = (0..config.max_video_frames)
            .map(|i| candidates[(i as f64 * step) as usize].clone())
            .collect();
    }

    // Perceptual hash deduplication (pHash = DCT + Median hashing)
    deduplicate_frames(candidates, output_dir, config.frame_dedup_distance)
}

fn extract_evenly_spaced(
    ffmpeg: &Path,
    video_path: &Path,
    work_dir: &Path,
    duration_seconds: f64,
    num_frames: usize,
) -> ConvertResult<Vec<(PathBuf, f64)>> {
    let count = num_frames.max(1);
    let interval = duration_seconds / (count + 1) as f64;
    let mut frames = Vec::new();

    for i in 0..count {
        let ts = interval * (i + 1) as f64;
        let path = work_dir.join(format!("even_{i:04}.jpg"));
        let status = Command::new(ffmpeg)
            .args(["-y", "-v", "error", "-ss", &format!("{ts:.3}"), "-i"])
            .arg(video_path)
            .args(["-vframes", "1", "-q:v", "2"])
            .arg(&path)
            .status();

        if let Ok(st) = status
            && st.success()
            && path.is_file()
        {
            frames.push((path, ts));
        }
    }
    Ok(frames)
}

fn deduplicate_frames(
    candidates: Vec<(PathBuf, f64)>,
    output_dir: &Path,
    min_hamming_distance: u32,
) -> ConvertResult<Vec<(PathBuf, f64)>> {
    let hasher = HasherConfig::new()
        .hash_alg(HashAlg::Median)
        .preproc_dct()
        .to_hasher();

    let mut seen_hashes: Vec<ImageHash> = Vec::new();
    let mut unique_frames = Vec::new();

    for (src_path, ts) in candidates {
        let Ok(img) = image::open(&src_path) else {
            continue;
        };
        let phash = hasher.hash_image(&img);

        let is_duplicate = seen_hashes
            .iter()
            .any(|existing| existing.dist(&phash) < min_hamming_distance);

        if is_duplicate {
            continue;
        }

        let dst_path = output_dir.join(format!("frame_{:04}.jpg", unique_frames.len()));
        std::fs::copy(&src_path, &dst_path)?;
        seen_hashes.push(phash);
        unique_frames.push((dst_path, ts));
    }

    Ok(unique_frames)
}

/// Run OCR across extracted keyframes using the configured `AutoOcr` backend.
pub fn ocr_keyframes(
    frames: &[(PathBuf, f64)],
    config: &ConverterConfig,
    min_text_chars: usize,
) -> Vec<TranscriptSegment> {
    let ocr = AutoOcr::from_config(config);
    if !ocr.is_available() {
        return Vec::new();
    }

    let mut segments = Vec::new();
    for (frame_path, ts) in frames {
        if let Ok(out) = ocr.recognize(frame_path) {
            let cleaned: Vec<&str> = out
                .text
                .lines()
                .map(str::trim)
                .filter(|line| line.chars().count() >= min_text_chars)
                .collect();
            if !cleaned.is_empty() {
                segments.push(TranscriptSegment {
                    start_time: *ts,
                    end_time: ts + 1.0,
                    text: cleaned.join(" "),
                    source: SegmentSource::Ocr,
                    confidence: 0.9,
                });
            }
        }
    }
    segments
}

/// Parse `pts_time:<seconds>` markers emitted by `ffmpeg`'s `showinfo` filter.
fn parse_showinfo_pts_times(stderr: &str) -> Vec<f64> {
    let mut times = Vec::new();
    for line in stderr.lines() {
        if let Some(pos) = line.find("pts_time:") {
            let rest = &line[pos + "pts_time:".len()..];
            let token = rest.split_whitespace().next().unwrap_or_default();
            if let Ok(t) = token.parse::<f64>() {
                times.push(t);
            }
        }
    }
    times
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_ffmpeg_showinfo_timestamps() {
        let log = "\
[Parsed_showinfo_1 @ 0x1] n:   0 pts:      0 pts_time:0       pos:     48 fmt:yuv420p
[Parsed_showinfo_1 @ 0x1] n:   1 pts: 123456 pts_time:12.345  pos:  99999 fmt:yuv420p
";
        let times = parse_showinfo_pts_times(log);
        assert_eq!(times.len(), 2);
        assert!((times[0] - 0.0).abs() < 1e-6);
        assert!((times[1] - 12.345).abs() < 1e-6);
    }
}
