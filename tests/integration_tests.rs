use anything_to_md::report::render_batch_report;
use anything_to_md::{AnythingToMd, BackendStatus, ConverterConfig};
use std::fs::File;
use std::io::{BufRead, BufReader, Write};
use std::path::Path;
use std::process::{Command, Stdio};
use zip::ZipWriter;
use zip::write::SimpleFileOptions;

fn write_zip_fixture(path: &Path, entries: &[(&str, &str)]) {
    let file = File::create(path).expect("create zip");
    let mut zip = ZipWriter::new(file);
    let opts = SimpleFileOptions::default();
    for (name, content) in entries {
        zip.start_file(*name, opts).expect("start entry");
        zip.write_all(content.as_bytes()).expect("write entry");
    }
    zip.finish().expect("finish zip");
}

#[test]
fn converts_docx_with_headings_links_lists_and_tables() {
    let tmp = tempfile::tempdir().unwrap();
    let docx_path = tmp.path().join("sample.docx");

    let rels = r#"<?xml version="1.0" encoding="UTF-8"?>
<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">
  <Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/hyperlink" Target="https://www.rust-lang.org" TargetMode="External"/>
</Relationships>"#;

    let doc_xml = r#"<?xml version="1.0" encoding="UTF-8"?>
<w:document xmlns:w="http://schemas.openxmlformats.org/wordprocessingml/2006/main"
            xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">
  <w:body>
    <w:p>
      <w:pPr><w:pStyle w:val="Heading1"/></w:pPr>
      <w:r><w:t>Architecture Report</w:t></w:r>
    </w:p>
    <w:p>
      <w:r><w:rPr><w:b/></w:rPr><w:t>Rust</w:t></w:r>
      <w:r><w:t> is fast and safe. Visit </w:t></w:r>
      <w:hyperlink r:id="rId1"><w:r><w:t>Rust Site</w:t></w:r></w:hyperlink>
    </w:p>
    <w:p>
      <w:pPr><w:numPr><w:ilvl w:val="0"/><w:numId w:val="1"/></w:numPr></w:pPr>
      <w:r><w:t>First bullet</w:t></w:r>
    </w:p>
    <w:tbl>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Engine</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Speed</w:t></w:r></w:p></w:tc>
      </w:tr>
      <w:tr>
        <w:tc><w:p><w:r><w:t>Rust</w:t></w:r></w:p></w:tc>
        <w:tc><w:p><w:r><w:t>Fast</w:t></w:r></w:p></w:tc>
      </w:tr>
    </w:tbl>
  </w:body>
</w:document>"#;

    write_zip_fixture(
        &docx_path,
        &[
            ("word/document.xml", doc_xml),
            ("word/_rels/document.xml.rels", rels),
        ],
    );

    let converter = AnythingToMd::default();
    let res = converter.convert_file(&docx_path, Some(tmp.path()), None);
    assert!(res.success, "docx conversion failed: {:?}", res.error);
    let md = res.markdown.unwrap();
    assert!(md.contains("# Architecture Report"), "md:\n{md}");
    assert!(md.contains("**Rust**"), "md:\n{md}");
    assert!(
        md.contains("[Rust Site](https://www.rust-lang.org)"),
        "md:\n{md}"
    );
    assert!(md.contains("- First bullet"), "md:\n{md}");
    assert!(md.contains("| Engine | Speed |"), "md:\n{md}");
    assert!(md.contains("| Rust | Fast |"), "md:\n{md}");
}

#[test]
fn converts_pptx_with_slides_tables_and_notes() {
    let tmp = tempfile::tempdir().unwrap();
    let pptx_path = tmp.path().join("deck.pptx");

    let slide1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<p:sld xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
       xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
  <p:cSld><p:spTree>
    <p:sp>
      <p:nvSpPr><p:nvPr><p:ph type="title"/></p:nvPr></p:nvSpPr>
      <p:txBody><a:p><a:r><a:t>Intro to Rust</a:t></a:r></a:p></p:txBody>
    </p:sp>
    <p:sp>
      <p:nvSpPr><p:nvPr/></p:nvSpPr>
      <p:txBody><a:p><a:r><a:t>Zero-cost abstractions</a:t></a:r></a:p></p:txBody>
    </p:sp>
  </p:spTree></p:cSld>
</p:sld>"#;

    let notes1 = r#"<?xml version="1.0" encoding="UTF-8"?>
<p:notes xmlns:p="http://schemas.openxmlformats.org/presentationml/2006/main"
         xmlns:a="http://schemas.openxmlformats.org/drawingml/2006/main">
  <p:cSld><p:spTree><p:sp><p:txBody>
    <a:p><a:r><a:t>Remember to demo MCP server.</a:t></a:r></a:p>
  </p:txBody></p:sp></p:spTree></p:cSld>
</p:notes>"#;

    write_zip_fixture(
        &pptx_path,
        &[
            ("ppt/slides/slide1.xml", slide1),
            ("ppt/notesSlides/notesSlide1.xml", notes1),
        ],
    );

    let converter = AnythingToMd::default();
    let res = converter.convert_file(&pptx_path, Some(tmp.path()), None);
    assert!(res.success, "pptx conversion failed: {:?}", res.error);
    let md = res.markdown.unwrap();
    assert!(md.contains("## Slide 1: Intro to Rust"), "md:\n{md}");
    assert!(md.contains("- Zero-cost abstractions"), "md:\n{md}");
    assert!(md.contains("Remember to demo MCP server."), "md:\n{md}");
}

#[test]
fn converts_epub_html_csv_ipynb_rss_and_rtf() {
    let tmp = tempfile::tempdir().unwrap();
    let converter = AnythingToMd::default();

    // 1. EPUB
    let epub_path = tmp.path().join("book.epub");
    write_zip_fixture(
        &epub_path,
        &[
            (
                "META-INF/container.xml",
                r#"<?xml version="1.0"?><container version="1.0" xmlns="urn:oasis:names:tc:opendocument:xmlns:container"><rootfiles><rootfile full-path="OEBPS/content.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#,
            ),
            (
                "OEBPS/content.opf",
                r#"<?xml version="1.0"?><package xmlns="http://www.idpf.org/2007/opf"><metadata xmlns:dc="http://purl.org/dc/elements/1.1/"><dc:title>Rust Book</dc:title><dc:creator>Ferris</dc:creator></metadata><manifest><item id="ch1" href="ch1.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="ch1"/></spine></package>"#,
            ),
            (
                "OEBPS/ch1.xhtml",
                r#"<html><body><h2>Chapter 1</h2><p>Hello from EPUB!</p></body></html>"#,
            ),
        ],
    );
    let epub_res = converter.convert_file(&epub_path, Some(tmp.path()), None);
    assert!(epub_res.success, "epub failed: {:?}", epub_res.error);
    let epub_md = epub_res.markdown.unwrap();
    assert!(epub_md.contains("# Rust Book"), "epub:\n{epub_md}");
    assert!(epub_md.contains("Ferris"), "epub:\n{epub_md}");
    assert!(epub_md.contains("Hello from EPUB!"), "epub:\n{epub_md}");

    // 2. HTML (strips script tags)
    let html_path = tmp.path().join("page.html");
    std::fs::write(
        &html_path,
        "<html><head><script>alert(1)</script></head><body><h1>Hello HTML</h1><p>Body <b>text</b></p></body></html>",
    )
    .unwrap();
    let html_res = converter.convert_file(&html_path, Some(tmp.path()), None);
    assert!(html_res.success);
    let html_md = html_res.markdown.unwrap();
    assert!(html_md.contains("Hello HTML"));
    assert!(!html_md.contains("alert(1)"));

    // 3. CSV
    let csv_path = tmp.path().join("metrics.csv");
    std::fs::write(&csv_path, "Name,Value\nLatency,2ms\nThroughput,5000\n").unwrap();
    let csv_res = converter.convert_file(&csv_path, Some(tmp.path()), None);
    assert!(csv_res.success);
    assert!(csv_res.markdown.unwrap().contains("| Latency | 2ms |"));

    // 4. Jupyter Notebook (.ipynb)
    let nb_path = tmp.path().join("analysis.ipynb");
    std::fs::write(
        &nb_path,
        r##"{"metadata":{"kernelspec":{"language":"python"}},"cells":[{"cell_type":"markdown","source":["# Analysis"]},{"cell_type":"code","source":["print(1 + 1)"],"outputs":[{"text":["2\n"]}]}]}"##,
    )
    .unwrap();
    let nb_res = converter.convert_file(&nb_path, Some(tmp.path()), None);
    assert!(nb_res.success);
    let nb_md = nb_res.markdown.unwrap();
    assert!(nb_md.contains("# Analysis"));
    assert!(nb_md.contains("```python\nprint(1 + 1)\n```"));

    // 5. RSS XML
    let rss_path = tmp.path().join("feed.xml");
    std::fs::write(
        &rss_path,
        r#"<rss version="2.0"><channel><title>Tech Feed</title><item><title>Rust 2026</title><link>https://example.com/1</link><description>Fast builds.</description></item></channel></rss>"#,
    )
    .unwrap();
    let rss_res = converter.convert_file(&rss_path, Some(tmp.path()), None);
    assert!(rss_res.success);
    let rss_md = rss_res.markdown.unwrap();
    assert!(rss_md.contains("# Tech Feed"));
    assert!(rss_md.contains("[Rust 2026](https://example.com/1)"));

    // 6. RTF
    let rtf_path = tmp.path().join("memo.rtf");
    std::fs::write(
        &rtf_path,
        r"{\rtf1\ansi{\fonttbl\f0 Helvetica;}\f0 Hello RTF\par Second line.}",
    )
    .unwrap();
    let rtf_res = converter.convert_file(&rtf_path, Some(tmp.path()), None);
    assert!(rtf_res.success);
    let rtf_md = rtf_res.markdown.unwrap();
    assert!(rtf_md.contains("Hello RTF"));
    assert!(rtf_md.contains("Second line."));
}

#[test]
fn converts_pdf_pure_rust() {
    use lopdf::content::{Content, Operation};
    use lopdf::{Document, Object, Stream, dictionary};

    let tmp = tempfile::tempdir().unwrap();
    let pdf_path = tmp.path().join("sample.pdf");

    // Create a minimal valid PDF with selectable text
    let mut doc = Document::with_version("1.5");
    let pages_id = doc.new_object_id();
    let font_id = doc.add_object(dictionary! {
        "Type" => "Font",
        "Subtype" => "Type1",
        "BaseFont" => "Helvetica",
    });
    let resources_id = doc.add_object(dictionary! {
        "Font" => dictionary! { "F1" => font_id },
    });
    let content = Content {
        operations: vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 14.into()]),
            Operation::new("Td", vec![72.into(), 720.into()]),
            Operation::new(
                "Tj",
                vec![Object::string_literal(
                    "Anything-to-MD Rust PDF extraction verification text for integration tests.",
                )],
            ),
            Operation::new("ET", vec![]),
        ],
    };
    let content_id = doc.add_object(Stream::new(dictionary! {}, content.encode().unwrap()));
    let page_id = doc.add_object(dictionary! {
        "Type" => "Page",
        "Parent" => pages_id,
        "Contents" => content_id,
        "Resources" => resources_id,
        "MediaBox" => vec![0.into(), 0.into(), 612.into(), 792.into()],
    });
    let pages = dictionary! {
        "Type" => "Pages",
        "Kids" => vec![page_id.into()],
        "Count" => 1,
    };
    doc.objects.insert(pages_id, Object::Dictionary(pages));
    let catalog_id = doc.add_object(dictionary! {
        "Type" => "Catalog",
        "Pages" => pages_id,
    });
    doc.trailer.set("Root", catalog_id);
    doc.save(&pdf_path).unwrap();

    let cfg = ConverterConfig {
        enable_mineru: false,
        ..Default::default()
    };
    let converter = AnythingToMd::new(cfg);

    let res = converter.convert_file(&pdf_path, Some(tmp.path()), None);
    assert!(res.success, "pdf failed: {:?}", res.error);
    let md = res.markdown.unwrap();
    assert!(
        md.contains("Anything-to-MD Rust PDF extraction"),
        "pdf md:\n{md}"
    );
}

#[test]
fn converts_directory_in_parallel_with_skips_and_report() {
    let tmp = tempfile::tempdir().unwrap();
    let src = tmp.path().join("src_docs");
    let nested = src.join("sub");
    std::fs::create_dir_all(&nested).unwrap();

    std::fs::write(src.join("a.html"), "<h1>Doc A</h1><p>Alpha</p>").unwrap();
    std::fs::write(nested.join("b.csv"), "k,v\nx,1\n").unwrap();
    std::fs::write(nested.join("draft_ignore.html"), "<h1>Draft</h1>").unwrap();
    std::fs::write(src.join("notes.txt"), "plain text skipped in batch").unwrap();

    // Put target inside source to test automatic target exclusion
    let target = src.join("anything-to-md");

    let cfg = ConverterConfig {
        skip_patterns: vec!["draft_*".into()],
        jobs: 2,
        ..Default::default()
    };
    let converter = AnythingToMd::new(cfg);

    let batch = converter.convert_directory(&src, &target, true).unwrap();
    assert_eq!(batch.total_files, 2);
    assert_eq!(batch.converted, 2);
    assert_eq!(batch.failed, 0);
    assert!(batch.skipped >= 2);
    assert!(target.join("a.html.md").is_file());
    assert!(target.join("sub/b.csv.md").is_file());
    assert!(!target.join("sub/draft_ignore.html.md").exists());

    let report = render_batch_report(&batch);
    assert!(report.contains("# Conversion Report"));
    assert!(report.contains("**Converted**: 2"));
}

#[test]
fn video_router_end_to_end_with_sidecar_subtitle() {
    let cfg = ConverterConfig::default();
    let status = BackendStatus::detect(&cfg);
    if status.external_tools.ffmpeg.is_none() || status.external_tools.ffprobe.is_none() {
        eprintln!("Skipping video test: ffmpeg/ffprobe not installed");
        return;
    }

    let tmp = tempfile::tempdir().unwrap();
    let video_path = tmp.path().join("demo.mp4");
    let srt_path = tmp.path().join("demo.srt");

    // Generate a tiny 2-second black silent video with ffmpeg
    let ok = Command::new("ffmpeg")
        .args([
            "-y",
            "-v",
            "error",
            "-f",
            "lavfi",
            "-i",
            "color=c=black:s=320x240:d=2",
            "-f",
            "lavfi",
            "-i",
            "anullsrc=r=16000:cl=mono",
            "-shortest",
            "-c:v",
            "libx264",
            "-c:a",
            "aac",
        ])
        .arg(&video_path)
        .status()
        .map(|s| s.success())
        .unwrap_or(false);

    if !ok {
        eprintln!("Skipping video test: ffmpeg failed to synthesize mp4");
        return;
    }

    std::fs::write(
        &srt_path,
        "1\n00:00:00,500 --> 00:00:01,800\nWelcome to Anything-to-MD Rust\n",
    )
    .unwrap();

    let converter = AnythingToMd::new(cfg);
    let res = converter.convert_file(&video_path, Some(tmp.path()), None);
    assert!(res.success, "video conversion failed: {:?}", res.error);
    assert_eq!(res.engine.as_deref(), Some("video-router:sidecar_subtitle"));
    let md = res.markdown.unwrap();
    assert!(md.contains("Welcome to Anything-to-MD Rust"), "md:\n{md}");
}

#[test]
fn mcp_server_stdio_handshake_and_tools() {
    let bin = env!("CARGO_BIN_EXE_anything-to-md-mcp");
    let mut child = Command::new(bin)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn anything-to-md-mcp");

    let mut stdin = child.stdin.take().unwrap();
    let stdout = child.stdout.take().unwrap();
    let mut reader = BufReader::new(stdout);

    // 1. initialize
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":1,"method":"initialize","params":{{"protocolVersion":"2025-03-26","capabilities":{{}},"clientInfo":{{"name":"test-client","version":"0.1.0"}}}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();

    let mut init_line = String::new();
    reader.read_line(&mut init_line).unwrap();
    let init_json: serde_json::Value = serde_json::from_str(&init_line).expect("valid init JSON");
    assert_eq!(init_json["id"], 1);
    assert_eq!(init_json["result"]["serverInfo"]["name"], "anything-to-md");

    // 2. notifications/initialized
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","method":"notifications/initialized"}}"#
    )
    .unwrap();

    // 3. tools/list
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":2,"method":"tools/list","params":{{}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();

    let mut list_line = String::new();
    reader.read_line(&mut list_line).unwrap();
    let list_json: serde_json::Value = serde_json::from_str(&list_line).expect("valid list JSON");
    let tools = list_json["result"]["tools"]
        .as_array()
        .expect("tools array");
    let tool_names: Vec<&str> = tools.iter().filter_map(|t| t["name"].as_str()).collect();
    assert!(tool_names.contains(&"convert_file_to_markdown"));
    assert!(tool_names.contains(&"convert_directory_to_markdown"));
    assert!(tool_names.contains(&"convert_youtube_to_markdown"));
    assert!(tool_names.contains(&"get_supported_formats"));
    assert!(tool_names.contains(&"get_backend_status"));

    // 4. tools/call: get_supported_formats
    writeln!(
        stdin,
        r#"{{"jsonrpc":"2.0","id":3,"method":"tools/call","params":{{"name":"get_supported_formats","arguments":{{}}}}}}"#
    )
    .unwrap();
    stdin.flush().unwrap();

    let mut call_line = String::new();
    reader.read_line(&mut call_line).unwrap();
    let call_json: serde_json::Value = serde_json::from_str(&call_line).expect("valid call JSON");
    let content_text = call_json["result"]["content"][0]["text"]
        .as_str()
        .expect("tool content text");
    assert!(content_text.contains(".pdf"));
    assert!(content_text.contains(".docx"));

    drop(stdin);
    let _ = child.wait();
}

#[test]
fn atmd_short_cli_alias_works() {
    let atmd = env!("CARGO_BIN_EXE_atmd");

    // 1. `atmd doctor --json`
    let doctor_out = Command::new(atmd)
        .args(["doctor", "--json"])
        .output()
        .expect("run atmd doctor");
    assert!(doctor_out.status.success());
    let status: serde_json::Value =
        serde_json::from_slice(&doctor_out.stdout).expect("valid doctor JSON");
    assert_eq!(status["compiled_features"]["pure_rust_documents"], true);

    // 2. `atmd file <input> -p`
    let tmp = tempfile::tempdir().unwrap();
    let html_path = tmp.path().join("hello.html");
    std::fs::write(
        &html_path,
        "<h1>Hello ATMD</h1><p>Short CLI alias works.</p>",
    )
    .unwrap();

    let file_out = Command::new(atmd)
        .arg("file")
        .arg(&html_path)
        .args(["-o"])
        .arg(tmp.path())
        .arg("-p")
        .output()
        .expect("run atmd file");
    assert!(file_out.status.success());
    let stdout = String::from_utf8_lossy(&file_out.stdout);
    assert!(stdout.contains("Hello ATMD"), "stdout:\n{stdout}");
    assert!(tmp.path().join("hello.md").is_file());
}
