use crate::config::ConverterConfig;
use crate::error::{ConvertError, ConvertResult};
use crate::transcribe::AutoTranscriber;
use crate::video::subtitle::format_timestamp;
use std::path::Path;

/// Convert an audio file (`.mp3`, `.wav`, `.m4a`, `.flac`, `.ogg`, `.aac`, `.opus`) to Markdown
/// using the unified Whisper transcription pipeline (`whisper-rs` or `whisper-cli`).
pub fn convert_audio(path: &Path, config: &ConverterConfig) -> ConvertResult<(String, String)> {
    let transcriber = AutoTranscriber::from_config(config);
    let output = transcriber.transcribe_media(path, None)?;

    if output.segments.is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: format!("{} produced no speech segments", output.engine),
        });
    }

    let stem = path.file_stem().and_then(|s| s.to_str()).unwrap_or("audio");
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("audio");

    let mut lines = vec![
        format!("# Audio Transcript: {stem}"),
        String::new(),
        "## Metadata".into(),
        String::new(),
        format!("- **Source**: `{file_name}`"),
        format!("- **Engine**: `{}`", output.engine),
        format!("- **Segments**: {}", output.segments.len()),
        String::new(),
        "## Transcript".into(),
        String::new(),
    ];

    for seg in &output.segments {
        lines.push(format!(
            "- [{}] {}",
            format_timestamp(seg.start_time),
            seg.text
        ));
    }
    lines.push(String::new());

    Ok((lines.join("\n"), output.engine))
}
