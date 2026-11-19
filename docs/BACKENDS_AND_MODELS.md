# Backends, Cargo Features & Models Guide

本文档介绍如何按需启用原生 Rust AI 推理特性（ONNX PaddleOCR / Whisper）以及配置可选外部增强工具。

运行以下命令可随时检查当前环境状态：

```bash
anything-to-md doctor
# 或输出 JSON：
anything-to-md doctor --json
```

---

## 1. Cargo Feature 矩阵

| Feature | 编译依赖 | 能力说明 | 构建命令 |
|---|---|---|---|
| *(default)* | **零 C++ 依赖** | 全套纯 Rust 文档/HTML/EPUB/数据/文本 PDF + 并行批处理 + 视频路由 + MCP + 外部工具自动探测 | `make release` |
| `ocr-onnx` | ONNX Runtime（自动下载预编译库，无需 `cmake`） | 进程内 PaddleOCR ONNX 推理（`oar-ocr`），用于图片、视频关键帧、扫描件 PDF | `make build-ocr` |
| `ocr-onnx-coreml` | macOS CoreML | 在 Apple Silicon 上为 ONNX OCR 启用 CoreML 加速 | `make build-ocr-coreml` |
| `ocr-onnx-cuda` | CUDA Toolkit | 在 NVIDIA GPU 上为 ONNX OCR 启用 CUDA 加速 | `make build-ocr-cuda` |
| `whisper` | **`cmake` + C++ 编译器** | 进程内 `whisper.cpp`（`whisper-rs`）本地语音转写 | `make build-whisper` |
| `whisper-metal` | `cmake` + Xcode CLT | macOS Apple Silicon Metal GPU 加速 Whisper | `make build-whisper-metal` |
| `whisper-cuda` | `cmake` + CUDA Toolkit | NVIDIA CUDA GPU 加速 Whisper | `make build-whisper-cuda` |
| `full` | `ocr-onnx` + `whisper` | 全部原生本地 AI 推理引擎 | `make build-full` |

---

## 2. 原生模型配置

### 2.1 PaddleOCR ONNX 模型（`--features ocr-onnx`）

1. 准备包含检测模型、识别模型与字典文件的目录，支持以下常见命名之一：
   - 检测模型：`det.onnx` / `ch_PP-OCRv4_det_infer.onnx` / `PP-OCRv5_mobile_det.onnx` / `PP-OCRv5_server_det.onnx`
   - 识别模型：`rec.onnx` / `ch_PP-OCRv4_rec_infer.onnx` / `PP-OCRv5_mobile_rec.onnx` / `PP-OCRv5_server_rec.onnx`
   - 字符字典：`dict.txt` / `ppocr_keys_v1.txt` / `ppocrv5_dict.txt`
2. 设置环境变量指向模型目录：

```bash
export ANYTHING_TO_MD_OCR_MODELS="$HOME/.local/share/anything-to-md/ocr-models"
```

### 2.2 Whisper GGML 模型（`--features whisper` 或 `whisper-cli`）

1. 下载 GGML 格式模型（推荐从 Hugging Face `ggerganov/whisper.cpp` 获取，如 `ggml-base.bin` 或 `ggml-small.bin`）：

```bash
mkdir -p ~/.local/share/anything-to-md/whisper
curl -L -o ~/.local/share/anything-to-md/whisper/ggml-base.bin \
  https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.bin
```

2. 设置环境变量：

```bash
export ANYTHING_TO_MD_WHISPER_MODEL="$HOME/.local/share/anything-to-md/whisper/ggml-base.bin"
```

---

## 3. 可选外部工具安装

所有外部工具均在运行时通过 `PATH` 自动探测，无需额外配置文件。

| 工具 | 作用 | macOS (Homebrew) | Ubuntu / Debian |
|---|---|---|---|
| `ffmpeg` / `ffprobe` | 视频轨道探测、场景抽帧、内嵌字幕提取、音频归一化 | `brew install ffmpeg` | `sudo apt install ffmpeg` |
| `tesseract` | 图片 / 视频帧 / 扫描 PDF 的 CLI OCR 兜底（自动探测 `chi_sim+eng`） | `brew install tesseract tesseract-lang` | `sudo apt install tesseract-ocr tesseract-ocr-chi-sim` |
| `pdftoppm` | 扫描件 PDF 栅格化为 PNG（配合 OCR 使用） | `brew install poppler` | `sudo apt install poppler-utils` |
| `yt-dlp` | YouTube 字幕兜底（处理风控/受限视频） | `brew install yt-dlp` | `pipx install yt-dlp` |
| `whisper-cli` | 无需重新编译即可使用的本地 `whisper.cpp` CLI | `brew install whisper-cpp` | 从 `whisper.cpp` 编译安装 |
| `mineru` | 超复杂中文 PDF（多栏、公式、无线表）可选增强后端 | `pipx install "magic-pdf[full]"` | `pipx install "magic-pdf[full]"` |

> 若希望强制跳过外部 `mineru` 或 `yt-dlp`，可在 CLI 中传递全局参数 `--no-mineru` / `--no-yt-dlp`。
