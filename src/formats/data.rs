use crate::error::{ConvertError, ConvertResult};
use crate::formats::office::render_markdown_table;
use crate::formats::web::try_convert_rss_or_atom;
use crate::video::subtitle::{format_timestamp, parse_subtitle_str};
use serde_json::Value;
use std::path::Path;

/// Convert `.csv` or `.tsv` file to a GitHub-Flavored Markdown table.
pub fn convert_csv_tsv(
    path: &Path,
    delimiter: u8,
    max_rows: usize,
) -> ConvertResult<(String, &'static str)> {
    let mut reader = csv::ReaderBuilder::new()
        .delimiter(delimiter)
        .has_headers(false)
        .flexible(true)
        .from_path(path)
        .map_err(|e| ConvertError::Parse {
            format: "csv".into(),
            message: e.to_string(),
        })?;

    let mut rows: Vec<Vec<String>> = Vec::new();
    let mut truncated = false;

    for record in reader.records() {
        let rec = record.map_err(|e| ConvertError::Parse {
            format: "csv".into(),
            message: e.to_string(),
        })?;
        let row: Vec<String> = rec.iter().map(|s| s.trim().to_string()).collect();
        if row.iter().all(|c| c.is_empty()) {
            continue;
        }
        if max_rows > 0 && rows.len() >= max_rows {
            truncated = true;
            break;
        }
        rows.push(row);
    }

    if rows.is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "CSV/TSV file contains no rows".into(),
        });
    }

    let title = path.file_stem().and_then(|s| s.to_str()).unwrap_or("Table");
    let mut md = format!("# {title}\n\n{}\n", render_markdown_table(&rows));
    if truncated {
        md.push_str(&format!("\n*... truncated after {max_rows} rows.*\n"));
    }

    Ok((md, "csv (pure-rust)"))
}

/// Convert Jupyter Notebook (`.ipynb`) into structured Markdown preserving markdown cells,
/// fenced code blocks, and concise text outputs.
pub fn convert_ipynb(path: &Path) -> ConvertResult<(String, &'static str)> {
    let content = std::fs::read_to_string(path)?;
    let nb: Value = serde_json::from_str(&content).map_err(|e| ConvertError::Parse {
        format: "ipynb".into(),
        message: e.to_string(),
    })?;

    let language = nb
        .pointer("/metadata/kernelspec/language")
        .or_else(|| nb.pointer("/metadata/language_info/name"))
        .and_then(Value::as_str)
        .unwrap_or("python");

    let cells = nb
        .get("cells")
        .and_then(Value::as_array)
        .ok_or_else(|| ConvertError::Parse {
            format: "ipynb".into(),
            message: "missing `cells` array".into(),
        })?;

    let mut blocks = Vec::new();
    for cell in cells {
        let cell_type = cell.get("cell_type").and_then(Value::as_str).unwrap_or("");
        let source = extract_nb_text_field(cell.get("source"));
        if source.trim().is_empty() {
            continue;
        }

        match cell_type {
            "markdown" => blocks.push(source.trim().to_string()),
            "code" => {
                blocks.push(format!("```{language}\n{}\n```", source.trim_end()));
                if let Some(outputs) = cell.get("outputs").and_then(Value::as_array) {
                    let mut out_texts = Vec::new();
                    for out in outputs {
                        if let Some(t) = out.get("text") {
                            let s = extract_nb_text_field(Some(t));
                            if !s.trim().is_empty() {
                                out_texts.push(s.trim_end().to_string());
                            }
                        } else if let Some(t) = out.pointer("/data/text~1plain") {
                            let s = extract_nb_text_field(Some(t));
                            if !s.trim().is_empty() {
                                out_texts.push(s.trim_end().to_string());
                            }
                        }
                    }
                    if !out_texts.is_empty() {
                        blocks.push(format!("```text\n{}\n```", out_texts.join("\n")));
                    }
                }
            }
            _ => blocks.push(format!("```text\n{}\n```", source.trim_end())),
        }
    }

    if blocks.is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "notebook has no non-empty cells".into(),
        });
    }

    Ok((blocks.join("\n\n") + "\n", "ipynb-json (pure-rust)"))
}

fn extract_nb_text_field(val: Option<&Value>) -> String {
    match val {
        Some(Value::String(s)) => s.clone(),
        Some(Value::Array(arr)) => arr
            .iter()
            .filter_map(Value::as_str)
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    }
}

/// Convert `.json` to formatted Markdown fenced block.
pub fn convert_json(path: &Path) -> ConvertResult<(String, &'static str)> {
    let content = std::fs::read_to_string(path)?;
    let pretty = serde_json::from_str::<Value>(&content)
        .and_then(|v| serde_json::to_string_pretty(&v))
        .unwrap_or(content);
    let title = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("data.json");
    Ok((
        format!("# {title}\n\n```json\n{}\n```\n", pretty.trim()),
        "serde_json (pure-rust)",
    ))
}

/// Convert `.xml` / `.rss` / `.atom` (auto-detecting RSS/Atom feeds first).
pub fn convert_xml(path: &Path) -> ConvertResult<(String, &'static str)> {
    let content = std::fs::read_to_string(path)?;
    if let Some(feed_md) = try_convert_rss_or_atom(&content) {
        return Ok((feed_md, "rss-atom (pure-rust)"));
    }
    let title = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("data.xml");
    Ok((
        format!("# {title}\n\n```xml\n{}\n```\n", content.trim()),
        "xml-text (pure-rust)",
    ))
}

/// Convert `.srt` / `.vtt` subtitle file into a timestamped Markdown bullet list.
pub fn convert_subtitle_file(path: &Path) -> ConvertResult<(String, &'static str)> {
    let content = std::fs::read_to_string(path)?;
    let cues = parse_subtitle_str(&content);
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Subtitle");

    let mut lines = vec![format!("# {title}"), String::new()];
    if cues.is_empty() {
        lines.push("```text".into());
        lines.push(content.trim().to_string());
        lines.push("```".into());
    } else {
        for cue in cues {
            lines.push(format!(
                "- [{}] {}",
                format_timestamp(cue.start_time),
                cue.text
            ));
        }
    }
    lines.push(String::new());
    Ok((lines.join("\n"), "subtitle-parser (pure-rust)"))
}

/// Lightweight RTF text extractor (strips RTF control words and groups into plain Markdown).
pub fn convert_rtf(path: &Path) -> ConvertResult<(String, &'static str)> {
    let content = std::fs::read_to_string(path)?;
    let mut out = String::with_capacity(content.len());
    let chars: Vec<char> = content.chars().collect();
    let mut i = 0usize;
    let mut skip_group_depth: Option<usize> = None;
    let mut depth = 0usize;

    while i < chars.len() {
        let ch = chars[i];
        match ch {
            '{' => {
                depth += 1;
                i += 1;
            }
            '}' => {
                if skip_group_depth == Some(depth) {
                    skip_group_depth = None;
                }
                depth = depth.saturating_sub(1);
                i += 1;
            }
            '\\' => {
                i += 1;
                if i >= chars.len() {
                    break;
                }
                match chars[i] {
                    '\\' | '{' | '}' => {
                        if skip_group_depth.is_none() {
                            out.push(chars[i]);
                        }
                        i += 1;
                    }
                    '\n' | '\r' => {
                        if skip_group_depth.is_none() {
                            out.push('\n');
                        }
                        i += 1;
                    }
                    '*' => {
                        skip_group_depth = Some(depth);
                        i += 1;
                    }
                    '\'' => {
                        // Hex escape \'hh
                        if i + 2 < chars.len() {
                            let hex: String = chars[i + 1..i + 3].iter().collect();
                            if let Ok(byte) = u8::from_str_radix(&hex, 16)
                                && skip_group_depth.is_none()
                            {
                                out.push(byte as char);
                            }
                            i += 3;
                        } else {
                            i += 1;
                        }
                    }
                    _ => {
                        let start = i;
                        while i < chars.len() && chars[i].is_ascii_alphabetic() {
                            i += 1;
                        }
                        let word: String = chars[start..i].iter().collect();
                        // Consume optional numeric parameter
                        if i < chars.len() && chars[i] == '-' {
                            i += 1;
                        }
                        while i < chars.len() && chars[i].is_ascii_digit() {
                            i += 1;
                        }
                        if i < chars.len() && chars[i] == ' ' {
                            i += 1;
                        }

                        if matches!(
                            word.as_str(),
                            "fonttbl"
                                | "colortbl"
                                | "stylesheet"
                                | "info"
                                | "pict"
                                | "header"
                                | "footer"
                        ) {
                            skip_group_depth = Some(depth);
                        } else if skip_group_depth.is_none() {
                            match word.as_str() {
                                "par" | "line" => out.push('\n'),
                                "tab" => out.push('\t'),
                                _ => {}
                            }
                        }
                    }
                }
            }
            '\r' | '\n' => {
                i += 1;
            }
            _ => {
                if skip_group_depth.is_none() {
                    out.push(ch);
                }
                i += 1;
            }
        }
    }

    let cleaned = out.trim();
    if cleaned.is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "RTF file produced empty text".into(),
        });
    }
    Ok((format!("{cleaned}\n"), "rtf-stripper (pure-rust)"))
}

/// Convert plain text, markdown, config, or source code files into Markdown.
pub fn convert_text_or_code(path: &Path) -> ConvertResult<(String, &'static str)> {
    let content = std::fs::read_to_string(path)?;
    let ext = path
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_lowercase();

    if matches!(ext.as_str(), "md" | "markdown" | "txt" | "rst") {
        return Ok((content, "passthrough (pure-rust)"));
    }

    let lang = match ext.as_str() {
        "rs" => "rust",
        "py" => "python",
        "js" => "javascript",
        "ts" => "typescript",
        "tsx" => "tsx",
        "jsx" => "jsx",
        "yml" | "yaml" => "yaml",
        "toml" => "toml",
        "sh" | "bash" | "zsh" => "bash",
        other => other,
    };
    let name = path
        .file_name()
        .and_then(|s| s.to_str())
        .unwrap_or("source");

    Ok((
        format!("# {name}\n\n```{lang}\n{}\n```\n", content.trim_end()),
        "code-fence (pure-rust)",
    ))
}
