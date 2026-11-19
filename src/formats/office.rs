use crate::error::{ConvertError, ConvertResult};
use calamine::{Data, Reader, open_workbook_auto};
use quick_xml::events::Event;
use quick_xml::{Reader as XmlReader, XmlVersion};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::Path;
use zip::ZipArchive;

/// Helper: format a 2D matrix of cell strings as a GitHub-Flavored Markdown table.
pub fn render_markdown_table(rows: &[Vec<String>]) -> String {
    if rows.is_empty() {
        return String::new();
    }
    let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
    if col_count == 0 {
        return String::new();
    }

    let sanitize = |cell: &str| -> String {
        cell.replace('\r', "")
            .replace('\n', "<br>")
            .replace('|', "\\|")
            .trim()
            .to_string()
    };

    let mut out = Vec::with_capacity(rows.len() + 1);
    for (row_idx, row) in rows.iter().enumerate() {
        let mut cells = Vec::with_capacity(col_count);
        for c in 0..col_count {
            let val = row.get(c).map(|s| sanitize(s)).unwrap_or_default();
            cells.push(val);
        }
        out.push(format!("| {} |", cells.join(" | ")));
        if row_idx == 0 {
            let sep = vec!["---"; col_count].join(" | ");
            out.push(format!("| {sep} |"));
        }
    }
    out.join("\n")
}

fn read_zip_entry_to_string(archive: &mut ZipArchive<File>, name: &str) -> Option<String> {
    let mut entry = archive.by_name(name).ok()?;
    let mut buf = String::new();
    entry.read_to_string(&mut buf).ok()?;
    Some(buf)
}

fn xml_local_name(raw: &str) -> &str {
    match raw.rsplit_once(':') {
        Some((_, local)) => local,
        None => raw,
    }
}

fn resolve_xml_ref(e: &quick_xml::events::BytesRef<'_>) -> String {
    if let Ok(Some(ch)) = e.resolve_char_ref() {
        return ch.to_string();
    }
    if let Some(s) = quick_xml::escape::resolve_predefined_entity(e.as_ref()) {
        return s.to_string();
    }
    format!("&{};", e.as_ref())
}

/// Convert `.xlsx`, `.xlsm`, `.xls`, `.xlsb`, `.ods` spreadsheets via pure-Rust `calamine`.
pub fn convert_spreadsheet(
    path: &Path,
    max_rows_per_sheet: usize,
) -> ConvertResult<(String, &'static str)> {
    let mut workbook = open_workbook_auto(path).map_err(|e| ConvertError::Parse {
        format: "spreadsheet".into(),
        message: e.to_string(),
    })?;

    let sheet_names = workbook.sheet_names().to_vec();
    let title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Workbook");

    let mut sections = vec![format!("# {title}"), String::new()];
    let mut any_content = false;

    for sheet_name in sheet_names {
        let Ok(range) = workbook.worksheet_range(&sheet_name) else {
            continue;
        };

        let mut rows: Vec<Vec<String>> = Vec::new();
        let mut truncated = false;

        for row in range.rows() {
            let string_row: Vec<String> = row.iter().map(format_calamine_cell).collect();
            if string_row.iter().all(|c| c.is_empty()) {
                continue;
            }
            if max_rows_per_sheet > 0 && rows.len() >= max_rows_per_sheet {
                truncated = true;
                break;
            }
            rows.push(string_row);
        }

        if rows.is_empty() {
            continue;
        }
        any_content = true;

        sections.push(format!("## {sheet_name}"));
        sections.push(String::new());
        sections.push(render_markdown_table(&rows));
        if truncated {
            sections.push(String::new());
            sections.push(format!(
                "*... truncated after {max_rows_per_sheet} non-empty rows.*"
            ));
        }
        sections.push(String::new());
    }

    if !any_content {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "workbook contains no non-empty cells".into(),
        });
    }

    Ok((
        sections.join("\n").trim().to_string() + "\n",
        "calamine (pure-rust)",
    ))
}

fn format_calamine_cell(cell: &Data) -> String {
    match cell {
        Data::Empty => String::new(),
        Data::String(s) => s.trim().to_string(),
        Data::Float(f) => {
            if f.fract() == 0.0 && f.abs() < 1e15 {
                format!("{:.0}", f)
            } else {
                f.to_string()
            }
        }
        Data::Int(i) => i.to_string(),
        Data::Bool(b) => b.to_string(),
        Data::DateTime(dt) => dt.to_string(),
        Data::DateTimeIso(s) | Data::DurationIso(s) => s.clone(),
        Data::Error(e) => format!("#{e:?}"),
    }
}

/// Parse `word/_rels/document.xml.rels` into an `rId -> target URL` map for DOCX hyperlinks.
fn parse_docx_rels(xml: &str) -> HashMap<String, String> {
    let mut map = HashMap::new();
    let mut reader = XmlReader::from_str(xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if xml_local_name(e.name().as_ref()) == "Relationship" {
                    let mut id = None;
                    let mut target = None;
                    for attr in e.attributes().flatten() {
                        match attr.key.as_ref() {
                            "Id" => {
                                id = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .ok()
                                    .map(|v| v.into_owned())
                            }
                            "Target" => {
                                target = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .ok()
                                    .map(|v| v.into_owned())
                            }
                            _ => {}
                        }
                    }
                    if let (Some(k), Some(v)) = (id, target) {
                        map.insert(k, v);
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    map
}

/// Convert `.docx` Word documents to structured Markdown (headings, lists, links, bold/italic, tables).
pub fn convert_docx(path: &Path) -> ConvertResult<(String, &'static str)> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| ConvertError::Parse {
        format: "docx".into(),
        message: format!("invalid ZIP archive: {e}"),
    })?;

    let doc_xml = read_zip_entry_to_string(&mut archive, "word/document.xml").ok_or_else(|| {
        ConvertError::Parse {
            format: "docx".into(),
            message: "missing word/document.xml".into(),
        }
    })?;

    let rels = read_zip_entry_to_string(&mut archive, "word/_rels/document.xml.rels")
        .map(|xml| parse_docx_rels(&xml))
        .unwrap_or_default();

    let md = parse_docx_document_xml(&doc_xml, &rels)?;
    if md.trim().is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "docx contains no extractable text".into(),
        });
    }
    Ok((md, "docx-ooxml (pure-rust)"))
}

fn parse_docx_document_xml(xml: &str, rels: &HashMap<String, String>) -> ConvertResult<String> {
    let mut reader = XmlReader::from_str(xml);
    let mut buf = Vec::new();
    let mut blocks: Vec<String> = Vec::new();

    // Paragraph state
    let mut in_paragraph = false;
    let mut para_text = String::new();
    let mut heading_level: Option<usize> = None;
    let mut is_list_item = false;

    // Run formatting state
    let mut in_run = false;
    let mut in_rpr = false;
    let mut run_bold = false;
    let mut run_italic = false;
    let mut run_text = String::new();

    // Hyperlink state
    let mut link_url: Option<String> = None;
    let mut link_text = String::new();

    // Table state (top-level tables)
    let mut table_depth = 0usize;
    let mut current_table: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell_parts: Vec<String> = Vec::new();

    let flush_run = |run_text: &mut String,
                     run_bold: bool,
                     run_italic: bool,
                     link_url: &Option<String>,
                     link_text: &mut String,
                     para_text: &mut String| {
        if run_text.is_empty() {
            return;
        }
        let text = std::mem::take(run_text);
        let formatted = if text.trim().is_empty() {
            text
        } else {
            match (run_bold, run_italic) {
                (true, true) => format!("***{}***", text.trim()),
                (true, false) => format!("**{}**", text.trim()),
                (false, true) => format!("*{}*", text.trim()),
                (false, false) => text,
            }
        };
        if link_url.is_some() {
            link_text.push_str(&formatted);
        } else {
            para_text.push_str(&formatted);
        }
    };

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match xml_local_name(e.name().as_ref()) {
                "tbl" => {
                    table_depth += 1;
                    if table_depth == 1 {
                        current_table.clear();
                    }
                }
                "tr" if table_depth == 1 => {
                    current_row.clear();
                }
                "tc" if table_depth == 1 => {
                    current_cell_parts.clear();
                }
                "p" => {
                    in_paragraph = true;
                    para_text.clear();
                    heading_level = None;
                    is_list_item = false;
                }
                "numPr" if in_paragraph => {
                    is_list_item = true;
                }
                "hyperlink" if in_paragraph => {
                    for attr in e.attributes().flatten() {
                        if xml_local_name(attr.key.as_ref()) == "id"
                            && let Ok(id) = attr.normalized_value(XmlVersion::Implicit1_0)
                            && let Some(url) = rels.get(id.as_ref())
                        {
                            link_url = Some(url.clone());
                            link_text.clear();
                        }
                    }
                }
                "r" if in_paragraph => {
                    in_run = true;
                    run_bold = false;
                    run_italic = false;
                    run_text.clear();
                }
                "rPr" if in_run => {
                    in_rpr = true;
                }
                "b" if in_rpr => {
                    run_bold = !attr_is_false(&e);
                }
                "i" if in_rpr => {
                    run_italic = !attr_is_false(&e);
                }
                _ => {}
            },
            Ok(Event::Empty(e)) => match xml_local_name(e.name().as_ref()) {
                "pStyle" if in_paragraph => {
                    for attr in e.attributes().flatten() {
                        if xml_local_name(attr.key.as_ref()) == "val"
                            && let Ok(val) = attr.normalized_value(XmlVersion::Implicit1_0)
                        {
                            heading_level = detect_docx_heading_level(val.as_ref());
                        }
                    }
                }
                "b" if in_rpr => {
                    run_bold = !attr_is_false(&e);
                }
                "i" if in_rpr => {
                    run_italic = !attr_is_false(&e);
                }
                "tab" if in_run => {
                    run_text.push(' ');
                }
                "br" | "cr" if in_run => {
                    run_text.push('\n');
                }
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if in_run {
                    run_text.push_str(e.as_ref());
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if in_run {
                    run_text.push_str(&resolve_xml_ref(&e));
                }
            }
            Ok(Event::End(e)) => match xml_local_name(e.name().as_ref()) {
                "rPr" => {
                    in_rpr = false;
                }
                "r" if in_run => {
                    flush_run(
                        &mut run_text,
                        run_bold,
                        run_italic,
                        &link_url,
                        &mut link_text,
                        &mut para_text,
                    );
                    in_run = false;
                }
                "hyperlink" => {
                    if let Some(url) = link_url.take() {
                        let label = link_text.trim();
                        if !label.is_empty() {
                            para_text.push_str(&format!("[{label}]({url})"));
                        }
                        link_text.clear();
                    }
                }
                "p" if in_paragraph => {
                    let trimmed = para_text.trim().to_string();
                    if !trimmed.is_empty() {
                        if table_depth > 0 {
                            current_cell_parts.push(trimmed);
                        } else if let Some(lvl) = heading_level {
                            let hashes = "#".repeat(lvl.clamp(1, 6));
                            blocks.push(format!("{hashes} {trimmed}"));
                        } else if is_list_item {
                            blocks.push(format!("- {trimmed}"));
                        } else {
                            blocks.push(trimmed);
                        }
                    }
                    in_paragraph = false;
                }
                "tc" if table_depth == 1 => {
                    current_row.push(current_cell_parts.join(" "));
                    current_cell_parts.clear();
                }
                "tr" if table_depth == 1 => {
                    if !current_row.is_empty() {
                        current_table.push(std::mem::take(&mut current_row));
                    }
                }
                "tbl" => {
                    if table_depth == 1 && !current_table.is_empty() {
                        blocks.push(render_markdown_table(&current_table));
                        current_table.clear();
                    }
                    table_depth = table_depth.saturating_sub(1);
                }
                _ => {}
            },
            Ok(Event::Eof) => break,
            Err(e) => {
                return Err(ConvertError::Parse {
                    format: "docx".into(),
                    message: format!("XML parse error: {e}"),
                });
            }
            _ => {}
        }
        buf.clear();
    }

    Ok(blocks.join("\n\n") + "\n")
}

fn attr_is_false(e: &quick_xml::events::BytesStart<'_>) -> bool {
    for attr in e.attributes().flatten() {
        if xml_local_name(attr.key.as_ref()) == "val"
            && let Ok(val) = attr.normalized_value(XmlVersion::Implicit1_0)
        {
            return matches!(val.as_ref(), "0" | "false" | "off");
        }
    }
    false
}

fn detect_docx_heading_level(style: &str) -> Option<usize> {
    let lower = style.to_lowercase();
    if lower == "title" {
        return Some(1);
    }
    if lower == "subtitle" {
        return Some(2);
    }
    for prefix in ["heading", "tocheading", "标题"] {
        if let Some(rest) = lower.strip_prefix(prefix) {
            let digits: String = rest.chars().filter(|c| c.is_ascii_digit()).collect();
            if let Ok(n) = digits.parse::<usize>()
                && (1..=6).contains(&n)
            {
                return Some(n);
            }
        }
    }
    None
}

/// Convert `.pptx` PowerPoint presentations (slides in numeric order + tables + speaker notes).
pub fn convert_pptx(path: &Path) -> ConvertResult<(String, &'static str)> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| ConvertError::Parse {
        format: "pptx".into(),
        message: format!("invalid ZIP archive: {e}"),
    })?;

    // Collect slide XML paths and sort numerically (slide1, slide2, ..., slide10).
    let mut slides: Vec<(usize, String)> = Vec::new();
    for i in 0..archive.len() {
        if let Ok(entry) = archive.by_index(i)
            && let Ok(name_cow) = entry.name()
        {
            let name = name_cow.into_owned();
            if let Some(rest) = name.strip_prefix("ppt/slides/slide")
                && let Some(num_str) = rest.strip_suffix(".xml")
                && let Ok(num) = num_str.parse::<usize>()
            {
                slides.push((num, name));
            }
        }
    }
    slides.sort_by_key(|(num, _)| *num);

    if slides.is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "presentation contains no slides".into(),
        });
    }

    let doc_title = path
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("Presentation");
    let mut sections = vec![format!("# {doc_title}"), String::new()];

    for (slide_num, slide_path) in slides {
        let Some(xml) = read_zip_entry_to_string(&mut archive, &slide_path) else {
            continue;
        };
        let (title, body_blocks, tables) = parse_pptx_slide_xml(&xml);

        let heading = match title {
            Some(t) if !t.is_empty() => format!("## Slide {slide_num}: {t}"),
            _ => format!("## Slide {slide_num}"),
        };
        sections.push(heading);
        sections.push(String::new());

        for block in body_blocks {
            sections.push(block);
        }
        for tbl in tables {
            sections.push(String::new());
            sections.push(render_markdown_table(&tbl));
        }

        // Speaker notes (optional)
        let notes_path = format!("ppt/notesSlides/notesSlide{slide_num}.xml");
        if let Some(notes_xml) = read_zip_entry_to_string(&mut archive, &notes_path) {
            let notes = extract_drawingml_paragraphs(&notes_xml);
            if !notes.is_empty() {
                sections.push(String::new());
                sections.push("### Notes".into());
                sections.push(String::new());
                sections.push(notes.join("\n\n"));
            }
        }

        sections.push(String::new());
    }

    Ok((
        sections.join("\n").trim().to_string() + "\n",
        "pptx-ooxml (pure-rust)",
    ))
}

fn parse_pptx_slide_xml(xml: &str) -> (Option<String>, Vec<String>, Vec<Vec<Vec<String>>>) {
    let mut reader = XmlReader::from_str(xml);
    let mut buf = Vec::new();

    let mut slide_title: Option<String> = None;
    let mut body_blocks: Vec<String> = Vec::new();
    let mut tables: Vec<Vec<Vec<String>>> = Vec::new();

    let mut in_shape = false;
    let mut shape_is_title = false;
    let mut in_table = false;
    let mut current_table: Vec<Vec<String>> = Vec::new();
    let mut current_row: Vec<String> = Vec::new();
    let mut current_cell_lines: Vec<String> = Vec::new();

    let mut in_para = false;
    let mut para_text = String::new();
    let mut in_text = false;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match xml_local_name(e.name().as_ref()) {
                "sp" => {
                    in_shape = true;
                    shape_is_title = false;
                }
                "tbl" => {
                    in_table = true;
                    current_table.clear();
                }
                "tr" if in_table => current_row.clear(),
                "tc" if in_table => current_cell_lines.clear(),
                "p" => {
                    in_para = true;
                    para_text.clear();
                }
                "t" if in_para => in_text = true,
                _ => {}
            },
            Ok(Event::Empty(e)) => {
                if xml_local_name(e.name().as_ref()) == "ph" && in_shape {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == "type"
                            && let Ok(val) = attr.normalized_value(XmlVersion::Implicit1_0)
                            && matches!(val.as_ref(), "title" | "ctrTitle")
                        {
                            shape_is_title = true;
                        }
                    }
                }
            }
            Ok(Event::Text(e)) if in_text => {
                para_text.push_str(e.as_ref());
            }
            Ok(Event::GeneralRef(e)) if in_text => {
                para_text.push_str(&resolve_xml_ref(&e));
            }
            Ok(Event::End(e)) => match xml_local_name(e.name().as_ref()) {
                "t" => in_text = false,
                "p" if in_para => {
                    let trimmed = para_text.trim().to_string();
                    if !trimmed.is_empty() {
                        if in_table {
                            current_cell_lines.push(trimmed);
                        } else if shape_is_title && slide_title.is_none() {
                            slide_title = Some(trimmed);
                        } else {
                            body_blocks.push(format!("- {trimmed}"));
                        }
                    }
                    in_para = false;
                }
                "tc" if in_table => {
                    current_row.push(current_cell_lines.join(" "));
                    current_cell_lines.clear();
                }
                "tr" if in_table => {
                    if !current_row.is_empty() {
                        current_table.push(std::mem::take(&mut current_row));
                    }
                }
                "tbl" => {
                    if !current_table.is_empty() {
                        tables.push(std::mem::take(&mut current_table));
                    }
                    in_table = false;
                }
                "sp" => {
                    in_shape = false;
                    shape_is_title = false;
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    (slide_title, body_blocks, tables)
}

fn extract_drawingml_paragraphs(xml: &str) -> Vec<String> {
    let mut reader = XmlReader::from_str(xml);
    let mut buf = Vec::new();
    let mut out = Vec::new();
    let mut in_p = false;
    let mut in_t = false;
    let mut current = String::new();

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match xml_local_name(e.name().as_ref()) {
                "p" => {
                    in_p = true;
                    current.clear();
                }
                "t" if in_p => in_t = true,
                _ => {}
            },
            Ok(Event::Text(e)) if in_t => {
                current.push_str(e.as_ref());
            }
            Ok(Event::GeneralRef(e)) if in_t => {
                current.push_str(&resolve_xml_ref(&e));
            }
            Ok(Event::End(e)) => match xml_local_name(e.name().as_ref()) {
                "t" => in_t = false,
                "p" if in_p => {
                    let trimmed = current.trim().to_string();
                    if !trimmed.is_empty() {
                        out.push(trimmed);
                    }
                    in_p = false;
                }
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    out
}

/// Convert OpenDocument `.odt` / `.odp` files via `content.xml`.
pub fn convert_odf_document(path: &Path) -> ConvertResult<(String, &'static str)> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| ConvertError::Parse {
        format: "odf".into(),
        message: format!("invalid ZIP archive: {e}"),
    })?;

    let xml = read_zip_entry_to_string(&mut archive, "content.xml").ok_or_else(|| {
        ConvertError::Parse {
            format: "odf".into(),
            message: "missing content.xml".into(),
        }
    })?;

    let mut reader = XmlReader::from_str(&xml);
    let mut buf = Vec::new();
    let mut blocks: Vec<String> = Vec::new();
    let mut current = String::new();
    let mut heading_level: Option<usize> = None;
    let mut in_text_block = false;
    let mut in_list_item = false;
    let mut slide_idx = 0usize;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => match xml_local_name(e.name().as_ref()) {
                "page" => {
                    slide_idx += 1;
                    blocks.push(format!("## Slide {slide_idx}"));
                }
                "list-item" => in_list_item = true,
                "h" => {
                    in_text_block = true;
                    current.clear();
                    heading_level = Some(1);
                    for attr in e.attributes().flatten() {
                        if xml_local_name(attr.key.as_ref()) == "outline-level"
                            && let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0)
                            && let Ok(lvl) = v.parse::<usize>()
                        {
                            heading_level = Some(lvl.clamp(1, 6));
                        }
                    }
                }
                "p" => {
                    in_text_block = true;
                    current.clear();
                    heading_level = None;
                }
                _ => {}
            },
            Ok(Event::Text(e)) if in_text_block => {
                current.push_str(e.as_ref());
            }
            Ok(Event::GeneralRef(e)) if in_text_block => {
                current.push_str(&resolve_xml_ref(&e));
            }
            Ok(Event::End(e)) => match xml_local_name(e.name().as_ref()) {
                "h" | "p" if in_text_block => {
                    let trimmed = current.trim().to_string();
                    if !trimmed.is_empty() {
                        if let Some(lvl) = heading_level {
                            blocks.push(format!("{} {trimmed}", "#".repeat(lvl)));
                        } else if in_list_item {
                            blocks.push(format!("- {trimmed}"));
                        } else {
                            blocks.push(trimmed);
                        }
                    }
                    in_text_block = false;
                    heading_level = None;
                }
                "list-item" => in_list_item = false,
                _ => {}
            },
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if blocks.is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "OpenDocument contains no extractable text".into(),
        });
    }

    Ok((blocks.join("\n\n") + "\n", "odf-xml (pure-rust)"))
}
