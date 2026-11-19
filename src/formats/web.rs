use crate::error::{ConvertError, ConvertResult};
use htmd::HtmlToMarkdown;
use quick_xml::events::Event;
use quick_xml::{Reader as XmlReader, XmlVersion};
use std::collections::HashMap;
use std::fs::File;
use std::io::Read;
use std::path::{Path, PathBuf};
use zip::ZipArchive;

/// Convert raw HTML string to clean Markdown using `htmd`.
pub fn html_to_markdown(html: &str) -> ConvertResult<String> {
    let converter = HtmlToMarkdown::builder()
        .skip_tags(vec!["script", "style", "noscript", "iframe"])
        .build();

    let md = converter.convert(html).map_err(|e| ConvertError::Parse {
        format: "html".into(),
        message: e.to_string(),
    })?;
    Ok(collapse_blank_lines(&md))
}

/// Convert a local `.html` / `.htm` / `.xhtml` file to Markdown.
pub fn convert_html_file(path: &Path) -> ConvertResult<(String, &'static str)> {
    let raw = std::fs::read_to_string(path)?;
    let md = html_to_markdown(&raw)?;
    if md.trim().is_empty() {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "HTML file produced empty markdown".into(),
        });
    }
    Ok((md, "htmd (pure-rust)"))
}

/// Fetch an HTTP(S) web page and convert its HTML (or RSS/Atom/plain text) to Markdown.
pub async fn convert_http_url(url_str: &str) -> ConvertResult<(String, &'static str)> {
    let client = reqwest::Client::builder()
        .user_agent(concat!(
            "anything-to-md/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/anything-to-md)"
        ))
        .timeout(std::time::Duration::from_secs(30))
        .build()
        .map_err(|e| ConvertError::Network(e.to_string()))?;

    let resp = client
        .get(url_str)
        .send()
        .await
        .map_err(|e| ConvertError::Network(e.to_string()))?;

    let status = resp.status();
    if !status.is_success() {
        return Err(ConvertError::Network(format!(
            "HTTP {status} when fetching {url_str}"
        )));
    }

    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("")
        .to_lowercase();

    let body = resp
        .text()
        .await
        .map_err(|e| ConvertError::Network(e.to_string()))?;

    if (content_type.contains("xml")
        || content_type.contains("rss")
        || content_type.contains("atom"))
        && let Some(feed_md) = try_convert_rss_or_atom(&body)
    {
        return Ok((feed_md, "rss-atom (pure-rust)"));
    }

    if content_type.contains("json") {
        let pretty = serde_json::from_str::<serde_json::Value>(&body)
            .and_then(|v| serde_json::to_string_pretty(&v))
            .unwrap_or(body);
        return Ok((format!("```json\n{pretty}\n```\n"), "http-json"));
    }

    if content_type.contains("text/plain") || content_type.contains("text/markdown") {
        return Ok((body, "http-text"));
    }

    let md = html_to_markdown(&body)?;
    Ok((
        format!("<!-- Source: {url_str} -->\n\n{md}"),
        "reqwest+htmd (pure-rust)",
    ))
}

/// Pure-Rust MIT-licensed EPUB reader (`META-INF/container.xml` → OPF → XHTML chapters via `htmd`).
pub fn convert_epub(path: &Path) -> ConvertResult<(String, &'static str)> {
    let file = File::open(path)?;
    let mut archive = ZipArchive::new(file).map_err(|e| ConvertError::Parse {
        format: "epub".into(),
        message: format!("invalid EPUB archive: {e}"),
    })?;

    let container_xml =
        read_zip_string(&mut archive, "META-INF/container.xml").ok_or_else(|| {
            ConvertError::Parse {
                format: "epub".into(),
                message: "missing META-INF/container.xml".into(),
            }
        })?;

    let opf_path = parse_epub_rootfile(&container_xml).ok_or_else(|| ConvertError::Parse {
        format: "epub".into(),
        message: "unable to locate OPF rootfile in container.xml".into(),
    })?;

    let opf_xml = read_zip_string(&mut archive, &opf_path).ok_or_else(|| ConvertError::Parse {
        format: "epub".into(),
        message: format!("missing OPF package file: {opf_path}"),
    })?;

    let opf_dir = Path::new(&opf_path)
        .parent()
        .map(Path::to_path_buf)
        .unwrap_or_default();
    let (title, author, spine_hrefs) = parse_epub_opf(&opf_xml);

    let mut sections = Vec::new();
    let book_title = title.unwrap_or_else(|| {
        path.file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("eBook")
            .to_string()
    });
    sections.push(format!("# {book_title}"));
    if let Some(creator) = author {
        sections.push(format!("\n*Author: {creator}*"));
    }
    sections.push(String::new());

    let mut chapters_extracted = 0usize;
    for href in spine_hrefs {
        let normalized_path = join_zip_path(&opf_dir, &href);
        if let Some(xhtml) = read_zip_string(&mut archive, &normalized_path)
            && let Ok(md) = html_to_markdown(&xhtml)
            && !md.trim().is_empty()
        {
            chapters_extracted += 1;
            sections.push(md.trim().to_string());
            sections.push("\n---\n".into());
        }
    }

    if chapters_extracted == 0 {
        return Err(ConvertError::EmptyContent {
            path: path.to_path_buf(),
            reason: "EPUB spine yielded no readable chapters".into(),
        });
    }

    Ok((
        collapse_blank_lines(&sections.join("\n")),
        "epub-oebps+htmd (pure-rust)",
    ))
}

fn read_zip_string(archive: &mut ZipArchive<File>, path: &str) -> Option<String> {
    let mut entry = archive.by_name(path).ok()?;
    let mut buf = String::new();
    entry.read_to_string(&mut buf).ok()?;
    Some(buf)
}

fn join_zip_path(base: &Path, href: &str) -> String {
    let clean_href = href.split('#').next().unwrap_or(href);
    let joined: PathBuf = if base.as_os_str().is_empty() {
        PathBuf::from(clean_href)
    } else {
        base.join(clean_href)
    };
    joined
        .to_string_lossy()
        .replace('\\', "/")
        .trim_start_matches("./")
        .to_string()
}

fn local_name(raw: &str) -> &str {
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

fn parse_epub_rootfile(container_xml: &str) -> Option<String> {
    let mut reader = XmlReader::from_str(container_xml);
    let mut buf = Vec::new();
    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Empty(e)) | Ok(Event::Start(e)) => {
                if local_name(e.name().as_ref()) == "rootfile" {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == "full-path"
                            && let Ok(val) = attr.normalized_value(XmlVersion::Implicit1_0)
                        {
                            return Some(val.into_owned());
                        }
                    }
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }
    None
}

fn parse_epub_opf(opf_xml: &str) -> (Option<String>, Option<String>, Vec<String>) {
    let mut reader = XmlReader::from_str(opf_xml);
    let mut buf = Vec::new();

    let mut title: Option<String> = None;
    let mut author: Option<String> = None;
    let mut manifest: HashMap<String, String> = HashMap::new();
    let mut spine_ids: Vec<String> = Vec::new();
    let mut current_tag: Option<String> = None;

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = local_name(e.name().as_ref()).to_string();
                match name.as_str() {
                    "title" | "creator" => current_tag = Some(name),
                    "item" => {
                        let mut id = None;
                        let mut href = None;
                        for attr in e.attributes().flatten() {
                            match attr.key.as_ref() {
                                "id" => {
                                    id = attr
                                        .normalized_value(XmlVersion::Implicit1_0)
                                        .ok()
                                        .map(|v| v.into_owned())
                                }
                                "href" => {
                                    href = attr
                                        .normalized_value(XmlVersion::Implicit1_0)
                                        .ok()
                                        .map(|v| v.into_owned())
                                }
                                _ => {}
                            }
                        }
                        if let (Some(k), Some(v)) = (id, href) {
                            manifest.insert(k, v);
                        }
                    }
                    "itemref" => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == "idref"
                                && let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0)
                            {
                                spine_ids.push(v.into_owned());
                            }
                        }
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => match local_name(e.name().as_ref()) {
                "item" => {
                    let mut id = None;
                    let mut href = None;
                    for attr in e.attributes().flatten() {
                        match attr.key.as_ref() {
                            "id" => {
                                id = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .ok()
                                    .map(|v| v.into_owned())
                            }
                            "href" => {
                                href = attr
                                    .normalized_value(XmlVersion::Implicit1_0)
                                    .ok()
                                    .map(|v| v.into_owned())
                            }
                            _ => {}
                        }
                    }
                    if let (Some(k), Some(v)) = (id, href) {
                        manifest.insert(k, v);
                    }
                }
                "itemref" => {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == "idref"
                            && let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0)
                        {
                            spine_ids.push(v.into_owned());
                        }
                    }
                }
                _ => {}
            },
            Ok(Event::Text(e)) => {
                if let Some(tag) = &current_tag {
                    let trimmed = e.as_ref().trim();
                    if !trimmed.is_empty() {
                        match tag.as_str() {
                            "title" if title.is_none() => title = Some(trimmed.to_string()),
                            "creator" if author.is_none() => author = Some(trimmed.to_string()),
                            _ => {}
                        }
                    }
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some(tag) = &current_tag {
                    let resolved = resolve_xml_ref(&e);
                    match tag.as_str() {
                        "title" => title.get_or_insert_with(String::new).push_str(&resolved),
                        "creator" => author.get_or_insert_with(String::new).push_str(&resolved),
                        _ => {}
                    }
                }
            }
            Ok(Event::End(_)) => {
                current_tag = None;
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    let spine_hrefs = spine_ids
        .into_iter()
        .filter_map(|id| manifest.get(&id).cloned())
        .collect();

    (title, author, spine_hrefs)
}

/// Detect and convert RSS 2.0 or Atom XML feeds to structured Markdown.
pub fn try_convert_rss_or_atom(xml: &str) -> Option<String> {
    let trimmed = xml.trim_start();
    if !trimmed.contains("<rss") && !trimmed.contains("<feed") {
        return None;
    }

    let mut reader = XmlReader::from_str(xml);
    let mut buf = Vec::new();
    let mut feed_title = String::new();
    let mut entries: Vec<(String, String, String)> = Vec::new();

    let mut in_item = false;
    let mut item_title = String::new();
    let mut item_link = String::new();
    let mut item_desc = String::new();
    let mut active_tag: Option<String> = None;

    fn push_feed_text(
        tag: &str,
        text: &str,
        in_item: bool,
        feed_title: &mut String,
        item_title: &mut String,
        item_link: &mut String,
        item_desc: &mut String,
    ) {
        let trimmed = text.trim();
        if trimmed.is_empty() {
            return;
        }
        if in_item {
            match tag {
                "title" => item_title.push_str(trimmed),
                "link" if item_link.is_empty() => item_link.push_str(trimmed),
                "description" | "summary" | "content" if item_desc.is_empty() => {
                    item_desc.push_str(trimmed);
                }
                _ => {}
            }
        } else if tag == "title" && feed_title.is_empty() {
            feed_title.push_str(trimmed);
        }
    }

    loop {
        match reader.read_event_into(&mut buf) {
            Ok(Event::Start(e)) => {
                let name = local_name(e.name().as_ref()).to_string();
                match name.as_str() {
                    "item" | "entry" => {
                        in_item = true;
                        item_title.clear();
                        item_link.clear();
                        item_desc.clear();
                    }
                    "link" if in_item => {
                        for attr in e.attributes().flatten() {
                            if attr.key.as_ref() == "href"
                                && let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0)
                            {
                                item_link = v.into_owned();
                            }
                        }
                        active_tag = Some(name);
                    }
                    "title" | "description" | "summary" | "content" => {
                        active_tag = Some(name);
                    }
                    _ => {}
                }
            }
            Ok(Event::Empty(e)) => {
                if local_name(e.name().as_ref()) == "link" && in_item {
                    for attr in e.attributes().flatten() {
                        if attr.key.as_ref() == "href"
                            && let Ok(v) = attr.normalized_value(XmlVersion::Implicit1_0)
                        {
                            item_link = v.into_owned();
                        }
                    }
                }
            }
            Ok(Event::Text(e)) => {
                if let Some(tag) = &active_tag {
                    push_feed_text(
                        tag,
                        e.as_ref(),
                        in_item,
                        &mut feed_title,
                        &mut item_title,
                        &mut item_link,
                        &mut item_desc,
                    );
                }
            }
            Ok(Event::GeneralRef(e)) => {
                if let Some(tag) = &active_tag {
                    let resolved = resolve_xml_ref(&e);
                    push_feed_text(
                        tag,
                        &resolved,
                        in_item,
                        &mut feed_title,
                        &mut item_title,
                        &mut item_link,
                        &mut item_desc,
                    );
                }
            }
            Ok(Event::CData(e)) => {
                if let Some(tag) = &active_tag {
                    push_feed_text(
                        tag,
                        e.as_ref(),
                        in_item,
                        &mut feed_title,
                        &mut item_title,
                        &mut item_link,
                        &mut item_desc,
                    );
                }
            }
            Ok(Event::End(e)) => {
                let qname = e.name();
                let name = local_name(qname.as_ref());
                if matches!(name, "item" | "entry") && in_item {
                    if !item_title.is_empty() || !item_desc.is_empty() {
                        entries.push((
                            item_title.trim().to_string(),
                            item_link.trim().to_string(),
                            item_desc.trim().to_string(),
                        ));
                    }
                    in_item = false;
                }
                active_tag = None;
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
        buf.clear();
    }

    if entries.is_empty() {
        return None;
    }

    let mut lines = vec![
        format!(
            "# {}",
            if feed_title.is_empty() {
                "Feed"
            } else {
                &feed_title
            }
        ),
        String::new(),
    ];
    for (title, link, desc) in entries {
        if !link.is_empty() {
            lines.push(format!("## [{title}]({link})"));
        } else {
            lines.push(format!("## {title}"));
        }
        lines.push(String::new());
        if !desc.is_empty() {
            let rendered = html_to_markdown(&desc).unwrap_or(desc);
            lines.push(rendered.trim().to_string());
            lines.push(String::new());
        }
    }

    Some(collapse_blank_lines(&lines.join("\n")))
}

fn collapse_blank_lines(input: &str) -> String {
    let normalized = input.replace("\r\n", "\n");
    let mut out = Vec::new();
    let mut blank_run = 0usize;
    for line in normalized.lines() {
        if line.trim().is_empty() {
            blank_run += 1;
            if blank_run <= 1 {
                out.push("");
            }
        } else {
            blank_run = 0;
            out.push(line.trim_end());
        }
    }
    out.join("\n").trim().to_string() + "\n"
}
