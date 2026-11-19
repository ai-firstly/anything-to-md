# Architecture Guide

本文档说明 `anything-to-md`（Rust 版）的系统设计、模块职责、降级链策略与扩展方式。

## 1. 设计原则（方案 A：实用型 Rust 混合架构）

相比将所有重型多媒体与深度学习工具链强行用纯 Rust 重写，本项目采用**分层解耦**策略：

1. **默认零 C++ 构建依赖**：开箱即用即可通过 `cargo build --release` 编译出全部纯 Rust 文档/电子书/网页/数据/文本 PDF 解析器、并发批处理引擎、视频智能路由编排与官方 `rmcp` MCP Server，全链路仅使用 MIT / Apache-2.0 兼容依赖。
2. **原生 AI 推理通过 Cargo Feature 按需启用**：
   - `ocr-onnx`：集成 `oar-ocr`（ONNX Runtime + PaddleOCR），可选 `CoreML` / `CUDA`。
   - `whisper`：集成 `whisper-rs`（`whisper.cpp`），可选 `Metal` / `CUDA`。
3. **外部高阶工具零配置自动探测与优雅降级**：运行时通过 `PATH` 自动检测 `ffmpeg`、`ffprobe`、`tesseract`、`pdftoppm`、`mineru`、`yt-dlp`、`whisper-cli`；存在则自动增强，不存在则无感回退到 Rust 原生引擎。

---

## 2. 目录与模块映射

```text
src/
├── lib.rs                    # 库入口与公共 API 导出
├── config.rs                 # ConverterConfig 与 BackendStatus 环境/工具探测
├── types.rs                  # ConversionResult / BatchResult / SupportedFormats
├── error.rs                  # 统一错误类型 ConvertError
├── converter.rs              # AnythingToMd 编排核心 + rayon 并发批处理
├── report.rs                 # Markdown 批处理报告生成器
├── cli.rs                    # clap CLI 定义与终端表格渲染
├── mcp.rs                    # 官方 rmcp stdio MCP Server（5 个工具）
├── bin/
│   ├── anything-to-md.rs     # 主 CLI 可执行文件
│   ├── atmd.rs               # CLI 短命令别名可执行文件（`atmd`）
│   └── anything-to-md-mcp.rs # 独立 MCP Server 可执行文件
├── ocr/
│   └── mod.rs                # OcrBackend trait + OnnxPaddleOcr + TesseractCliOcr + AutoOcr
├── transcribe/
│   └── mod.rs                # WhisperRsTranscriber + WhisperCliTranscriber + AutoTranscriber
├── video/
│   ├── mod.rs                # VideoRouter（4 阶段路由编排）
│   ├── probe.rs              # Phase 1: ffprobe 轨道探测 + 采样帧 OCR
│   ├── subtitle.rs           # SRT / WebVTT 解析 + ffmpeg 内嵌字幕提取
│   ├── frames.rs             # ffmpeg 场景变化抽帧 + image_hasher pHash 去重 + 关键帧 OCR
│   └── fusion.rs             # Phase 4: 时间轴对齐 + similar 相似度去重 + Markdown 渲染
└── formats/
    ├── mod.rs                # FormatKind 扩展名分类与批处理默认跳过列表
    ├── office.rs             # DOCX / PPTX / XLSX / XLS / XLSB / ODS / ODT / ODP
    ├── pdf.rs                # 四级 PDF 转换降级链
    ├── web.rs                # HTML / 纯 Rust EPUB / RSS & Atom / HTTP URL
    ├── data.rs               # CSV / TSV / JSON / XML / IPYNB / SRT / RTF / 代码与文本
    ├── image.rs              # 图片元数据 + AutoOcr
    ├── audio.rs              # 音频归一化 + AutoTranscriber
    └── youtube.rs            # 纯 Rust InnerTube API + yt-dlp CLI 兜底
```

---

## 3. 多级降级链设计

### 3.1 PDF 四级引擎（`src/formats/pdf.rs`）

```text
PDF 输入
  ├─ [Tier 1] mineru CLI（若本机已安装且未传 --no-mineru）
  │            版面检测 + 中文 OCR + 表格 + LaTeX 公式 + 自动复制 images/
  ├─ [Tier 2] pdf-extract（纯 Rust，使用 catch_unwind 隔离异常 PDF）
  ├─ [Tier 3] lopdf 逐页文本提取
  └─ [Tier 4] 若原生文本层字符数 < 30（判定为扫描件）：
               pdftoppm 栅格化为 200 DPI PNG → AutoOcr 逐页识别
```

### 3.2 视频 4 阶段智能路由（`src/video/`）

```text
PROBE (ffprobe 轨道 + 旁白字幕 + 5 帧采样 OCR)
  │
  ▼
DECIDE (自动选择最小成本策略)
  ├─ 有内嵌字幕且无画面文字  → embedded_subtitle
  ├─ 有旁白 .srt/.vtt 且无画面文字 → sidecar_subtitle
  ├─ 有音频且有画面文字      → hybrid
  ├─ 纯音频（播客/访谈）     → audio_transcribe
  ├─ 纯画面文字（无声录屏）  → visual_ocr
  └─ 未知/兜底              → full_pipeline
  │
  ▼
EXTRACT
  ├─ 字幕：读取旁白文件或 ffmpeg 提取内嵌轨道
  ├─ 音频：ffmpeg 转为 16kHz 单声道 WAV → AutoTranscriber
  └─ 画面：ffmpeg select='gt(scene,threshold)' 抽场景帧 → DCT pHash 汉明距离去重 → AutoOcr
  │
  ▼
FUSE
  └─ 按时间戳排序 + similar::TextDiff 字符级相似度去重（优先级：Subtitle > Audio > OCR）
```

### 3.3 YouTube 双级抓取（`src/formats/youtube.rs`）

1. **Tier 1（纯 Rust）**：直连 YouTube InnerTube `/youtubei/v1/player` 接口，按 `preferred_languages` 优先选择人工字幕，其次自动字幕，解析 timedtext XML 生成带时间戳 Markdown。
2. **Tier 2（可选兜底）**：若遇到年龄限制、地区风控或 PO Token 拦截，且本机检测到 `yt-dlp`（未禁用 `--no-yt-dlp`），自动调用 `yt-dlp --skip-download --write-subs --write-auto-subs` 下载字幕并解析。

---

## 4. 并发与异步模型

- **批量目录转换（`AnythingToMd::convert_directory`）**：
  - 使用 `rayon` 并行遍历待转换文件，支持通过 `-j / --jobs` 显式限制线程数（避免大 PDF/视频任务打满 CPU 内存）。
  - 若目标输出目录位于源目录内部（例如默认 `<source>/anything-to-md`），扫描阶段自动排除目标目录，防止递归重复转换。
- **MCP Server（`src/mcp.rs`）**：
  - 基于 `tokio` 异步运行时与 `rmcp` stdio 传输。
  - 所有同步 CPU/IO 密集转换（`convert_file` / `convert_directory`）均通过 `tokio::task::spawn_blocking` 派发到阻塞线程池，防止阻塞 JSON-RPC 心跳与并发请求。
  - 所有日志严格输出到 `stderr`，确保 `stdout` 仅包含合法的 MCP JSON-RPC 帧。

---

## 5. 如何扩展新格式或新后端

1. **新增文件格式**：
   - 在 `src/formats/mod.rs` 的 `FormatKind` 枚举中添加变体并更新 `FormatKind::from_path`。
   - 在 `src/formats/` 下实现转换函数，返回 `ConvertResult<(String, &'static str)>`（Markdown 内容与引擎标识）。
   - 在 `src/converter.rs` 的 `convert_file_to_string` 中接入分支，并更新 `src/types.rs` 的 `SupportedFormats`。
   - 在 `tests/integration_tests.rs` 中补充端到端测试用例。
2. **新增 OCR / ASR 后端**：
   - OCR：实现 `src/ocr/mod.rs` 中的 `OcrBackend` trait，并在 `AutoOcr` 中按优先级注册。
   - ASR：在 `src/transcribe/mod.rs` 的 `AutoTranscriber` 调度链中追加新实现。
