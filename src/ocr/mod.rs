use crate::config::{ConverterConfig, find_in_path};
use crate::error::{ConvertError, ConvertResult};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::OnceLock;

/// Output of an OCR call including which backend produced it.
#[derive(Debug, Clone)]
pub struct OcrOutput {
    pub text: String,
    pub engine: String,
}

/// Unified OCR abstraction across native ONNX PaddleOCR and external Tesseract CLI.
pub trait OcrBackend: Send + Sync {
    fn name(&self) -> &'static str;
    fn is_available(&self) -> bool;
    fn recognize_file(&self, image_path: &Path) -> ConvertResult<String>;
}

/// Optional native ONNX PaddleOCR backend powered by `oar-ocr`.
#[cfg(feature = "ocr-onnx")]
pub struct OnnxPaddleOcr {
    det_model: PathBuf,
    rec_model: PathBuf,
    dict_path: PathBuf,
}

#[cfg(feature = "ocr-onnx")]
impl OnnxPaddleOcr {
    pub fn from_dir(dir: &Path) -> Option<Self> {
        let det_model = find_first_existing(
            dir,
            &[
                "det.onnx",
                "ch_PP-OCRv4_det_infer.onnx",
                "PP-OCRv5_mobile_det.onnx",
                "PP-OCRv5_server_det.onnx",
            ],
        )?;
        let rec_model = find_first_existing(
            dir,
            &[
                "rec.onnx",
                "ch_PP-OCRv4_rec_infer.onnx",
                "PP-OCRv5_mobile_rec.onnx",
                "PP-OCRv5_server_rec.onnx",
            ],
        )?;
        let dict_path =
            find_first_existing(dir, &["dict.txt", "ppocr_keys_v1.txt", "ppocrv5_dict.txt"])?;
        Some(Self {
            det_model,
            rec_model,
            dict_path,
        })
    }
}

#[cfg(feature = "ocr-onnx")]
impl OcrBackend for OnnxPaddleOcr {
    fn name(&self) -> &'static str {
        "oar-ocr (ONNX)"
    }

    fn is_available(&self) -> bool {
        self.det_model.is_file() && self.rec_model.is_file() && self.dict_path.is_file()
    }

    fn recognize_file(&self, image_path: &Path) -> ConvertResult<String> {
        use oar_ocr::oarocr::OAROCRBuilder;
        use oar_ocr::utils::load_image;

        let ocr = OAROCRBuilder::new(&self.det_model, &self.rec_model, &self.dict_path)
            .build()
            .map_err(|e| ConvertError::ExternalTool {
                tool: "oar-ocr".into(),
                message: format!("failed to build ONNX OCR pipeline: {e}"),
            })?;

        let image = load_image(image_path).map_err(|e| ConvertError::Parse {
            format: "image".into(),
            message: format!("failed to load image for OCR: {e}"),
        })?;

        let results = ocr
            .predict(vec![image])
            .map_err(|e| ConvertError::ExternalTool {
                tool: "oar-ocr".into(),
                message: format!("ONNX OCR prediction failed: {e}"),
            })?;

        let mut lines = Vec::new();
        for res in results {
            for region in res.text_regions {
                if let Some(text) = region.text {
                    let trimmed = text.trim();
                    if !trimmed.is_empty() {
                        lines.push(trimmed.to_string());
                    }
                }
            }
        }
        Ok(lines.join("\n"))
    }
}

#[cfg(feature = "ocr-onnx")]
fn find_first_existing(dir: &Path, candidates: &[&str]) -> Option<PathBuf> {
    candidates
        .iter()
        .map(|name| dir.join(name))
        .find(|path| path.is_file())
}

/// System `tesseract` CLI OCR backend with automatic CJK+English language detection.
pub struct TesseractCliOcr {
    binary: Option<PathBuf>,
}

impl Default for TesseractCliOcr {
    fn default() -> Self {
        Self::new()
    }
}

impl TesseractCliOcr {
    pub fn new() -> Self {
        Self {
            binary: find_in_path("tesseract"),
        }
    }

    fn detect_languages(binary: &Path) -> &'static str {
        static DETECTED: OnceLock<String> = OnceLock::new();
        DETECTED.get_or_init(|| {
            let output = Command::new(binary).arg("--list-langs").output();
            if let Ok(out) = output
                && out.status.success()
            {
                let stdout = String::from_utf8_lossy(&out.stdout);
                let langs: Vec<&str> = stdout.lines().map(str::trim).collect();
                let has_chi_sim = langs.contains(&"chi_sim");
                let has_eng = langs.contains(&"eng");
                return match (has_chi_sim, has_eng) {
                    (true, true) => "chi_sim+eng".to_string(),
                    (true, false) => "chi_sim".to_string(),
                    _ => "eng".to_string(),
                };
            }
            "eng".to_string()
        })
    }
}

impl OcrBackend for TesseractCliOcr {
    fn name(&self) -> &'static str {
        "tesseract"
    }

    fn is_available(&self) -> bool {
        self.binary.is_some()
    }

    fn recognize_file(&self, image_path: &Path) -> ConvertResult<String> {
        let Some(binary) = &self.binary else {
            return Err(ConvertError::MissingTool("tesseract".into()));
        };

        let lang = Self::detect_languages(binary);
        let output = Command::new(binary)
            .arg(image_path)
            .arg("stdout")
            .args(["-l", lang, "--psm", "3"])
            .output()?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            return Err(ConvertError::ExternalTool {
                tool: "tesseract".into(),
                message: stderr.trim().to_string(),
            });
        }

        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }
}

/// Automatic OCR dispatcher: tries native ONNX PaddleOCR first (when compiled & configured),
/// then falls back to external `tesseract` CLI.
pub struct AutoOcr {
    #[cfg(feature = "ocr-onnx")]
    onnx: Option<OnnxPaddleOcr>,
    tesseract: TesseractCliOcr,
}

impl AutoOcr {
    pub fn from_config(config: &ConverterConfig) -> Self {
        #[cfg(feature = "ocr-onnx")]
        let onnx = config
            .ocr_model_dir
            .as_deref()
            .and_then(OnnxPaddleOcr::from_dir);

        #[cfg(not(feature = "ocr-onnx"))]
        let _ = config;

        Self {
            #[cfg(feature = "ocr-onnx")]
            onnx,
            tesseract: TesseractCliOcr::new(),
        }
    }

    pub fn is_available(&self) -> bool {
        #[cfg(feature = "ocr-onnx")]
        if self.onnx.as_ref().is_some_and(OcrBackend::is_available) {
            return true;
        }
        self.tesseract.is_available()
    }

    pub fn recognize(&self, image_path: &Path) -> ConvertResult<OcrOutput> {
        #[cfg(feature = "ocr-onnx")]
        if let Some(onnx) = &self.onnx
            && onnx.is_available()
        {
            match onnx.recognize_file(image_path) {
                Ok(text) if !text.trim().is_empty() => {
                    return Ok(OcrOutput {
                        text,
                        engine: onnx.name().to_string(),
                    });
                }
                Ok(_) => {}
                Err(err) => {
                    tracing::warn!("ONNX OCR failed, trying fallback: {err}");
                }
            }
        }

        if self.tesseract.is_available() {
            let text = self.tesseract.recognize_file(image_path)?;
            return Ok(OcrOutput {
                text,
                engine: self.tesseract.name().to_string(),
            });
        }

        Err(ConvertError::MissingTool(
            "OCR engine (enable `--features ocr-onnx` with ANYTHING_TO_MD_OCR_MODELS, or install `tesseract`)".into(),
        ))
    }
}
