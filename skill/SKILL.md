---
name: anything-to-md
description: |
  Fast Rust-native universal document-to-Markdown converter. Converts PDF, DOCX, PPTX, XLSX/XLS/ODS, ODT/ODP, HTML, EPUB, CSV/TSV, JSON, XML/RSS, IPYNB, RTF, images (OCR), audio, video, web URLs, and YouTube videos into clean LLM-ready Markdown.

  Use when:
  - Converting local documents, spreadsheets, presentations, eBooks, or media files to Markdown
  - Batch-converting directories in parallel for RAG / LLM ingestion
  - Extracting transcripts from videos or YouTube URLs
---

# Anything-to-MD (Rust)

## Quick Commands

```bash
# Check available native features and optional external tools
anything-to-md doctor

# Convert a single file
anything-to-md file document.pdf -o ./output

# Batch convert a directory in parallel with report
anything-to-md dir ./docs ./markdown --report

# Extract YouTube transcript
anything-to-md youtube "https://www.youtube.com/watch?v=..." -o transcript.md

# Convert a web page or RSS/Atom feed
anything-to-md url "https://example.com" -o page.md

# Start MCP stdio server
anything-to-md-mcp
```

## MCP Tools

1. `convert_file_to_markdown`
2. `convert_directory_to_markdown`
3. `convert_youtube_to_markdown`
4. `get_supported_formats`
5. `get_backend_status`
