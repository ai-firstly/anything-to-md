# MCP Server & Agent Integration Guide

`anything-to-md` 内置基于官方 Rust SDK（`rmcp`）实现的 stdio MCP Server，启动耗时毫秒级，无需 Python 运行时或虚拟环境即可接入 Claude Code、Cursor、Claude Desktop、AionUI 等客户端。

---

## 1. 启动方式

构建或安装后（`make release` 或 `make install`），以下三种命令等价：

```bash
# 方式一：专用 MCP 二进制
anything-to-md-mcp

# 方式二：主 CLI 子命令
anything-to-md mcp

# 方式三：短命令别名
atmd mcp
```

---

## 2. 客户端配置示例

### Claude Code / Cursor / Windsurf (`mcpServers`)

```json
{
  "mcpServers": {
    "anything-to-md": {
      "command": "/Users/your-name/.cargo/bin/anything-to-md-mcp",
      "env": {
        "PATH": "/opt/homebrew/bin:/usr/local/bin:/usr/bin:/bin",
        "ANYTHING_TO_MD_OCR_MODELS": "/path/to/paddleocr-onnx-models",
        "ANYTHING_TO_MD_WHISPER_MODEL": "/path/to/ggml-base.bin"
      }
    }
  }
}
```

> **提示**：macOS/Linux 桌面端 GUI 客户端（如 Claude Desktop、Cursor）启动子进程时默认 `PATH` 可能不包含 `/opt/homebrew/bin`。建议在 `env.PATH` 中显式补充 Homebrew 路径，确保 `ffmpeg`、`tesseract`、`yt-dlp`、`pdftoppm` 能被自动发现。

### AionUI (`yaml`)

```yaml
mcp_servers:
  - name: anything-to-md
    command: anything-to-md-mcp
    enabled: true
```

---

## 3. 可用 MCP 工具列表

所有工具均返回结构化 JSON 字符串，方便 LLM Agent 解析成功状态、引擎信息、文件路径与 Markdown 正文。

### 3.1 `convert_file_to_markdown`

转换单个本地文件或 HTTP(S) / YouTube URL 为 Markdown。

**参数：**

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `file_path` | `string` | 是 | 本地文件路径，或 `http://` / `https://` URL |
| `output_dir` | `string` | 否 | 输出目录（默认与源文件同目录） |
| `output_name` | `string` | 否 | 输出文件名（默认 `<原文件名不含后缀>.md`） |

**返回示例：**

```json
{
  "success": true,
  "source": "/path/to/report.docx",
  "target": "/path/to/output/report.md",
  "engine": "docx-ooxml (pure-rust)",
  "markdown": "# Quarterly Report\n...",
  "error": null,
  "skipped": false,
  "skip_reason": null,
  "duration_ms": 4
}
```

### 3.2 `convert_directory_to_markdown`

并行递归转换整个目录中的支持文件。

**参数：**

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `source_dir` | `string` | 是 | 源目录路径 |
| `target_dir` | `string` | 否 | 目标目录（默认 `<source_dir>/anything-to-md`） |
| `preserve_structure` | `boolean` | 否 | 是否保留原目录层级（默认 `true`） |
| `skip_patterns` | `string[]` | 否 | 额外跳过的 glob 模式列表（如 `["*.tmp", "draft_*"]`） |

**返回示例：**

```json
{
  "source_dir": "/docs",
  "target_dir": "/docs/anything-to-md",
  "total_files": 12,
  "converted": 12,
  "skipped": 5,
  "failed": 0,
  "success_rate": 100.0,
  "duration_ms": 148,
  "results": [
    {
      "source": "/docs/spec.pdf",
      "target": "/docs/anything-to-md/spec.pdf.md",
      "engine": "pdf-extract (pure-rust)",
      "success": true,
      "skipped": false,
      "skip_reason": null,
      "error": null,
      "duration_ms": 23
    }
  ]
}
```

### 3.3 `convert_youtube_to_markdown`

提取 YouTube 视频字幕并输出带时间戳的 Markdown。

**参数：**

| 参数 | 类型 | 必填 | 说明 |
|---|---|---|---|
| `url` | `string` | 是 | YouTube 视频链接（支持 `watch?v=`、`youtu.be/`、`/shorts/`、`/live/`） |
| `output_path` | `string` | 否 | 可选输出文件路径；未指定时仅在 JSON 中返回 `markdown` |

### 3.4 `get_supported_formats`

无参数，返回按文档、网页、电子书、数据、图片、音频、视频、代码、URL 分类的支持扩展名列表。

### 3.5 `get_backend_status`

无参数，返回当前二进制编译的 Cargo Feature 状态以及本机探测到的外部工具路径（等价于 `anything-to-md doctor --json`），便于 Agent 诊断 OCR/视频/PDF 能力是否就绪。

---

## 4. 调试技巧

- **开启诊断日志**：设置 `RUST_LOG=anything_to_md=debug`（日志仅打印到 `stderr`，不会破坏 stdio JSON-RPC 协议）。
- **快速冒烟测试**：运行 `cargo test mcp_server_stdio_handshake_and_tools` 可自动验证 `initialize` → `tools/list` → `tools/call` 全流程。
