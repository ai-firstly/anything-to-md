use crate::config::{BackendStatus, ConverterConfig};
use crate::converter::AnythingToMd;
use crate::mcp::run_mcp_stdio;
use crate::report::write_batch_report;
use crate::types::SupportedFormats;
use clap::{Parser, Subcommand};
use comfy_table::{Cell, Color, Table, presets::UTF8_FULL};
use std::path::PathBuf;
use std::process::ExitCode;

#[derive(Debug, Parser)]
#[command(
    name = "anything-to-md",
    version,
    about = "Convert any file or URL to LLM-ready Markdown (Rust CLI + MCP Server)"
)]
pub struct Cli {
    /// Disable automatic external MinerU CLI lookup for PDFs.
    #[arg(long, global = true)]
    pub no_mineru: bool,

    /// Disable automatic external yt-dlp fallback for YouTube URLs.
    #[arg(long, global = true)]
    pub no_yt_dlp: bool,

    /// Suppress non-essential status logs on stderr.
    #[arg(short, long, global = true)]
    pub quiet: bool,

    #[command(subcommand)]
    pub command: Commands,
}

#[derive(Debug, Subcommand)]
pub enum Commands {
    /// Convert a single file to Markdown
    File {
        /// Path to the input file
        file: PathBuf,
        /// Output directory (defaults to the source file's parent directory)
        #[arg(short = 'o', long = "output-dir")]
        output_dir: Option<PathBuf>,
        /// Output filename (defaults to `<stem>.md`)
        #[arg(short = 'n', long = "output-name")]
        output_name: Option<String>,
        /// Print converted Markdown to stdout
        #[arg(short = 'p', long = "print-output")]
        print_output: bool,
    },

    /// Recursively convert all supported files in a directory (parallel)
    Dir {
        /// Source directory to scan
        source: PathBuf,
        /// Target directory (defaults to `<source>/anything-to-md`)
        target: Option<PathBuf>,
        /// Output all files into a flat directory instead of preserving subdirectories
        #[arg(long)]
        flat: bool,
        /// Additional glob patterns to skip (repeatable)
        #[arg(long = "skip")]
        skip: Vec<String>,
        /// Write a detailed Markdown conversion report (`conversion_report.md`)
        #[arg(long)]
        report: bool,
        /// Parallel worker threads (0 = auto)
        #[arg(short = 'j', long, default_value_t = 0)]
        jobs: usize,
    },

    /// Extract a YouTube video transcript as Markdown
    #[command(visible_alias = "yt")]
    Youtube {
        /// YouTube video URL
        url: String,
        /// Optional output file path
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
        /// Print extracted transcript to stdout
        #[arg(short = 'p', long = "print-output")]
        print_output: bool,
        /// Comma-separated preferred caption languages (e.g. `zh-Hans,en`)
        #[arg(long)]
        lang: Option<String>,
    },

    /// Fetch and convert any HTTP(S) web page or RSS/Atom feed to Markdown
    Url {
        /// HTTP(S) URL
        url: String,
        /// Optional output file path
        #[arg(short = 'o', long)]
        output: Option<PathBuf>,
        /// Print converted Markdown to stdout
        #[arg(short = 'p', long = "print-output")]
        print_output: bool,
    },

    /// List all supported file formats
    #[command(visible_alias = "list")]
    Formats,

    /// Check compiled native features and detected external tools
    Doctor {
        /// Output machine-readable JSON
        #[arg(long)]
        json: bool,
    },

    /// Start the MCP server over stdio transport
    Mcp,
}

/// Shared entrypoint for both `anything-to-md` and its short alias `atmd`.
pub async fn main_cli() -> ExitCode {
    tracing_subscriber::fmt()
        .with_env_filter(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| tracing_subscriber::EnvFilter::new("warn")),
        )
        .with_writer(std::io::stderr)
        .init();

    match run_cli().await {
        Ok(code) => ExitCode::from(code as u8),
        Err(err) => {
            eprintln!("Error: {err:#}");
            ExitCode::FAILURE
        }
    }
}

pub async fn run_cli() -> anyhow::Result<i32> {
    let cli = Cli::parse();

    let mut config = ConverterConfig {
        verbose: !cli.quiet,
        enable_mineru: !cli.no_mineru,
        enable_yt_dlp: !cli.no_yt_dlp,
        ..ConverterConfig::default()
    };

    match cli.command {
        Commands::File {
            file,
            output_dir,
            output_name,
            print_output,
        } => {
            let converter = AnythingToMd::new(config);
            let res = converter.convert_file(&file, output_dir.as_deref(), output_name.as_deref());
            if res.success {
                if !cli.quiet {
                    eprintln!(
                        "✓ Converted ({}, {} ms) → {}",
                        res.engine.as_deref().unwrap_or("unknown"),
                        res.duration_ms,
                        res.target_path
                            .as_ref()
                            .map(|p| p.display().to_string())
                            .unwrap_or_default()
                    );
                }
                if print_output && let Some(md) = res.markdown {
                    println!("{md}");
                }
                Ok(0)
            } else {
                eprintln!(
                    "✗ Conversion failed: {}",
                    res.error.unwrap_or_else(|| "unknown error".into())
                );
                Ok(1)
            }
        }

        Commands::Dir {
            source,
            target,
            flat,
            skip,
            report,
            jobs,
        } => {
            config.skip_patterns = skip;
            config.jobs = jobs;
            let target_dir = target.unwrap_or_else(|| source.join("anything-to-md"));
            let converter = AnythingToMd::new(config);

            let batch = converter.convert_directory(&source, &target_dir, !flat)?;

            if !cli.quiet {
                eprintln!(
                    "Done in {} ms: {} converted, {} skipped, {} failed ({:.1}% success)",
                    batch.duration_ms,
                    batch.converted,
                    batch.skipped,
                    batch.failed,
                    batch.success_rate()
                );
            }

            if report {
                let report_path = batch.target_dir.join("conversion_report.md");
                write_batch_report(&batch, &report_path)?;
                if !cli.quiet {
                    eprintln!("Report saved to: {}", report_path.display());
                }
            }

            Ok(if batch.failed == 0 { 0 } else { 1 })
        }

        Commands::Youtube {
            url,
            output,
            print_output,
            lang,
        } => {
            if let Some(langs) = lang {
                config.preferred_languages = langs
                    .split(',')
                    .map(|s| s.trim().to_string())
                    .filter(|s| !s.is_empty())
                    .collect();
            }
            let converter = AnythingToMd::new(config);
            let res = converter.convert_youtube(&url, output.as_deref()).await;
            if res.success {
                if !cli.quiet {
                    eprintln!(
                        "✓ Extracted YouTube transcript ({}, {} ms)",
                        res.engine.as_deref().unwrap_or("unknown"),
                        res.duration_ms
                    );
                    if let Some(out) = &res.target_path {
                        eprintln!("  Saved to: {}", out.display());
                    }
                }
                if (print_output || output.is_none())
                    && let Some(md) = res.markdown
                {
                    println!("{md}");
                }
                Ok(0)
            } else {
                eprintln!(
                    "✗ YouTube extraction failed: {}",
                    res.error.unwrap_or_else(|| "unknown error".into())
                );
                Ok(1)
            }
        }

        Commands::Url {
            url,
            output,
            print_output,
        } => {
            let converter = AnythingToMd::new(config);
            let res = converter.convert_url(&url, output.as_deref()).await;
            if res.success {
                if !cli.quiet {
                    eprintln!(
                        "✓ Converted URL ({}, {} ms)",
                        res.engine.as_deref().unwrap_or("unknown"),
                        res.duration_ms
                    );
                    if let Some(out) = &res.target_path {
                        eprintln!("  Saved to: {}", out.display());
                    }
                }
                if (print_output || output.is_none())
                    && let Some(md) = res.markdown
                {
                    println!("{md}");
                }
                Ok(0)
            } else {
                eprintln!(
                    "✗ URL conversion failed: {}",
                    res.error.unwrap_or_else(|| "unknown error".into())
                );
                Ok(1)
            }
        }

        Commands::Formats => {
            print_formats_table();
            Ok(0)
        }

        Commands::Doctor { json } => {
            let status = BackendStatus::detect(&config);
            if json {
                println!("{}", serde_json::to_string_pretty(&status)?);
            } else {
                print_doctor_table(&status);
            }
            Ok(0)
        }

        Commands::Mcp => {
            config.verbose = false;
            run_mcp_stdio(config).await?;
            Ok(0)
        }
    }
}

fn print_formats_table() {
    let f = SupportedFormats::default();
    let mut table = Table::new();
    table
        .load_style(UTF8_FULL.with_rounded_corners())
        .set_header(vec!["Category", "Extensions / Targets"]);

    let rows = [
        ("Documents", f.documents.join(", ")),
        ("Web", f.web.join(", ")),
        ("eBooks", f.ebooks.join(", ")),
        ("Data", f.data.join(", ")),
        ("Images (OCR)", f.images.join(", ")),
        ("Audio (ASR)", f.audio.join(", ")),
        ("Video (Router)", f.video.join(", ")),
        ("Code", f.code.join(", ")),
        ("Other", f.other.join(", ")),
        ("URLs", f.urls.join(", ")),
    ];

    for (cat, exts) in rows {
        table.add_row(vec![
            Cell::new(cat).fg(Color::Cyan),
            Cell::new(exts).fg(Color::Green),
        ]);
    }
    println!("{table}");
}

fn print_doctor_table(status: &BackendStatus) {
    let mut table = Table::new();
    table
        .load_style(UTF8_FULL.with_rounded_corners())
        .set_header(vec!["Component", "Status", "Detail / Path"]);

    let feat_row = |name: &str, enabled: bool, detail: &str| {
        vec![
            Cell::new(name),
            if enabled {
                Cell::new("ENABLED").fg(Color::Green)
            } else {
                Cell::new("OPTIONAL").fg(Color::Yellow)
            },
            Cell::new(detail),
        ]
    };

    table.add_row(feat_row(
        "Pure-Rust Documents",
        status.compiled_features.pure_rust_documents,
        "PDF, DOCX, PPTX, XLSX/XLS/ODS, ODT/ODP, HTML, EPUB, CSV, IPYNB",
    ));
    table.add_row(feat_row(
        "MCP Server (rmcp)",
        status.compiled_features.mcp_server,
        "stdio transport (`atmd mcp` / `anything-to-md mcp` / `anything-to-md-mcp`)",
    ));
    table.add_row(feat_row(
        "Native ONNX OCR (oar-ocr)",
        status.compiled_features.ocr_onnx,
        status
            .env_paths
            .ocr_model_dir
            .as_deref()
            .unwrap_or("compile with `--features ocr-onnx`, set ANYTHING_TO_MD_OCR_MODELS"),
    ));
    table.add_row(feat_row(
        "Native Whisper (whisper-rs)",
        status.compiled_features.whisper_native,
        status
            .env_paths
            .whisper_model
            .as_deref()
            .unwrap_or("compile with `--features whisper`, set ANYTHING_TO_MD_WHISPER_MODEL"),
    ));

    let tool_row = |name: &str, path: &Option<String>, hint: &str| {
        vec![
            Cell::new(name),
            if path.is_some() {
                Cell::new("FOUND").fg(Color::Green)
            } else {
                Cell::new("NOT FOUND").fg(Color::DarkGrey)
            },
            Cell::new(path.as_deref().unwrap_or(hint)),
        ]
    };

    table.add_row(tool_row(
        "ffmpeg",
        &status.external_tools.ffmpeg,
        "required for video/audio extraction",
    ));
    table.add_row(tool_row(
        "ffprobe",
        &status.external_tools.ffprobe,
        "required for video probing",
    ));
    table.add_row(tool_row(
        "tesseract",
        &status.external_tools.tesseract,
        "optional CLI OCR fallback",
    ));
    table.add_row(tool_row(
        "mineru",
        &status.external_tools.mineru,
        "optional high-accuracy PDF layout/formula backend",
    ));
    table.add_row(tool_row(
        "yt-dlp",
        &status.external_tools.yt_dlp,
        "optional YouTube subtitle fallback",
    ));
    table.add_row(tool_row(
        "whisper-cli / whisper",
        &status.external_tools.whisper_cli,
        "optional CLI audio transcription fallback",
    ));
    table.add_row(tool_row(
        "pdftoppm",
        &status.external_tools.pdftoppm,
        "optional rasterizer for scanned PDF OCR fallback",
    ));

    println!("anything-to-md v{}\n{table}", status.version);
}
