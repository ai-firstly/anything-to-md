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

Both `anything-to-md` and the short alias `atmd` are installed and identical:

```bash
# Check available native features and optional external tools
atmd doctor

# Convert a single file
atmd file document.pdf -o ./output

# Batch convert a directory in parallel with report
atmd dir ./docs ./markdown --report

# Extract YouTube transcript
atmd youtube "https://www.youtube.com/watch?v=..." -o transcript.md

# Convert a web page or RSS/Atom feed
atmd url "https://example.com" -o page.md

# Start MCP stdio server
anything-to-md-mcp   # or: atmd mcp
```

## MCP Tools

1. `convert_file_to_markdown`
2. `convert_directory_to_markdown`
3. `convert_youtube_to_markdown`
4. `get_supported_formats`
5. `get_backend_status`
