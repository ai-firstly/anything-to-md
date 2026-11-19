use crate::config::{BackendStatus, ConverterConfig};
use crate::converter::AnythingToMd;
use crate::types::SupportedFormats;
use rmcp::{
    ServerHandler, ServiceExt,
    handler::server::{router::tool::ToolRouter, wrapper::Parameters},
    model::{Implementation, ServerCapabilities, ServerConfig},
    schemars, tool, tool_handler, tool_router,
    transport::stdio,
};
use serde::Deserialize;
use serde_json::json;
use std::path::PathBuf;

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ConvertFileArgs {
    /// Local file path or HTTP(S)/YouTube URL to convert to Markdown.
    pub file_path: String,
    /// Optional output directory (defaults to the source file's directory).
    #[serde(default)]
    pub output_dir: Option<String>,
    /// Optional output filename (defaults to `<original_stem>.md`).
    #[serde(default)]
    pub output_name: Option<String>,
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ConvertDirectoryArgs {
    /// Source directory to scan recursively.
    pub source_dir: String,
    /// Target directory for generated `.md` files (default: `<source_dir>/anything-to-md`).
    #[serde(default)]
    pub target_dir: Option<String>,
    /// Keep the original subdirectory hierarchy (default: true).
    #[serde(default = "default_true")]
    pub preserve_structure: bool,
    /// Additional glob patterns to skip.
    #[serde(default)]
    pub skip_patterns: Option<Vec<String>>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ConvertYoutubeArgs {
    /// YouTube video URL (`youtube.com/watch?v=...`, `youtu.be/...`, `/shorts/...`).
    pub url: String,
    /// Optional local file path to save the extracted Markdown transcript.
    #[serde(default)]
    pub output_path: Option<String>,
}

#[derive(Clone)]
pub struct AnythingToMdServer {
    config: ConverterConfig,
    tool_router: ToolRouter<Self>,
}

impl Default for AnythingToMdServer {
    fn default() -> Self {
        Self::new(ConverterConfig::default())
    }
}

#[tool_router]
impl AnythingToMdServer {
    pub fn new(config: ConverterConfig) -> Self {
        Self {
            config,
            tool_router: Self::tool_router(),
        }
    }

    #[tool(
        description = "Convert a single file (PDF, DOCX, XLSX, PPTX, HTML, EPUB, CSV, JSON, IPYNB, image OCR, audio, video) or URL to LLM-ready Markdown."
    )]
    async fn convert_file_to_markdown(
        &self,
        Parameters(args): Parameters<ConvertFileArgs>,
    ) -> String {
        let converter = AnythingToMd::new(self.config.clone());

        // Support passing URLs directly via file_path (matches Python MCP tool contract)
        if args.file_path.starts_with("http://") || args.file_path.starts_with("https://") {
            let out_path = args.output_dir.as_ref().map(|dir| {
                let name = args
                    .output_name
                    .clone()
                    .unwrap_or_else(|| "url_output.md".to_string());
                PathBuf::from(dir).join(if name.ends_with(".md") {
                    name
                } else {
                    format!("{name}.md")
                })
            });
            let res = converter
                .convert_url(&args.file_path, out_path.as_deref())
                .await;
            return serialize_conversion_result(&res);
        }

        let res = tokio::task::spawn_blocking(move || {
            let source = PathBuf::from(&args.file_path);
            let out_dir = args.output_dir.map(PathBuf::from);
            converter.convert_file(&source, out_dir.as_deref(), args.output_name.as_deref())
        })
        .await;

        match res {
            Ok(result) => serialize_conversion_result(&result),
            Err(err) => json!({
                "success": false,
                "error": format!("Worker task panicked: {err}")
            })
            .to_string(),
        }
    }

    #[tool(
        description = "Recursively convert all supported files in a directory to Markdown in parallel, preserving directory structure or using flat output."
    )]
    async fn convert_directory_to_markdown(
        &self,
        Parameters(args): Parameters<ConvertDirectoryArgs>,
    ) -> String {
        let mut cfg = self.config.clone();
        cfg.verbose = false;
        if let Some(patterns) = args.skip_patterns {
            cfg.skip_patterns.extend(patterns);
        }
        let converter = AnythingToMd::new(cfg);

        let res = tokio::task::spawn_blocking(move || {
            let source_path = PathBuf::from(&args.source_dir);
            let target_path = args
                .target_dir
                .map(PathBuf::from)
                .unwrap_or_else(|| source_path.join("anything-to-md"));
            converter.convert_directory(&source_path, &target_path, args.preserve_structure)
        })
        .await;

        match res {
            Ok(Ok(batch)) => {
                let results_list: Vec<_> = batch
                    .results
                    .iter()
                    .map(|r| {
                        json!({
                            "source": r.source_path,
                            "target": r.target_path.as_ref().map(|p| p.display().to_string()),
                            "engine": r.engine,
                            "success": r.success,
                            "skipped": r.skipped,
                            "skip_reason": r.skip_reason,
                            "error": r.error,
                            "duration_ms": r.duration_ms,
                        })
                    })
                    .collect();

                serde_json::to_string_pretty(&json!({
                    "source_dir": batch.source_dir.display().to_string(),
                    "target_dir": batch.target_dir.display().to_string(),
                    "total_files": batch.total_files,
                    "converted": batch.converted,
                    "skipped": batch.skipped,
                    "failed": batch.failed,
                    "success_rate": batch.success_rate(),
                    "duration_ms": batch.duration_ms,
                    "results": results_list,
                }))
                .unwrap_or_default()
            }
            Ok(Err(err)) => json!({ "success": false, "error": err.to_string() }).to_string(),
            Err(err) => {
                json!({ "success": false, "error": format!("Worker task panicked: {err}") })
                    .to_string()
            }
        }
    }

    #[tool(
        description = "Extract a YouTube video transcript into structured Markdown with timestamps (uses pure-Rust InnerTube API with optional yt-dlp fallback)."
    )]
    async fn convert_youtube_to_markdown(
        &self,
        Parameters(args): Parameters<ConvertYoutubeArgs>,
    ) -> String {
        let converter = AnythingToMd::new(self.config.clone());
        let out_path = args.output_path.map(PathBuf::from);
        let res = converter
            .convert_youtube(&args.url, out_path.as_deref())
            .await;
        serialize_conversion_result(&res)
    }

    #[tool(
        description = "Get the categorized list of file formats and URLs supported for Markdown conversion."
    )]
    async fn get_supported_formats(&self) -> String {
        serde_json::to_string_pretty(&SupportedFormats::default()).unwrap_or_default()
    }

    #[tool(
        description = "Inspect compiled Rust features and detected external tools (ffmpeg, mineru, tesseract, yt-dlp, whisper)."
    )]
    async fn get_backend_status(&self) -> String {
        let status = BackendStatus::detect(&self.config);
        serde_json::to_string_pretty(&status).unwrap_or_default()
    }
}

#[tool_handler(router = self.tool_router)]
impl ServerHandler for AnythingToMdServer {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_instructions(
                "Convert local files (PDF, Office, HTML, EPUB, CSV, JSON, IPYNB, images, audio, video) \
                 and URLs/YouTube videos into clean LLM-ready Markdown.",
            );
        info.server_info = Implementation::new("anything-to-md", env!("CARGO_PKG_VERSION"));
        info
    }
}

fn serialize_conversion_result(r: &crate::types::ConversionResult) -> String {
    serde_json::to_string_pretty(&json!({
        "success": r.success,
        "source": r.source_path,
        "target": r.target_path.as_ref().map(|p| p.display().to_string()),
        "engine": r.engine,
        "markdown": r.markdown,
        "error": r.error,
        "skipped": r.skipped,
        "skip_reason": r.skip_reason,
        "duration_ms": r.duration_ms,
    }))
    .unwrap_or_default()
}

/// Start the MCP server on stdio transport.
pub async fn run_mcp_stdio(config: ConverterConfig) -> anyhow::Result<()> {
    let server = AnythingToMdServer::new(config);
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}
