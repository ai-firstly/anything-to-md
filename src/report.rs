use crate::types::BatchResult;
use std::path::Path;

/// Render and write a Markdown summary report for a batch conversion run.
pub fn write_batch_report(result: &BatchResult, output_path: &Path) -> std::io::Result<()> {
    let md = render_batch_report(result);
    if let Some(parent) = output_path.parent()
        && !parent.as_os_str().is_empty()
    {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(output_path, md)
}

pub fn render_batch_report(result: &BatchResult) -> String {
    let mut out = format!(
        "# Conversion Report\n\n\
         ## Summary\n\n\
         - **Source Directory**: `{}`\n\
         - **Target Directory**: `{}`\n\
         - **Total Convertible Files**: {}\n\
         - **Converted**: {}\n\
         - **Skipped**: {}\n\
         - **Failed**: {}\n\
         - **Success Rate**: {:.1}%\n\
         - **Duration**: {} ms\n\n\
         ## Details\n",
        result.source_dir.display(),
        result.target_dir.display(),
        result.total_files,
        result.converted,
        result.skipped,
        result.failed,
        result.success_rate(),
        result.duration_ms,
    );

    out.push_str("\n### Converted Files\n\n");
    for r in result.results.iter().filter(|r| r.success) {
        let target = r
            .target_path
            .as_ref()
            .map(|p| p.display().to_string())
            .unwrap_or_default();
        let engine = r.engine.as_deref().unwrap_or("unknown");
        out.push_str(&format!(
            "- ✅ `{}` → `{}` (`{}`, {} ms)\n",
            r.source_path, target, engine, r.duration_ms
        ));
    }

    if result.skipped > 0 {
        out.push_str("\n### Skipped Files\n\n");
        for r in result.results.iter().filter(|r| r.skipped) {
            let reason = r.skip_reason.as_deref().unwrap_or("skipped");
            out.push_str(&format!("- ⏭️ `{}` — {}\n", r.source_path, reason));
        }
    }

    if result.failed > 0 {
        out.push_str("\n### Failed Files\n\n");
        for r in result.results.iter().filter(|r| !r.success && !r.skipped) {
            let err = r.error.as_deref().unwrap_or("unknown error");
            out.push_str(&format!("- ❌ `{}` — {}\n", r.source_path, err));
        }
    }

    out
}
