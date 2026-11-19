use crate::config::ConverterConfig;
use crate::error::{ConvertError, ConvertResult};
use crate::formats::{
    FormatKind, audio, data, image, is_default_batch_skip_extension, office, pdf, web, youtube,
};
use crate::types::{BatchResult, ConversionResult};
use crate::video::VideoRouter;
use globset::{Glob, GlobSet, GlobSetBuilder};
use indicatif::{ProgressBar, ProgressStyle};
use rayon::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Instant;

const DEFAULT_SKIP_PATTERNS: &[&str] = &[
    ".git/**",
    "**/.git/**",
    "__pycache__/**",
    "**/__pycache__/**",
    "node_modules/**",
    "**/node_modules/**",
    ".venv/**",
    "**/.venv/**",
    "venv/**",
    "**/venv/**",
    "target/**",
    "**/target/**",
    ".env",
    "**/.env",
    "*.pyc",
    "**/*.pyc",
    "*.pyo",
    "**/*.pyo",
    ".DS_Store",
    "**/.DS_Store",
    "Thumbs.db",
    "**/Thumbs.db",
];

/// Universal document-to-Markdown converter.
#[derive(Debug, Clone)]
pub struct AnythingToMd {
    pub config: ConverterConfig,
    skip_globset: GlobSet,
}

impl Default for AnythingToMd {
    fn default() -> Self {
        Self::new(ConverterConfig::default())
    }
}

impl AnythingToMd {
    pub fn new(config: ConverterConfig) -> Self {
        let skip_globset = build_skip_globset(&config.skip_patterns);
        Self {
            config,
            skip_globset,
        }
    }

    /// Check whether a file inside `base_dir` should be skipped during batch directory conversion.
    pub fn should_skip(&self, path: &Path, base_dir: &Path) -> Option<String> {
        let rel = path.strip_prefix(base_dir).unwrap_or(path);
        let rel_str = rel.to_string_lossy().replace('\\', "/");

        if self.skip_globset.is_match(&rel_str) {
            return Some("Matched skip pattern".into());
        }

        if let Some(name) = path.file_name().and_then(|n| n.to_str())
            && self.skip_globset.is_match(name)
        {
            return Some("Matched skip pattern".into());
        }

        if is_default_batch_skip_extension(path) {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{e}"))
                .unwrap_or_else(|| "(none)".into());
            return Some(format!("Extension {ext} in skip list"));
        }

        if FormatKind::from_path(path) == FormatKind::Unsupported {
            let ext = path
                .extension()
                .and_then(|e| e.to_str())
                .map(|e| format!(".{e}"))
                .unwrap_or_else(|| "(none)".into());
            return Some(format!("Unsupported extension {ext}"));
        }

        None
    }

    /// Convert a single local file to Markdown and write the `.md` output file.
    pub fn convert_file(
        &self,
        source: &Path,
        output_dir: Option<&Path>,
        output_name: Option<&str>,
    ) -> ConversionResult {
        let started = Instant::now();
        let source_display = source.display().to_string();

        if !source.is_file() {
            return ConversionResult::fail(
                source_display,
                None,
                format!("Source file not found: {}", source.display()),
                started.elapsed().as_millis() as u64,
            );
        }

        let out_dir = output_dir
            .map(Path::to_path_buf)
            .or_else(|| source.parent().map(Path::to_path_buf))
            .unwrap_or_else(|| PathBuf::from("."));

        let file_name = match output_name {
            Some(name) if name.ends_with(".md") => name.to_string(),
            Some(name) => format!("{name}.md"),
            None => {
                let stem = source
                    .file_stem()
                    .and_then(|s| s.to_str())
                    .unwrap_or("output");
                format!("{stem}.md")
            }
        };
        let target_path = out_dir.join(file_name);

        let converted = self.convert_file_to_string(source, Some(&out_dir));
        let elapsed = started.elapsed().as_millis() as u64;

        match converted {
            Ok((markdown, engine)) => {
                if let Err(err) = std::fs::create_dir_all(&out_dir)
                    .and_then(|()| std::fs::write(&target_path, &markdown))
                {
                    return ConversionResult::fail(
                        source_display,
                        Some(target_path),
                        format!("Failed to write output file: {err}"),
                        elapsed,
                    );
                }
                ConversionResult::ok(source_display, Some(target_path), engine, markdown, elapsed)
            }
            Err(err) => {
                ConversionResult::fail(source_display, Some(target_path), err.to_string(), elapsed)
            }
        }
    }

    /// Convert a local file into `(markdown, engine_name)` without writing the `.md` output itself
    /// (extracted assets such as PDF images or video frames may still be written into `output_dir`).
    pub fn convert_file_to_string(
        &self,
        source: &Path,
        output_dir: Option<&Path>,
    ) -> ConvertResult<(String, String)> {
        if !source.is_file() {
            return Err(ConvertError::NotFound(source.to_path_buf()));
        }

        match FormatKind::from_path(source) {
            FormatKind::Pdf => pdf::convert_pdf(source, output_dir, &self.config),
            FormatKind::Docx => office::convert_docx(source).map(|(m, e)| (m, e.into())),
            FormatKind::Pptx => office::convert_pptx(source).map(|(m, e)| (m, e.into())),
            FormatKind::Spreadsheet => {
                office::convert_spreadsheet(source, self.config.max_spreadsheet_rows)
                    .map(|(m, e)| (m, e.into()))
            }
            FormatKind::OdfDocument => {
                office::convert_odf_document(source).map(|(m, e)| (m, e.into()))
            }
            FormatKind::Html => web::convert_html_file(source).map(|(m, e)| (m, e.into())),
            FormatKind::Epub => web::convert_epub(source).map(|(m, e)| (m, e.into())),
            FormatKind::Csv => {
                data::convert_csv_tsv(source, b',', self.config.max_spreadsheet_rows)
                    .map(|(m, e)| (m, e.into()))
            }
            FormatKind::Tsv => {
                data::convert_csv_tsv(source, b'\t', self.config.max_spreadsheet_rows)
                    .map(|(m, e)| (m, e.into()))
            }
            FormatKind::Json => data::convert_json(source).map(|(m, e)| (m, e.into())),
            FormatKind::Xml => data::convert_xml(source).map(|(m, e)| (m, e.into())),
            FormatKind::Ipynb => data::convert_ipynb(source).map(|(m, e)| (m, e.into())),
            FormatKind::Subtitle => data::convert_subtitle_file(source).map(|(m, e)| (m, e.into())),
            FormatKind::Rtf => data::convert_rtf(source).map(|(m, e)| (m, e.into())),
            FormatKind::Image => image::convert_image(source, &self.config),
            FormatKind::Audio => audio::convert_audio(source, &self.config),
            FormatKind::Video => {
                let router = VideoRouter::new(&self.config);
                let extracted = router.extract(source, output_dir, None, None)?;
                if extracted.transcript_segments.is_empty() && extracted.frames_extracted == 0 {
                    return Err(ConvertError::EmptyContent {
                        path: source.to_path_buf(),
                        reason: "VideoRouter extracted no subtitle, audio, or OCR segments".into(),
                    });
                }
                Ok((
                    extracted.markdown,
                    format!("video-router:{}", extracted.strategy_used.as_str()),
                ))
            }
            FormatKind::TextOrCode => {
                data::convert_text_or_code(source).map(|(m, e)| (m, e.into()))
            }
            FormatKind::Unsupported => Err(ConvertError::UnsupportedFormat(
                source
                    .extension()
                    .and_then(|e| e.to_str())
                    .unwrap_or("(none)")
                    .to_string(),
            )),
        }
    }

    /// Recursively convert all eligible files in `source_dir` into `target_dir` in parallel using `rayon`.
    pub fn convert_directory(
        &self,
        source_dir: &Path,
        target_dir: &Path,
        preserve_structure: bool,
    ) -> ConvertResult<BatchResult> {
        let started = Instant::now();

        if !source_dir.is_dir() {
            return Err(ConvertError::NotFound(source_dir.to_path_buf()));
        }

        let source_abs = std::fs::canonicalize(source_dir)?;
        std::fs::create_dir_all(target_dir)?;
        let target_abs = std::fs::canonicalize(target_dir)?;
        let target_inside_source = target_abs.starts_with(&source_abs);

        let mut all_files: Vec<PathBuf> = Vec::new();
        collect_files_recursive(&source_abs, &mut all_files)?;
        all_files.sort();

        let mut convertible_files: Vec<PathBuf> = Vec::new();
        let mut skip_results: Vec<ConversionResult> = Vec::new();

        for file in all_files {
            if target_inside_source && file.starts_with(&target_abs) {
                skip_results.push(ConversionResult::skipped(
                    file.display().to_string(),
                    "Output directory excluded from scan",
                ));
                continue;
            }
            if let Some(reason) = self.should_skip(&file, &source_abs) {
                skip_results.push(ConversionResult::skipped(
                    file.display().to_string(),
                    reason,
                ));
            } else {
                convertible_files.push(file);
            }
        }

        let total_files = convertible_files.len();
        let skipped = skip_results.len();

        let progress = if self.config.verbose && total_files > 0 {
            let pb = ProgressBar::new(total_files as u64);
            pb.set_style(
                ProgressStyle::with_template(
                    "{spinner:.cyan} [{elapsed_precise}] [{bar:32.cyan/blue}] {pos}/{len} {msg}",
                )
                .unwrap_or_else(|_| ProgressStyle::default_bar()),
            );
            Some(pb)
        } else {
            None
        };

        let convert_one = |file_path: &PathBuf| -> ConversionResult {
            let rel = file_path.strip_prefix(&source_abs).unwrap_or(file_path);
            let file_name = file_path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("file");

            let (out_subdir, out_name) = if preserve_structure {
                let parent = rel.parent().unwrap_or_else(|| Path::new(""));
                (target_abs.join(parent), format!("{file_name}.md"))
            } else {
                let parent_str = rel
                    .parent()
                    .map(|p| p.to_string_lossy().replace(['/', '\\'], "_"))
                    .unwrap_or_default();
                let flat_name = if parent_str.is_empty() {
                    format!("{file_name}.md")
                } else {
                    format!("{parent_str}_{file_name}.md")
                };
                (target_abs.clone(), flat_name)
            };

            if let Some(pb) = &progress {
                pb.set_message(file_name.to_string());
            }

            let res = self.convert_file(file_path, Some(&out_subdir), Some(&out_name));

            if let Some(pb) = &progress {
                pb.inc(1);
            }
            res
        };

        let converted_results: Vec<ConversionResult> = if self.config.jobs == 1 {
            convertible_files.iter().map(convert_one).collect()
        } else if self.config.jobs > 1 {
            let pool = rayon::ThreadPoolBuilder::new()
                .num_threads(self.config.jobs)
                .build();
            match pool {
                Ok(p) => p.install(|| convertible_files.par_iter().map(convert_one).collect()),
                Err(_) => convertible_files.par_iter().map(convert_one).collect(),
            }
        } else {
            convertible_files.par_iter().map(convert_one).collect()
        };

        if let Some(pb) = progress {
            pb.finish_and_clear();
        }

        let converted = converted_results.iter().filter(|r| r.success).count();
        let failed = converted_results.iter().filter(|r| !r.success).count();

        let mut results = skip_results;
        results.extend(converted_results);

        Ok(BatchResult {
            source_dir: source_abs,
            target_dir: target_abs,
            total_files,
            converted,
            skipped,
            failed,
            duration_ms: started.elapsed().as_millis() as u64,
            results,
        })
    }

    /// Convert a YouTube URL to a timestamped Markdown transcript.
    pub async fn convert_youtube(&self, url: &str, output_path: Option<&Path>) -> ConversionResult {
        let started = Instant::now();
        match youtube::convert_youtube_url(url, &self.config).await {
            Ok((markdown, engine)) => {
                if let Some(out) = output_path {
                    if let Some(parent) = out.parent()
                        && !parent.as_os_str().is_empty()
                        && let Err(e) = std::fs::create_dir_all(parent)
                    {
                        return ConversionResult::fail(
                            url,
                            Some(out.to_path_buf()),
                            format!("Failed to create output directory: {e}"),
                            started.elapsed().as_millis() as u64,
                        );
                    }
                    if let Err(e) = std::fs::write(out, &markdown) {
                        return ConversionResult::fail(
                            url,
                            Some(out.to_path_buf()),
                            format!("Failed to write transcript: {e}"),
                            started.elapsed().as_millis() as u64,
                        );
                    }
                }
                ConversionResult::ok(
                    url,
                    output_path.map(Path::to_path_buf),
                    engine,
                    markdown,
                    started.elapsed().as_millis() as u64,
                )
            }
            Err(err) => ConversionResult::fail(
                url,
                output_path.map(Path::to_path_buf),
                err.to_string(),
                started.elapsed().as_millis() as u64,
            ),
        }
    }

    /// Convert any HTTP(S) URL (YouTube, web page, RSS/Atom feed) to Markdown.
    pub async fn convert_url(&self, url: &str, output_path: Option<&Path>) -> ConversionResult {
        if youtube::is_youtube_url(url) {
            return self.convert_youtube(url, output_path).await;
        }

        let started = Instant::now();
        match web::convert_http_url(url).await {
            Ok((markdown, engine)) => {
                if let Some(out) = output_path {
                    if let Some(parent) = out.parent()
                        && !parent.as_os_str().is_empty()
                        && let Err(e) = std::fs::create_dir_all(parent)
                    {
                        return ConversionResult::fail(
                            url,
                            Some(out.to_path_buf()),
                            format!("Failed to create output directory: {e}"),
                            started.elapsed().as_millis() as u64,
                        );
                    }
                    if let Err(e) = std::fs::write(out, &markdown) {
                        return ConversionResult::fail(
                            url,
                            Some(out.to_path_buf()),
                            format!("Failed to write output: {e}"),
                            started.elapsed().as_millis() as u64,
                        );
                    }
                }
                ConversionResult::ok(
                    url,
                    output_path.map(Path::to_path_buf),
                    engine,
                    markdown,
                    started.elapsed().as_millis() as u64,
                )
            }
            Err(err) => ConversionResult::fail(
                url,
                output_path.map(Path::to_path_buf),
                err.to_string(),
                started.elapsed().as_millis() as u64,
            ),
        }
    }
}

fn build_skip_globset(custom_patterns: &[String]) -> GlobSet {
    let mut builder = GlobSetBuilder::new();
    for pat in DEFAULT_SKIP_PATTERNS {
        if let Ok(g) = Glob::new(pat) {
            builder.add(g);
        }
    }
    for pat in custom_patterns {
        let trimmed = pat.trim();
        if trimmed.is_empty() {
            continue;
        }
        // Normalize trailing slash directory patterns like "drafts/" -> "drafts/**"
        let normalized = if let Some(stripped) = trimmed.strip_suffix('/') {
            format!("{stripped}/**")
        } else {
            trimmed.to_string()
        };
        if let Ok(g) = Glob::new(&normalized) {
            builder.add(g);
        }
        if !normalized.starts_with("**/")
            && let Ok(g) = Glob::new(&format!("**/{normalized}"))
        {
            builder.add(g);
        }
    }
    builder.build().unwrap_or_else(|_| GlobSet::empty())
}

fn collect_files_recursive(dir: &Path, out: &mut Vec<PathBuf>) -> std::io::Result<()> {
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let file_type = entry.file_type()?;
        if file_type.is_symlink() {
            continue;
        }
        if file_type.is_dir() {
            if let Some(name) = path.file_name().and_then(|n| n.to_str())
                && matches!(
                    name,
                    ".git" | "node_modules" | "__pycache__" | ".venv" | "venv" | "target"
                )
            {
                continue;
            }
            collect_files_recursive(&path, out)?;
        } else if file_type.is_file() {
            out.push(path);
        }
    }
    Ok(())
}
