use crate::config::{ConverterConfig, find_in_path};
use crate::error::{ConvertError, ConvertResult};
use crate::ocr::AutoOcr;
use std::path::{Path, PathBuf};
use std::process::Command;

/// Multi-tier PDF conversion engine (Plan A):
/// 1. Optional external `mineru` CLI (OCR + layout + tables + formulas + extracted images)
/// 2. Pure-Rust `pdf-extract` (fast native text layer extraction)
/// 3. Pure-Rust `lopdf` page-by-page fallback
/// 4. Scanned PDF OCR fallback via `pdftoppm` + `AutoOcr` (`oar-ocr` ONNX or `tesseract`)
pub fn convert_pdf(
    source: &Path,
    output_dir: Option<&Path>,
    config: &ConverterConfig,
) -> ConvertResult<(String, String)> {
    // Tier 1: MinerU CLI (highest quality for CJK / scanned / formulas / complex layouts)
    if config.enable_mineru
        && let Some(md) = try_mineru(source, output_dir)
    {
        return Ok((md, "mineru (cli)".into()));
    }

    // Tier 2: Pure-Rust pdf-extract (guarded against malformed-PDF panics)
    let native_text = try_pdf_extract(source)
        .map(|md| (md, "pdf-extract (pure-rust)".to_string()))
        .or_else(|| try_lopdf_fallback(source).map(|md| (md, "lopdf (pure-rust)".to_string())));

    if let Some((md, engine)) = &native_text {
        // Heuristic: if native text layer has substantial content, return immediately.
        let non_ws_chars = md.chars().filter(|c| !c.is_whitespace()).count();
        if non_ws_chars >= 30 {
            return Ok((md.clone(), engine.clone()));
        }
    }

    // Tier 4: If native text layer is empty/tiny (likely scanned PDF), try rasterizing & OCR.
    if let Some((ocr_md, ocr_engine)) = try_scanned_pdf_ocr(source, config) {
        return Ok((ocr_md, format!("pdftoppm+{ocr_engine}")));
    }

    // If native text had *some* characters (< 30), still return it rather than failing.
    if let Some((md, engine)) = native_text
        && !md.trim().is_empty()
    {
        return Ok((md, engine));
    }

    Err(ConvertError::EmptyContent {
        path: source.to_path_buf(),
        reason: "PDF has no extractable text layer (install `mineru`, or `pdftoppm` + `tesseract` / `--features ocr-onnx` for scanned PDFs)".into(),
    })
}

fn try_mineru(source: &Path, output_dir: Option<&Path>) -> Option<String> {
    let mineru = find_in_path("mineru")?;
    let temp_dir = tempfile::tempdir().ok()?;

    tracing::info!("Invoking MinerU CLI for PDF: {}", source.display());
    let output = Command::new(mineru)
        .arg("-p")
        .arg(source)
        .arg("-o")
        .arg(temp_dir.path())
        .output()
        .ok()?;

    if !output.status.success() {
        tracing::warn!(
            "MinerU exited with status {:?}: {}",
            output.status.code(),
            String::from_utf8_lossy(&output.stderr)
        );
        return None;
    }

    // Locate the first generated .md file recursively inside temp_dir
    let md_path = find_first_md_recursive(temp_dir.path())?;
    let mut content = std::fs::read_to_string(&md_path).ok()?;
    if content.trim().is_empty() {
        return None;
    }

    // Copy extracted images directory if present and rewrite relative links.
    if let Some(md_parent) = md_path.parent() {
        let images_src = md_parent.join("images");
        if images_src.is_dir()
            && let Some(out_dir) = output_dir
        {
            let stem = source.file_stem().and_then(|s| s.to_str()).unwrap_or("pdf");
            let folder_name = format!("{stem}_images");
            let target_images = out_dir.join(&folder_name);
            if std::fs::create_dir_all(&target_images).is_ok() {
                if let Ok(entries) = std::fs::read_dir(&images_src) {
                    for entry in entries.flatten() {
                        let p = entry.path();
                        if p.is_file()
                            && let Some(name) = p.file_name()
                        {
                            let _ = std::fs::copy(&p, target_images.join(name));
                        }
                    }
                }
                content = content.replace("images/", &format!("{folder_name}/"));
            }
        }
    }

    Some(content)
}

fn find_first_md_recursive(root: &Path) -> Option<PathBuf> {
    let entries = std::fs::read_dir(root).ok()?;
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_file()
            && path
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("md"))
        {
            return Some(path);
        }
        if path.is_dir()
            && let Some(found) = find_first_md_recursive(&path)
        {
            return Some(found);
        }
    }
    None
}

fn try_pdf_extract(source: &Path) -> Option<String> {
    let bytes = std::fs::read(source).ok()?;
    let extracted = std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(&bytes)).ok()?;
    let raw = extracted.ok()?;
    let cleaned = normalize_pdf_text(&raw);
    if cleaned.is_empty() {
        None
    } else {
        let title = source
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("Document");
        Some(format!("# {title}\n\n{cleaned}\n"))
    }
}

fn try_lopdf_fallback(source: &Path) -> Option<String> {
    let doc = lopdf::Document::load(source).ok()?;
    let pages = doc.get_pages();
    if pages.is_empty() {
        return None;
    }

    let title = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Document");
    let mut sections = vec![format!("# {title}"), String::new()];
    let mut non_empty = 0usize;

    for &page_num in pages.keys() {
        if let Ok(text) = doc.extract_text(&[page_num]) {
            let cleaned = normalize_pdf_text(&text);
            if !cleaned.is_empty() {
                non_empty += 1;
                sections.push(format!("## Page {page_num}"));
                sections.push(String::new());
                sections.push(cleaned);
                sections.push(String::new());
            }
        }
    }

    if non_empty == 0 {
        None
    } else {
        Some(sections.join("\n").trim().to_string() + "\n")
    }
}

fn try_scanned_pdf_ocr(source: &Path, config: &ConverterConfig) -> Option<(String, String)> {
    let pdftoppm = find_in_path("pdftoppm")?;
    let ocr = AutoOcr::from_config(config);
    if !ocr.is_available() {
        return None;
    }

    let temp_dir = tempfile::tempdir().ok()?;
    let prefix = temp_dir.path().join("page");
    let status = Command::new(pdftoppm)
        .args(["-png", "-r", "200"])
        .arg(source)
        .arg(&prefix)
        .status()
        .ok()?;
    if !status.success() {
        return None;
    }

    let mut page_images: Vec<PathBuf> = std::fs::read_dir(temp_dir.path())
        .ok()?
        .filter_map(|e| e.ok().map(|e| e.path()))
        .filter(|p| p.extension().is_some_and(|e| e == "png"))
        .collect();
    page_images.sort();

    if page_images.is_empty() {
        return None;
    }

    let title = source
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Document");
    let mut sections = vec![format!("# {title}"), String::new()];
    let mut used_engine = String::from("ocr");
    let mut non_empty = 0usize;

    for (idx, img_path) in page_images.iter().enumerate() {
        if let Ok(out) = ocr.recognize(img_path)
            && !out.text.trim().is_empty()
        {
            used_engine = out.engine;
            non_empty += 1;
            sections.push(format!("## Page {}", idx + 1));
            sections.push(String::new());
            sections.push(out.text.trim().to_string());
            sections.push(String::new());
        }
    }

    if non_empty == 0 {
        None
    } else {
        Some((sections.join("\n").trim().to_string() + "\n", used_engine))
    }
}

fn normalize_pdf_text(raw: &str) -> String {
    let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
    let mut lines = Vec::new();
    let mut consecutive_empty = 0usize;

    for line in normalized.lines() {
        let trimmed = line.trim();
        if trimmed.is_empty() {
            consecutive_empty += 1;
            if consecutive_empty <= 1 {
                lines.push(String::new());
            }
        } else {
            consecutive_empty = 0;
            lines.push(trimmed.to_string());
        }
    }

    lines.join("\n").trim().to_string()
}
