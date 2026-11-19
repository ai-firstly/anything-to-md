use crate::config::{ConverterConfig, find_in_path};
use crate::error::{ConvertError, ConvertResult};
use crate::transcribe::{SegmentSource, TranscriptSegment};
use crate::video::subtitle::{format_timestamp, parse_subtitle_str};
use quick_xml::events::Event;
use quick_xml::{Reader as XmlReader, XmlVersion};
use serde_json::{Value, json};
use std::process::Command;
use url::Url;

/// Check whether a URL points to YouTube.
pub fn is_youtube_url(raw: &str) -> bool {
    extract_video_id(raw).is_some()
}

/// Extract the 11-character YouTube video ID from standard watch, short, embed, or live URLs.
pub fn extract_video_id(raw: &str) -> Option<String> {
    let parsed = Url::parse(raw.trim()).ok()?;
    let host = parsed.host_str()?.to_lowercase();

    if host == "youtu.be" || host.ends_with(".youtu.be") {
        let seg = parsed.path_segments()?.next()?;
        return validate_video_id(seg);
    }

    if host == "youtube.com" || host.ends_with(".youtube.com") || host == "youtube-nocookie.com" {
        if let Some((_, v)) = parsed.query_pairs().find(|(k, _)| k == "v") {
            return validate_video_id(&v);
        }
        let segments: Vec<&str> = parsed.path_segments()?.collect();
        if segments.len() >= 2 && matches!(segments[0], "shorts" | "embed" | "live" | "v") {
            return validate_video_id(segments[1]);
        }
    }

    None
}

fn validate_video_id(id: &str) -> Option<String> {
    let clean = id.trim();
    if clean.len() == 11
        && clean
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        Some(clean.to_string())
    } else {
        None
    }
}

#[derive(Debug, Clone)]
struct CaptionTrack {
    base_url: String,
    language_code: String,
    is_auto: bool,
}

#[derive(Debug, Clone)]
struct YoutubeTranscriptData {
    title: String,
    author: Option<String>,
    language: String,
    segments: Vec<TranscriptSegment>,
}

/// Convert a YouTube URL into a timestamped Markdown transcript.
/// Tier 1: Direct Rust YouTube InnerTube API (zero external dependencies).
/// Tier 2: Optional external `yt-dlp` CLI fallback (handles restricted/PO-token edge cases).
pub async fn convert_youtube_url(
    url_str: &str,
    config: &ConverterConfig,
) -> ConvertResult<(String, String)> {
    let video_id =
        extract_video_id(url_str).ok_or_else(|| ConvertError::InvalidUrl(url_str.to_string()))?;

    let mut last_err: Option<String>;

    // Tier 1: Pure-Rust InnerTube API
    match fetch_via_innertube(&video_id, &config.preferred_languages).await {
        Ok(data) if !data.segments.is_empty() => {
            return Ok((
                render_youtube_markdown(url_str, &video_id, &data),
                "youtube-innertube (pure-rust)".into(),
            ));
        }
        Ok(_) => {
            last_err = Some("InnerTube returned empty transcript".to_string());
        }
        Err(err) => {
            tracing::debug!("YouTube InnerTube fetch failed ({err}), trying yt-dlp fallback");
            last_err = Some(err.to_string());
        }
    }

    // Tier 2: Optional `yt-dlp` CLI fallback
    if config.enable_yt_dlp
        && let Some(yt_dlp) = find_in_path("yt-dlp")
    {
        let url_owned = url_str.to_string();
        let langs = config.preferred_languages.clone();
        let res =
            tokio::task::spawn_blocking(move || fetch_via_yt_dlp(&yt_dlp, &url_owned, &langs))
                .await
                .map_err(|e| ConvertError::ExternalTool {
                    tool: "yt-dlp".into(),
                    message: e.to_string(),
                })?;

        match res {
            Ok(data) if !data.segments.is_empty() => {
                return Ok((
                    render_youtube_markdown(url_str, &video_id, &data),
                    "yt-dlp (cli fallback)".into(),
                ));
            }
            Ok(_) => {}
            Err(err) => {
                last_err = Some(format!(
                    "{}; yt-dlp fallback failed: {err}",
                    last_err.unwrap_or_default()
                ));
            }
        }
    }

    Err(ConvertError::ExternalTool {
        tool: "youtube".into(),
        message: last_err.unwrap_or_else(|| "no captions available for this video".into()),
    })
}

async fn fetch_via_innertube(
    video_id: &str,
    preferred_languages: &[String],
) -> ConvertResult<YoutubeTranscriptData> {
    let client = reqwest::Client::builder()
        .user_agent("com.google.android.youtube/19.09.37 (Linux; U; Android 11) gzip")
        .timeout(std::time::Duration::from_secs(20))
        .build()
        .map_err(|e| ConvertError::Network(e.to_string()))?;

    let payload = json!({
        "context": {
            "client": {
                "clientName": "ANDROID",
                "clientVersion": "19.09.37",
                "androidSdkVersion": 30,
                "hl": "en",
                "gl": "US"
            }
        },
        "videoId": video_id
    });

    let resp = client
        .post("https://www.youtube.com/youtubei/v1/player?prettyPrint=false")
        .json(&payload)
        .send()
        .await
        .map_err(|e| ConvertError::Network(e.to_string()))?;

    if !resp.status().is_success() {
        return Err(ConvertError::Network(format!(
            "YouTube InnerTube returned HTTP {}",
            resp.status()
        )));
    }

    let body: Value = resp.json().await.map_err(|e| ConvertError::Parse {
        format: "youtube-json".into(),
        message: e.to_string(),
    })?;

    let title = body
        .pointer("/videoDetails/title")
        .and_then(Value::as_str)
        .unwrap_or(video_id)
        .to_string();
    let author = body
        .pointer("/videoDetails/author")
        .and_then(Value::as_str)
        .map(String::from);

    let tracks_raw = body
        .pointer("/captions/playerCaptionsTracklistRenderer/captionTracks")
        .and_then(Value::as_array)
        .ok_or_else(|| ConvertError::Parse {
            format: "youtube-captions".into(),
            message: "no captionTracks returned by YouTube player API".into(),
        })?;

    let tracks: Vec<CaptionTrack> = tracks_raw
        .iter()
        .filter_map(|t| {
            let base_url = t.get("baseUrl").and_then(Value::as_str)?.to_string();
            let language_code = t
                .get("languageCode")
                .and_then(Value::as_str)
                .unwrap_or("und")
                .to_string();
            let is_auto = t.get("kind").and_then(Value::as_str) == Some("asr");
            Some(CaptionTrack {
                base_url,
                language_code,
                is_auto,
            })
        })
        .collect();

    let chosen =
        pick_best_track(&tracks, preferred_languages).ok_or_else(|| ConvertError::Parse {
            format: "youtube-captions".into(),
            message: "caption track list is empty".into(),
        })?;

    let xml = client
        .get(&chosen.base_url)
        .send()
        .await
        .map_err(|e| ConvertError::Network(e.to_string()))?
        .text()
        .await
        .map_err(|e| ConvertError::Network(e.to_string()))?;

    let segments = parse_timedtext_xml(&xml);
    Ok(YoutubeTranscriptData {
        title,
        author,
        language: chosen.language_code.clone(),
        segments,
    })
}

fn pick_best_track<'a>(
    tracks: &'a [CaptionTrack],
    preferred_languages: &[String],
) -> Option<&'a CaptionTrack> {
    if tracks.is_empty() {
        return None;
    }
    for pref in preferred_languages {
        let pref_lower = pref.to_lowercase();
        if let Some(t) = tracks.iter().find(|t| {
            !t.is_auto
                && (t.language_code.to_lowercase() == pref_lower
                    || t.language_code.to_lowercase().starts_with(&pref_lower))
        }) {
            return Some(t);
        }
        if let Some(t) = tracks.iter().find(|t| {
            t.language_code.to_lowercase() == pref_lower
                || t.language_code.to_lowercase().starts_with(&pref_lower)
        }) {
            return Some(t);
        }
    }
    tracks
        .iter()
        .find(|t| !t.is_auto)
        .or_else(|| tracks.first())
}

/// Parse YouTube timedtext XML (`<text start="..." dur="...">` or srv3 `<p t="..." d="...">`).
fn parse_timedtext_xml(xml: &str) -> Vec<TranscriptSegment> {
    let mut reader = XmlReader::from_str(xml);
    let mut buf = Vec::new();
    let mut segments = Vec::new();

    let mut in_cue = false;
    let mut start = 0.0f64;
    let mut dur = 0.0f64;
    let mut current_text = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = e.name();
                if matches!(name.as_ref(), "text" | "p") {
                    in_cue = true;
                    start = 0.0;
                    dur = 0.0;
                    current_text.clear();

                    for attr in e.attributes().flatten() {
                        if let Ok(val) = attr.normalized_value(XmlVersion::Implicit1_0) {
                            match attr.key.as_ref() {
                                "start" => start = val.parse().unwrap_or(0.0),
                                "dur" => dur = val.parse().unwrap_or(0.0),
                                "t" => start = val.parse::<f64>().unwrap_or(0.0) / 1000.0,
                                "d" => dur = val.parse::<f64>().unwrap_or(0.0) / 1000.0,
                                _ => {}
                            }
                        }
                    }
                }
            }
            Ok(Event::Text(e)) if in_cue => {
                current_text.push_str(e.as_ref());
            }
            Ok(Event::GeneralRef(e)) if in_cue => {
                if let Ok(Some(ch)) = e.resolve_char_ref() {
                    current_text.push(ch);
                } else if let Some(s) = quick_xml::escape::resolve_predefined_entity(e.as_ref()) {
                    current_text.push_str(s);
                }
            }
            Ok(Event::End(e)) => {
                let name = e.name();
                if matches!(name.as_ref(), "text" | "p") && in_cue {
                    let unescaped = quick_xml::escape::unescape(&current_text)
                        .map(|c| c.into_owned())
                        .unwrap_or_else(|_| current_text.clone());
                    let cleaned = decode_basic_entities(&unescaped)
                        .split_whitespace()
                        .collect::<Vec<_>>()
                        .join(" ");
                    if !cleaned.is_empty() {
                        segments.push(TranscriptSegment {
                            start_time: start,
                            end_time: start + dur.max(0.5),
                            text: cleaned,
                            source: SegmentSource::Subtitle,
                            confidence: 1.0,
                        });
                    }
                    in_cue = false;
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    segments
}

fn decode_basic_entities(s: &str) -> String {
    s.replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&apos;", "'")
        .replace('\n', " ")
}

fn fetch_via_yt_dlp(
    yt_dlp: &std::path::Path,
    url_str: &str,
    preferred_languages: &[String],
) -> ConvertResult<YoutubeTranscriptData> {
    let temp_dir = tempfile::tempdir()?;
    let out_tmpl = temp_dir.path().join("video.%(ext)s");
    let sub_langs = if preferred_languages.is_empty() {
        "en,zh.*".to_string()
    } else {
        preferred_languages.join(",")
    };

    let output = Command::new(yt_dlp)
        .args([
            "--skip-download",
            "--write-subs",
            "--write-auto-subs",
            "--sub-langs",
            &sub_langs,
            "--sub-format",
            "vtt/srt/best",
            "--no-playlist",
            "--print",
            "%(title)s\t%(uploader)s",
            "-o",
        ])
        .arg(&out_tmpl)
        .arg(url_str)
        .output()?;

    if !output.status.success() {
        let stderr = String::from_utf8_lossy(&output.stderr);
        return Err(ConvertError::ExternalTool {
            tool: "yt-dlp".into(),
            message: stderr.trim().to_string(),
        });
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let first_line = stdout.lines().next().unwrap_or("");
    let mut parts = first_line.splitn(2, '\t');
    let title = parts
        .next()
        .filter(|s| !s.is_empty())
        .unwrap_or("YouTube Video")
        .to_string();
    let author = parts
        .next()
        .filter(|s| !s.is_empty() && *s != "NA")
        .map(String::from);

    let mut sub_files: Vec<std::path::PathBuf> = std::fs::read_dir(temp_dir.path())?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| {
            p.extension()
                .and_then(|e| e.to_str())
                .is_some_and(|e| matches!(e.to_lowercase().as_str(), "vtt" | "srt"))
        })
        .collect();
    sub_files.sort();

    let Some(sub_file) = sub_files.first() else {
        return Err(ConvertError::ExternalTool {
            tool: "yt-dlp".into(),
            message: "yt-dlp finished but no subtitle file was downloaded".into(),
        });
    };

    let content = std::fs::read_to_string(sub_file)?;
    let segments = parse_subtitle_str(&content);
    let language = sub_file
        .file_name()
        .and_then(|n| n.to_str())
        .and_then(|n| n.split('.').nth(1))
        .unwrap_or("auto")
        .to_string();

    Ok(YoutubeTranscriptData {
        title,
        author,
        language,
        segments,
    })
}

fn render_youtube_markdown(url_str: &str, video_id: &str, data: &YoutubeTranscriptData) -> String {
    let mut lines = vec![
        format!("# {}", data.title),
        String::new(),
        "## Metadata".into(),
        String::new(),
        format!("- **URL**: {url_str}"),
        format!("- **Video ID**: `{video_id}`"),
    ];
    if let Some(author) = &data.author {
        lines.push(format!("- **Channel**: {author}"));
    }
    lines.push(format!("- **Language**: `{}`", data.language));
    lines.push(format!("- **Segments**: {}", data.segments.len()));
    lines.push(String::new());
    lines.push("## Transcript".into());
    lines.push(String::new());

    for seg in &data.segments {
        lines.push(format!(
            "- [{}] {}",
            format_timestamp(seg.start_time),
            seg.text
        ));
    }
    lines.push(String::new());

    lines.join("\n")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_video_ids_from_various_urls() {
        assert_eq!(
            extract_video_id("https://www.youtube.com/watch?v=dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            extract_video_id("https://youtu.be/dQw4w9WgXcQ?t=42"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            extract_video_id("https://www.youtube.com/shorts/dQw4w9WgXcQ"),
            Some("dQw4w9WgXcQ".into())
        );
        assert_eq!(
            extract_video_id("https://example.com/watch?v=dQw4w9WgXcQ"),
            None
        );
    }

    #[test]
    fn parses_youtube_timedtext_xml() {
        let xml = r#"<?xml version="1.0" encoding="utf-8" ?><transcript><text start="1.2" dur="2.5">Hello &amp; welcome</text><text start="5.0" dur="3.0">Rust is fast</text></transcript>"#;
        let segs = parse_timedtext_xml(xml);
        assert_eq!(segs.len(), 2);
        assert_eq!(segs[0].text, "Hello & welcome");
        assert!((segs[1].start_time - 5.0).abs() < 1e-6);
    }
}
