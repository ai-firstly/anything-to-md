use crate::config::ConverterConfig;
use crate::error::{ConvertError, ConvertResult};
use crate::ocr::AutoOcr;
use std::path::Path;

/// Convert an image file (`.png`, `.jpg`, `.webp`, `.tiff`, `.gif`, `.bmp`) to Markdown via OCR.
pub fn convert_image(path: &Path, config: &ConverterConfig) -> ConvertResult<(String, String)> {
    let dims = image::image_dimensions(path).ok();
    let file_name = path.file_name().and_then(|s| s.to_str()).unwrap_or("image");

    let ocr = AutoOcr::from_config(config);
    let ocr_out = ocr.recognize(path)?;

    if ocr_out.text.trim().is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: format!("{} detected no readable text in image", ocr_out.engine),
        });
    }

    let mut lines = vec![format!("# Image OCR: {file_name}"), String::new()];
    if let Some((w, h)) = dims {
        lines.push(format!("- **Dimensions**: {w}x{h}"));
    }
    lines.push(format!("- **OCR Engine**: `{}`", ocr_out.engine));
    lines.push(String::new());
    lines.push("## Extracted Text".into());
    lines.push(String::new());
    lines.push(ocr_out.text.trim().to_string());
    lines.push(String::new());

    Ok((lines.join("\n"), format!("ocr:{}", ocr_out.engine)))
}
