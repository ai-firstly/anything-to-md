# Anything-to-MD (Rust)

[![License: MIT](https://img.shields.io/badge/License-MIT-green.svg)](LICENSE)
[![Rust](https://img.shields.io/badge/Rust-1.100%2B-orange.svg)](https://www.rust-lang.org/)
[![MCP Server](https://img.shields.io/badge/MCP-rmcp%20stdio-6e40c9.svg)](docs/MCP_GUIDE.md)

> 把任何文件变成 AI 能吃的 Markdown —— 高性能 Rust 单二进制 CLI + 官方 MCP Server。

采用 **方案 A（实用型 Rust 混合架构）**：默认编译**零 C++ 构建依赖**、无 Python 虚拟环境烦恼，内置纯 Rust 文档/网页/电子书/数据/文本 PDF 解析器、`rayon` 并发批处理、4 阶段视频智能路由与官方 `rmcp` MCP 服务；原生本地 AI 推理（`oar-ocr` ONNX PaddleOCR、`whisper-rs`）通过 Cargo Feature 按需启用，并自动探测本机可选增强工具（`ffmpeg` / `mineru` / `tesseract` / `yt-dlp` / `whisper-cli` / `pdftoppm`）。

---

## 文档导航

- 📐 **[架构与设计指南](docs/ARCHITECTURE.md)** — 模块拆分、PDF 四级降级链、视频智能路由与扩展指南
- 🔌 **[MCP Server 集成指南](docs/MCP_GUIDE.md)** — Claude Code / Cursor / AionUI 配置与 5 个 MCP 工具完整参考
- 🧠 **[后端特性与模型配置](docs/BACKENDS_AND_MODELS.md)** — Cargo Feature 矩阵、ONNX/Whisper 模型下载与系统工具安装
- 🤖 **[Agent Skill 定义](skill/SKILL.md)** — Agent 工作流复用说明
- 📝 **[更新日志](CHANGELOG.md)** — 版本演进记录

---

## 架构总览

```text
输入文件 / URL
  │
  ├─ PDF ──→ MinerU CLI (可选增强) ──→ pdf-extract (纯 Rust) ──→ lopdf ──→ pdftoppm + AutoOCR (扫描件兜底)
  │
  ├─ Office (DOCX/PPTX/XLSX/XLS/ODS/ODT/ODP) ──→ 纯 Rust OOXML / ODF / calamine 引擎
  │
  ├─ Web / eBook (HTML/EPUB/RSS/Atom/URL) ──→ reqwest + 纯 Rust EPUB + htmd
  │
  ├─ Data / Code (CSV/TSV/JSON/XML/IPYNB/RTF/SRT/代码) ──→ 纯 Rust 结构化转换
  │
  ├─ 图片 ──→ AutoOCR: oar-ocr (ONNX feature) ──→ tesseract CLI
  │
  ├─ 音频 ──→ AutoTranscriber: whisper-rs (native feature) ──→ whisper-cli / whisper
  │
  ├─ 视频 ──→ VideoRouter (PROBE → DECIDE → EXTRACT → FUSE)
  │             ├─ PROBE: ffprobe 轨道检测 + 旁白字幕探测 + 5 帧采样 OCR
  │             ├─ DECIDE: EmbeddedSubtitle / SidecarSubtitle / Hybrid / AudioTranscribe / VisualOcr / FullPipeline
  │             ├─ EXTRACT: ffmpeg 字幕/场景切分 + image_hasher pHash 去重 + AutoOCR + AutoTranscriber
  │             └─ FUSE: 时间轴对齐 + similar 相似度去重（优先级：字幕 > 音频 > OCR）
  │
  └─ YouTube ──→ 纯 Rust InnerTube API ──→ yt-dlp CLI 兜底
```

---

## 快速开始

### 使用 Makefile（推荐）

```bash
# 查看所有可用构建与开发命令
make help

# 默认发布构建（零 C++ 依赖，生成 target/release/anything-to-md、atmd 与 anything-to-md-mcp）
make release

# 安装到 ~/.cargo/bin（同时安装 anything-to-md、短命令 atmd 与 anything-to-md-mcp）
make install

# 运行本地完整 CI（格式检查 + clippy + 单元测试 + 集成测试）
make ci

# 检查本机编译特性与外部工具探测结果
make doctor
```

### 按需启用原生 AI 推理 Feature

```bash
# 原生 ONNX PaddleOCR（无需 cmake）
make build-ocr             # CPU
make build-ocr-coreml      # macOS CoreML
make build-ocr-cuda        # NVIDIA CUDA

# 原生 Whisper（需安装 cmake 与 C++ 工具链）
make build-whisper         # CPU
make build-whisper-metal   # Apple Silicon Metal
make build-whisper-cuda    # NVIDIA CUDA

# 全部原生 AI 能力（也支持任意自定义组合）
make build-full
make install FEATURES=ocr-onnx-coreml
```

模型下载与环境变量配置详见 [docs/BACKENDS_AND_MODELS.md](docs/BACKENDS_AND_MODELS.md)。

---

## CLI 使用示例

安装后可直接使用完整命令 `anything-to-md` 或短命令别名 **`atmd`**（两者功能完全一致）：

```bash
# 检查本机可用引擎与工具链状态
atmd doctor            # 等价于 anything-to-md doctor

# 查看支持的所有格式
atmd formats

# 单文件转换（-p 同时打印 Markdown 到 stdout）
atmd file report.pdf -o ./output -p

# 目录并发批量转换（rayon 多线程 + 生成转换报告）
atmd dir ./my-docs ./my-mds --report -j 4

# 扁平输出 + 自定义忽略规则
atmd dir ./my-docs ./flat-mds --flat --skip "*.tmp" --skip "draft_*"

# YouTube 字幕转写（纯 Rust InnerTube + 自动 yt-dlp 兜底）
atmd youtube "https://www.youtube.com/watch?v=..." -o ./transcript.md --lang zh-Hans,en

# 任意网页 / RSS / Atom 转 Markdown
atmd url "https://example.com/article" -o ./article.md
```

---

## MCP Server 快速配置

支持通过 `anything-to-md-mcp` 或 `anything-to-md mcp` 启动 stdio MCP 服务：

```json
{
  "mcpServers": {
    "anything-to-md": {
      "command": "/Users/your-name/.cargo/bin/anything-to-md-mcp"
    }
  }
}
```

提供 5 个工具：`convert_file_to_markdown`、`convert_directory_to_markdown`、`convert_youtube_to_markdown`、`get_supported_formats`、`get_backend_status`。更多客户端配置与 JSON Schema 见 [docs/MCP_GUIDE.md](docs/MCP_GUIDE.md)。

---

## 作为 Rust 库使用

```rust
use anything_to_md::{AnythingToMd, ConverterConfig};
use std::path::Path;

fn main() {
    let converter = AnythingToMd::new(ConverterConfig::default());
    let res = converter.convert_file(Path::new("report.docx"), Some(Path::new("./out")), None);
    if res.success {
        println!("Engine: {:?}\n{}", res.engine, res.markdown.unwrap_or_default());
    }
}
```

## License

MIT
