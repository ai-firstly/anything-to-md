# Changelog

All notable changes to this project will be documented in this file.

## [0.3.0] - 2026-11-19

### Added
- **Rust 原生重构（方案 A 混合架构）**：默认编译零 C++ 构建依赖，提供单二进制 CLI（`anything-to-md` 及短命令别名 `atmd`）与独立 MCP Server（`anything-to-md-mcp`）。
- **纯 Rust 多格式转换引擎**：
  - Office：DOCX（标题/粗斜体/超链接/列表/表格）、PPTX（按页号排序/表格/备注）、XLSX/XLSM/XLS/XLSB/ODS（`calamine`）、ODT/ODP。
  - PDF 四级降级链：`mineru` CLI（可选）→ `pdf-extract` → `lopdf` → `pdftoppm + AutoOcr`（扫描件兜底）。
  - Web / eBook：HTML（`htmd`）、MIT 许可纯 Rust EPUB 解析器、RSS/Atom 订阅解析、HTTP(S) 网页抓取。
  - Data / Code：CSV/TSV、Jupyter `.ipynb`、JSON、XML、SRT/VTT、RTF、源码与文本。
- **并发目录批处理**：基于 `rayon` 多线程并发与 `globset` 忽略规则，支持 `--jobs`、`--flat`、`--skip` 与 `--report`。
- **4 阶段视频智能路由（PROBE → DECIDE → EXTRACT → FUSE）**：结合 `ffprobe`/`ffmpeg` 场景检测、`image_hasher` DCT pHash 去重与 `similar` 文本相似度融合。
- **统一 OCR & ASR 抽象**：
  - 可选 Cargo Feature：`ocr-onnx`（`oar-ocr` + CoreML/CUDA）与 `whisper`（`whisper-rs` + Metal/CUDA）。
  - 外部工具自动探测：`tesseract`（自动检测 `chi_sim+eng`）、`whisper-cli`、`ffmpeg`、`mineru`、`yt-dlp`、`pdftoppm`。
- **纯 Rust YouTube InnerTube 字幕抓取 + `yt-dlp` 自动兜底**。
- **官方 `rmcp` MCP Server**：暴露 5 个 stdio 工具（含新增 `get_backend_status`）及 `anything-to-md doctor` 环境诊断命令。
- **工程化配套**：`Makefile`、完整集成测试套件（含真实 FFmpeg 与 MCP stdio 握手测试）及架构/MCP/模型文档。
