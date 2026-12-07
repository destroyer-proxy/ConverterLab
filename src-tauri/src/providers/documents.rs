use super::data::{decode_text, read_bytes, read_text};
use super::{Capability, Context};
use lopdf::content::{Content, Operation};
use lopdf::{Document, Object, Stream, StringFormat, dictionary};
use pulldown_cmark::{Event, Options, Parser, Tag, html};
use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::fs::File;
use std::io::{BufReader, Read, Write};
use std::path::Path;

const MAX_TEXT_BYTES: u64 = 8 * 1024 * 1024;
const MAX_PDF_BYTES: u64 = 32 * 1024 * 1024;
const MAX_OFFICE_PACKAGE_BYTES: u64 = 64 * 1024 * 1024;
const FONT: &[u8] = include_bytes!("../../assets/IBMPlexMono-Regular.ttf");
const FONT_NAME: &str = "IBMPlexMono";
const WORD: &[&str] = &[
    "http://schemas.openxmlformats.org/wordprocessingml/2006/main",
    "http://purl.oclc.org/ooxml/wordprocessingml/main",
];
const OPEN_DOCUMENT_TEXT: &str = "urn:oasis:names:tc:opendocument:xmlns:text:1.0";
const OPEN_DOCUMENT_OFFICE: &str = "urn:oasis:names:tc:opendocument:xmlns:office:1.0";
const EPUB_CONTAINER: &str = "urn:oasis:names:tc:opendocument:xmlns:container";
const EPUB_PACKAGE: &str = "http://www.idpf.org/2007/opf";

pub(crate) fn capabilities() -> Vec<Capability> {
    vec![
        Capability::new(
            "documents",
            &["md", "html", "docx", "odt", "pdf", "epub"],
            "txt",
            vec![],
            "Extracts the main text. PDF needs a text layer. EPUB supports unencrypted HTML and XHTML chapters in reading order.",
        ),
        Capability::new(
            "documents",
            &["txt"],
            "md",
            vec![],
            "Puts plain text in a Markdown literal block to preserve punctuation and spacing.",
        ),
        Capability::new(
            "documents",
            &["txt", "md"],
            "html",
            vec![],
            "Writes standalone local HTML. Markdown preserves ordinary headings, lists and tables. Embedded raw HTML is escaped.",
        ),
        Capability::new(
            "documents",
            &["txt", "md", "html", "docx", "odt"],
            "pdf",
            vec![],
            "Creates a paginated text-only PDF with an embedded IBM Plex Mono font. Original layout and images are outside this conversion. Unsupported characters are reported.",
        ),
        Capability::new(
            "documents",
            &["txt", "md", "html", "docx", "odt"],
            "rtf",
            vec![],
            "Writes Unicode text in a basic Rich Text Format document.",
        ),
    ]
}

pub(crate) fn convert(ctx: &Context<'_>) -> Result<(), String> {
    ctx.check_cancelled()?;
    let result = match (ctx.input, ctx.output) {
        ("txt", "md") => markdown_literal(&read_text(ctx.source, MAX_TEXT_BYTES)?),
        ("txt", "html") => html_page(&format!(
            "<pre>{}</pre>",
            quick_xml::escape::escape(&read_text(ctx.source, MAX_TEXT_BYTES)?)
        )),
        ("md", "html") => html_page(&markdown_html(&read_text(ctx.source, MAX_TEXT_BYTES)?)),
        (_, "txt") => plain_text(ctx)?,
        (_, "rtf") => rich_text(&plain_text(ctx)?),
        (_, "pdf") => {
            let text = plain_text(ctx)?;
            return make_pdf(&text, ctx);
        }
        _ => return Err("Unsupported document conversion".into()),
    };
    ctx.check_cancelled()?;
    File::create(ctx.destination)
        .and_then(|mut file| file.write_all(result.as_bytes()))
        .map_err(describe)
}

fn describe(error: impl std::fmt::Display) -> String {
    error.to_string()
}

fn plain_text(ctx: &Context<'_>) -> Result<String, String> {
    match ctx.input {
        "txt" => read_text(ctx.source, MAX_TEXT_BYTES),
        "md" => html_text(&markdown_html(&read_text(ctx.source, MAX_TEXT_BYTES)?)),
        "html" => html_text(&read_text(ctx.source, MAX_TEXT_BYTES)?),
        "docx" => office_text(ctx.source, true),
        "odt" => office_text(ctx.source, false),
        "pdf" => pdf_text(ctx),
        "epub" => epub_text(ctx),
        _ => Err("Unsupported document source".into()),
    }
}

fn markdown_literal(text: &str) -> String {
    let mut run = 0;
    let mut largest = 0;
    for byte in text.bytes() {
        run = if byte == b'`' { run + 1 } else { 0 };
        largest = largest.max(run);
    }
    let marker = "`".repeat((largest + 1).max(3));
    let line_break = if text.ends_with('\n') || text.is_empty() {
        ""
    } else {
        "\n"
    };
    format!("{marker}\n{text}{line_break}{marker}\n")
}

fn markdown_html(source: &str) -> String {
    let options = Options::ENABLE_TABLES
        | Options::ENABLE_TASKLISTS
        | Options::ENABLE_STRIKETHROUGH
        | Options::ENABLE_FOOTNOTES;
    let events = Parser::new_ext(source, options).map(|event| match event {
        Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
        Event::Start(Tag::Link {
            link_type,
            dest_url,
            title,
            id,
        }) => {
            let lower = dest_url.trim().to_ascii_lowercase();
            let is_ordinary = lower.starts_with("https://")
                || lower.starts_with("http://")
                || lower.starts_with("mailto:")
                || lower.starts_with('#');
            Event::Start(Tag::Link {
                link_type,
                dest_url: if is_ordinary { dest_url } else { "#".into() },
                title,
                id,
            })
        }
        event => event,
    });
    let mut output = String::new();
    html::push_html(&mut output, events);
    output
}

fn html_page(body: &str) -> String {
    format!(
        "<!doctype html>\n<html><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\"><meta http-equiv=\"Content-Security-Policy\" content=\"default-src 'none'; img-src data:; style-src 'unsafe-inline'; form-action 'none'; base-uri 'none'\"><title>ConverterLab document</title><style>body{{font:16px/1.65 system-ui,sans-serif;margin:3rem auto;padding:0 1rem;max-width:750px;color:#202329}}pre{{white-space:pre-wrap;padding:1rem;background:#f3f4f6}}table{{border-collapse:collapse}}th,td{{padding:.3rem .6rem;border:1px solid #bcc2cd}}</style></head><body>\n{body}\n</body></html>\n"
    )
}

fn html_text(source: &str) -> Result<String, String> {
    html2text::from_read(source.as_bytes(), 112).map_err(describe)
}

fn office_text(path: &Path, docx: bool) -> Result<String, String> {
    let file = File::open(path).map_err(describe)?;
    if file.metadata().map_err(describe)?.len() > MAX_OFFICE_PACKAGE_BYTES {
        return Err("Office package exceeds 64 MiB".into());
    }
    let mut archive = zip::ZipArchive::new(BufReader::new(file)).map_err(describe)?;
    if archive.len() > 10_000 {
        return Err("Office package has too many entries".into());
    }
    let part = if docx {
        "word/document.xml"
    } else {
        "content.xml"
    };
    let entry = archive
        .by_name(part)
        .map_err(|_| format!("Document package is missing {part}"))?;
    if entry.size() > MAX_TEXT_BYTES {
        return Err("Office document body exceeds 8 MiB".into());
    }
    let mut bytes = Vec::new();
    entry
        .take(MAX_TEXT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(describe)?;
    if bytes.len() as u64 > MAX_TEXT_BYTES {
        return Err("Office document body exceeds 8 MiB".into());
    }
    let xml = std::str::from_utf8(&bytes).map_err(describe)?;
    let document = roxmltree::Document::parse_with_options(
        xml,
        roxmltree::ParsingOptions {
            nodes_limit: 150_000,
            ..Default::default()
        },
    )
    .map_err(describe)?;
    if docx {
        return word_body(document.root_element());
    }
    odt_body(document.root_element())
}

fn epub_text(ctx: &Context<'_>) -> Result<String, String> {
    let file = File::open(ctx.source).map_err(describe)?;
    if file.metadata().map_err(describe)?.len() > MAX_OFFICE_PACKAGE_BYTES {
        return Err("EPUB package exceeds 64 MiB".into());
    }
    let mut zip = zip::ZipArchive::new(BufReader::new(file)).map_err(describe)?;
    if zip.len() > 10_000 {
        return Err("EPUB package has too many entries".into());
    }
    let mut archive_budget = 24 * 1024 * 1024u64;
    let mime = epub_part(&mut zip, "mimetype", 32, &mut archive_budget)?;
    if mime != "application/epub+zip" {
        return Err("Invalid EPUB media type".into());
    }
    if zip
        .file_names()
        .any(|name| matches!(name, "META-INF/encryption.xml" | "META-INF/rights.xml"))
    {
        return Err(
            "EPUB package contains encryption or rights metadata and cannot be extracted".into(),
        );
    }
    let bounded_xml = |text| {
        roxmltree::Document::parse_with_options(
            text,
            roxmltree::ParsingOptions {
                nodes_limit: 25_000,
                ..Default::default()
            },
        )
        .map_err(describe)
    };
    let container = epub_part(
        &mut zip,
        "META-INF/container.xml",
        128 * 1024,
        &mut archive_budget,
    )?;
    let container_doc = bounded_xml(&container)?;
    let package_path = container_doc
        .root_element()
        .children()
        .find(|node| node.has_tag_name((EPUB_CONTAINER, "rootfiles")))
        .and_then(|node| {
            node.children().find(|node| {
                node.has_tag_name((EPUB_CONTAINER, "rootfile"))
                    && node.attribute("media-type") == Some("application/oebps-package+xml")
            })
        })
        .and_then(|node| node.attribute("full-path"))
        .ok_or("EPUB package path is missing")?;
    let package_path = resolve_epub_path("", package_path, false)?;
    let base = package_path
        .rsplit_once('/')
        .map_or("", |(parent, _)| parent);
    let package = epub_part(&mut zip, &package_path, 1024 * 1024, &mut archive_budget)?;
    let package_doc = bounded_xml(&package)?;
    let package = package_doc.root_element();
    if !package.has_tag_name((EPUB_PACKAGE, "package")) {
        return Err("Invalid EPUB package document".into());
    }
    let manifest = package
        .children()
        .find(|node| node.has_tag_name((EPUB_PACKAGE, "manifest")))
        .ok_or("EPUB lacks a manifest")?;
    let spine = package
        .children()
        .find(|node| node.has_tag_name((EPUB_PACKAGE, "spine")))
        .ok_or("EPUB lacks a reading order")?;
    let mut items = BTreeMap::new();
    for item in manifest
        .children()
        .filter(|node| node.has_tag_name((EPUB_PACKAGE, "item")))
    {
        let id = item
            .attribute("id")
            .ok_or("EPUB manifest item lacks an identifier")?;
        if items.insert(id, item).is_some() {
            return Err("EPUB manifest has duplicate identifiers".into());
        }
    }
    let mut output = String::new();
    let mut chapters = 0;
    for entry in spine
        .children()
        .filter(|node| node.has_tag_name((EPUB_PACKAGE, "itemref")))
    {
        if entry.attribute("linear") == Some("no") {
            continue;
        }
        ctx.check_cancelled()?;
        chapters += 1;
        if chapters > 500 {
            return Err("EPUB exceeds 500 reading-order chapters".into());
        }
        let id = entry
            .attribute("idref")
            .ok_or("EPUB spine entry lacks an identifier")?;
        let entry = items
            .get(id)
            .ok_or("EPUB spine references a missing manifest item")?;
        if !matches!(
            entry.attribute("media-type"),
            Some("application/xhtml+xml" | "text/html")
        ) {
            return Err("EPUB reading order contains a non-HTML chapter".into());
        }
        let name = resolve_epub_path(
            base,
            entry.attribute("href").ok_or("EPUB chapter lacks a path")?,
            true,
        )?;
        let chapter = epub_part(&mut zip, &name, 2 * 1024 * 1024, &mut archive_budget)?;
        let chapter = html_text(&chapter)?;
        if !output.is_empty() {
            output.push_str("\n\n");
        }
        output.push_str(chapter.trim());
        if output.len() as u64 > MAX_TEXT_BYTES {
            return Err("EPUB text exceeds 8 MiB".into());
        }
    }
    if output.trim().is_empty() {
        return Err("EPUB has no readable main-spine text".into());
    }
    output.push('\n');
    Ok(output)
}

fn epub_part<R: Read + std::io::Seek>(
    zip: &mut zip::ZipArchive<R>,
    name: &str,
    limit: u64,
    budget: &mut u64,
) -> Result<String, String> {
    let entry = zip.by_name(name).map_err(describe)?;
    let maximum = limit.min(*budget);
    if !entry.is_file()
        || entry.size() > maximum
        || entry
            .unix_mode()
            .is_some_and(|mode| !matches!(mode & 0o170000, 0 | 0o100000))
    {
        return Err("EPUB entry exceeds a size limit or is not a regular file".into());
    }
    let mut bytes = Vec::new();
    entry
        .take(maximum + 1)
        .read_to_end(&mut bytes)
        .map_err(describe)?;
    if bytes.len() as u64 > maximum {
        return Err("EPUB exceeds the decompressed byte budget".into());
    }
    *budget -= bytes.len() as u64;
    decode_text(&bytes)
}

fn resolve_epub_path(base: &str, reference: &str, url: bool) -> Result<String, String> {
    let invalid = || "EPUB resource paths must identify a local package member".to_owned();
    if reference.is_empty()
        || reference.starts_with('/')
        || reference.contains(['\\', ':', '?', '#'])
    {
        return Err(invalid());
    }
    let mut components = base
        .split('/')
        .filter(|part| !part.is_empty())
        .map(str::to_owned)
        .collect::<Vec<_>>();
    for part in reference.split('/') {
        let mut decoded = Vec::new();
        let mut bytes = part.bytes();
        while let Some(byte) = bytes.next() {
            if byte == b'%' && url {
                let mut hex = || {
                    bytes
                        .next()
                        .and_then(|byte| char::from(byte).to_digit(16))
                        .map(|value| value as u8)
                        .ok_or_else(invalid)
                };
                decoded.push(hex()? * 16 + hex()?);
            } else {
                decoded.push(byte);
            }
        }
        let part = String::from_utf8(decoded).map_err(describe)?;
        match part.as_str() {
            "." if url => {}
            ".." if url && components.pop().is_some() => {}
            "" | "." | ".." => return Err(invalid()),
            _ if part
                .chars()
                .any(|character| character.is_control() || "\\/:?#".contains(character)) =>
            {
                return Err(invalid());
            }
            _ => components.push(part),
        }
    }
    if components.is_empty() || components.len() > 64 {
        return Err(invalid());
    }
    Ok(components.join("/"))
}

fn word_body(root: roxmltree::Node<'_, '_>) -> Result<String, String> {
    let namespace = root
        .tag_name()
        .namespace()
        .filter(|ns| WORD.contains(ns))
        .ok_or("Unexpected Word document namespace")?;
    if root.tag_name().name() != "document" {
        return Err("Invalid Word document root".into());
    }
    let body = root
        .children()
        .find(|node| node.has_tag_name((namespace, "body")))
        .ok_or("Word document has no body")?;
    let mut text = String::new();
    for paragraph in body
        .descendants()
        .filter(|node| node.has_tag_name((namespace, "p")))
    {
        for item in paragraph
            .descendants()
            .filter(|node| node.is_element() && node.tag_name().namespace() == Some(namespace))
        {
            if item
                .ancestors()
                .skip(1)
                .find(|node| node.has_tag_name((namespace, "p")))
                != Some(paragraph)
            {
                continue;
            }
            match item.tag_name().name() {
                "t" => text.push_str(item.text().unwrap_or_default()),
                "tab" => text.push('\t'),
                "br" | "cr" => text.push('\n'),
                "noBreakHyphen" => text.push('\u{2011}'),
                _ => {}
            }
        }
        text.push('\n');
    }
    Ok(text)
}

fn odt_body(root: roxmltree::Node<'_, '_>) -> Result<String, String> {
    let body = root
        .children()
        .find(|node| node.has_tag_name((OPEN_DOCUMENT_OFFICE, "body")))
        .and_then(|node| {
            node.children()
                .find(|child| child.has_tag_name((OPEN_DOCUMENT_OFFICE, "text")))
        })
        .ok_or("OpenDocument file lacks a text body")?;
    let is_paragraph = |node: &roxmltree::Node<'_, '_>| {
        node.has_tag_name((OPEN_DOCUMENT_TEXT, "p")) || node.has_tag_name((OPEN_DOCUMENT_TEXT, "h"))
    };
    let mut text = String::new();
    for paragraph in body.descendants().filter(is_paragraph) {
        for item in paragraph.descendants().skip(1) {
            if item.ancestors().skip(1).find(is_paragraph) != Some(paragraph) {
                continue;
            }
            if item.is_text() {
                text.push_str(item.text().unwrap_or_default());
            } else if item.tag_name().namespace() == Some(OPEN_DOCUMENT_TEXT) {
                match item.tag_name().name() {
                    "s" => {
                        let spaces = item
                            .attribute((OPEN_DOCUMENT_TEXT, "c"))
                            .unwrap_or("1")
                            .parse::<usize>()
                            .map_err(describe)?;
                        if spaces > 1000 {
                            return Err("OpenDocument space count exceeds the limit".into());
                        }
                        text.extend(std::iter::repeat_n(' ', spaces));
                    }
                    "tab" => text.push('\t'),
                    "line-break" => text.push('\n'),
                    _ => {}
                }
            }
            if text.len() as u64 > MAX_TEXT_BYTES {
                return Err("Extracted OpenDocument text exceeds 8 MiB".into());
            }
        }
        text.push('\n');
    }
    Ok(text)
}

fn pdf_text(ctx: &Context<'_>) -> Result<String, String> {
    let bytes = read_bytes(ctx.source, MAX_PDF_BYTES)?;
    if !bytes.starts_with(b"%PDF-") {
        return Err("Input is missing a PDF signature".into());
    }
    let document = Document::load_mem(&bytes).map_err(describe)?;
    if document.is_encrypted() {
        return Err("Encrypted PDF documents are unsupported".into());
    }
    let pages = document.get_pages();
    if pages.len() > 1000 {
        return Err("PDF exceeds 1,000 pages".into());
    }
    let mut text = String::new();
    for page in pages.keys() {
        ctx.check_cancelled()?;
        let mut output = pdf_extract::PlainTextOutput::new(&mut text);
        pdf_extract::output_doc_page(&document, &mut output, *page).map_err(describe)?;
        if text.len() as u64 > MAX_TEXT_BYTES {
            return Err("Extracted PDF text exceeds 8 MiB".into());
        }
        text.push('\n');
    }
    if text.trim().is_empty() {
        return Err("PDF has no readable text layer. Image-only pages need OCR.".into());
    }
    Ok(text)
}

fn rich_text(text: &str) -> String {
    let mut out = String::from(
        "{\\rtf1\\ansi\\ansicpg1252\\deff0\\uc1{\\fonttbl{\\f0\\fnil Arial;}}\\f0\\fs22\n",
    );
    for unit in text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .encode_utf16()
    {
        match unit {
            10 => out.push_str("\\par\n"),
            9 => out.push_str("\\tab "),
            92 => out.push_str("\\\\"),
            123 => out.push_str("\\{"),
            125 => out.push_str("\\}"),
            32..=126 => out.push(char::from(unit as u8)),
            _ => {
                let _ = write!(out, "\\u{}?", unit as i16);
            }
        }
    }
    out.push('}');
    out
}

fn make_pdf(text: &str, ctx: &Context<'_>) -> Result<(), String> {
    let normalized = text
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\t', "    ");
    if normalized.chars().count() > 100_000 {
        return Err("Text PDF creation is limited to 100,000 characters".into());
    }
    let face = ttf_parser::Face::parse(FONT, 0).map_err(describe)?;
    let mut glyphs = BTreeMap::new();
    let mut ids = Vec::new();
    let mut line = Vec::new();
    let mut lines = Vec::new();
    for (index, character) in normalized.chars().enumerate() {
        if index % 8192 == 0 {
            ctx.check_cancelled()?;
        }
        if character == '\n' {
            lines.push(std::mem::take(&mut line));
            continue;
        }
        if line.len() == 156 {
            lines.push(std::mem::take(&mut line));
        }
        let cid = if let Some(cid) = glyphs.get(&character) {
            *cid
        } else {
            let glyph = face.glyph_index(character).ok_or_else(|| {
                format!(
                    "PDF font does not contain U+{:04X} ({character})",
                    character as u32
                )
            })?;
            let cid = u16::try_from(ids.len() + 1).map_err(|_| "PDF character set is too large")?;
            ids.push((character, glyph.0));
            glyphs.insert(character, cid);
            cid
        };
        line.extend_from_slice(&cid.to_be_bytes());
    }
    lines.push(line);
    if lines.len() > 20_000 {
        return Err("Text PDF creation is limited to 20,000 lines".into());
    }
    let mut pdf = Document::with_version("1.5");
    let font_id = add_font(&mut pdf, &face, &ids)?;
    let pages_id = pdf.new_object_id();
    let resources = pdf.add_object(dictionary! { "Font" => dictionary! { "F1" => font_id } });
    let mut kids = Vec::new();
    for page in lines.chunks(53) {
        ctx.check_cancelled()?;
        let mut operations = vec![
            Operation::new("BT", vec![]),
            Operation::new("Tf", vec!["F1".into(), 11.into()]),
            Operation::new("Td", vec![40.into(), 795.into()]),
            Operation::new("TL", vec![14.into()]),
        ];
        for (index, line) in page.iter().enumerate() {
            if index != 0 {
                operations.push(Operation::new("T*", vec![]));
            }
            if !line.is_empty() {
                operations.push(Operation::new(
                    "Tj",
                    vec![Object::String(line.clone(), StringFormat::Hexadecimal)],
                ));
            }
        }
        operations.push(Operation::new("ET", vec![]));
        let stream = Content { operations }.encode().map_err(describe)?;
        let content_id = pdf.add_object(Stream::new(dictionary! {}, stream));
        let page_id = pdf.add_object(
            dictionary! { "Type" => "Page", "Parent" => pages_id, "Contents" => content_id },
        );
        kids.push(Object::Reference(page_id));
    }
    let count = kids.len() as i64;
    pdf.objects.insert(pages_id, dictionary! {
        "Type" => "Pages", "Count" => count, "Kids" => kids,
        "MediaBox" => vec![0.into(), 0.into(), 595.into(), 842.into()], "Resources" => resources,
    }.into());
    let root = pdf.add_object(dictionary! { "Type" => "Catalog", "Pages" => pages_id });
    pdf.trailer.set("Root", root);
    pdf.compress();
    ctx.check_cancelled()?;
    pdf.save(ctx.destination).map_err(describe)?;
    Ok(())
}

fn add_font(
    pdf: &mut Document,
    face: &ttf_parser::Face<'_>,
    gids: &[(char, u16)],
) -> Result<lopdf::ObjectId, String> {
    let embedded = pdf.add_object(Stream::new(
        dictionary! { "Length1" => FONT.len() as i64 },
        FONT.to_vec(),
    ));
    let units = i64::from(face.units_per_em());
    let scaled = |value: i16| i64::from(value) * 1000 / units;
    let bb = face.global_bounding_box();
    let font_box = vec![
        scaled(bb.x_min).into(),
        scaled(bb.y_min).into(),
        scaled(bb.x_max).into(),
        scaled(bb.y_max).into(),
    ];
    let descriptor = pdf.add_object(dictionary! {
        "Type" => "FontDescriptor", "FontName" => FONT_NAME, "Flags" => 33, "FontBBox" => font_box,
        "Ascent" => scaled(face.ascender()), "Descent" => scaled(face.descender()),
        "CapHeight" => scaled(face.capital_height().unwrap_or(face.ascender())),
        "ItalicAngle" => 0, "StemV" => 80, "FontFile2" => embedded,
    });
    let cid_map = std::iter::once(0u16)
        .chain(gids.iter().map(|(_, glyph)| *glyph))
        .flat_map(u16::to_be_bytes)
        .collect::<Vec<_>>();
    let cid_map_id = pdf.add_object(Stream::new(dictionary! {}, cid_map));
    let system = dictionary! { "Registry" => Object::string_literal("Adobe"), "Ordering" => Object::string_literal("Identity"), "Supplement" => 0 };
    let font = pdf.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "CIDFontType2", "BaseFont" => FONT_NAME,
        "CIDSystemInfo" => system, "FontDescriptor" => descriptor, "CIDToGIDMap" => cid_map_id, "DW" => 600,
    });
    let mut cmap = String::from(
        "/CIDInit /ProcSet findresource begin\n12 dict begin\nbegincmap\n/CIDSystemInfo << /Registry (Adobe) /Ordering (UCS) /Supplement 0 >> def\n/CMapName /ConverterLab def\n/CMapType 2 def\n1 begincodespacerange\n<0000> <FFFF>\nendcodespacerange\n",
    );
    for (block, characters) in gids.chunks(100).enumerate() {
        writeln!(cmap, "{} beginbfchar", characters.len()).map_err(describe)?;
        for (index, (character, _)) in characters.iter().enumerate() {
            write!(cmap, "<{:04X}> <", block * 100 + index + 1).map_err(describe)?;
            for unit in character.encode_utf16(&mut [0; 2]) {
                write!(cmap, "{unit:04X}").map_err(describe)?;
            }
            cmap.push_str(">\n");
        }
        cmap.push_str("endbfchar\n");
    }
    cmap.push_str("endcmap\nCMapName currentdict /CMap defineresource pop\nend\nend\n");
    let unicode = pdf.add_object(Stream::new(dictionary! {}, cmap.into_bytes()));
    Ok(pdf.add_object(dictionary! {
        "Type" => "Font", "Subtype" => "Type0", "BaseFont" => FONT_NAME, "Encoding" => "Identity-H",
        "DescendantFonts" => vec![Object::Reference(font)], "ToUnicode" => unicode,
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markdown_renders_and_escapes_html() {
        let result = markdown_html("# Başlık\n\n**güçlü**\n\n<script>ignored()</script>");
        assert!(result.contains("<h1>Başlık</h1>"));
        assert!(result.contains("<strong>güçlü</strong>"));
        assert!(result.contains("&lt;script&gt;"));
    }

    #[test]
    fn extracts_word_paragraphs() {
        let xml = format!(
            r#"<w:document xmlns:w="{}"><w:body><w:p><w:r><w:t>Gün</w:t><w:tab/><w:t>aydın</w:t></w:r></w:p><w:p><w:r><w:t>İstanbul</w:t></w:r></w:p></w:body></w:document>"#,
            WORD[0]
        );
        let document = roxmltree::Document::parse(&xml).unwrap();
        assert_eq!(
            word_body(document.root_element()).unwrap(),
            "Gün\taydın\nİstanbul\n"
        );
    }

    #[test]
    fn unicode_text_round_trips_through_pdf() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("içerik.txt");
        let pdf = temp.path().join("ara.pdf");
        let output = temp.path().join("sonuç.txt");
        let text = "İstanbul, çığ ve gökkuşağı.\nTürkçe dönüşüm!";
        std::fs::write(&source, text).unwrap();
        let options = serde_json::Map::new();
        let cancelled = std::sync::atomic::AtomicBool::new(false);
        let context = Context {
            source: &source,
            destination: &pdf,
            input: "txt",
            output: "pdf",
            options: &options,
            cancelled: &cancelled,
            report: &|_| {},
        };
        convert(&context).unwrap();
        let bytes = std::fs::read(&pdf).unwrap();
        let parsed = Document::load_mem(&bytes).unwrap();
        assert_eq!(parsed.get_pages().len(), 1);
        let parsed_text = parsed.extract_text(&[1]).unwrap();
        assert!(
            parsed_text.contains("çığ"),
            "Independent PDF extraction returned {parsed_text:?}"
        );
        convert(&Context {
            source: &pdf,
            destination: &output,
            input: "pdf",
            output: "txt",
            ..context
        })
        .unwrap();
        let extracted = std::fs::read_to_string(output).unwrap();
        assert!(
            extracted.contains("İstanbul, çığ ve gökkuşağı."),
            "{extracted}"
        );
        assert!(extracted.contains("Türkçe dönüşüm!"), "{extracted}");
    }

    #[test]
    fn extracts_epub_main_spine_in_the_declared_order() {
        let temp = tempfile::tempdir().unwrap();
        let source = temp.path().join("kitap.epub");
        let output = temp.path().join("kitap.txt");
        let mut writer = zip::ZipWriter::new(File::create(&source).unwrap());
        let files = [
            ("mimetype", "application/epub+zip".to_owned()),
            (
                "META-INF/container.xml",
                format!(
                    r#"<container xmlns="{EPUB_CONTAINER}" version="1.0"><rootfiles><rootfile full-path="EPUB/book.opf" media-type="application/oebps-package+xml"/></rootfiles></container>"#
                ),
            ),
            (
                "EPUB/book.opf",
                format!(
                    r#"<package xmlns="{EPUB_PACKAGE}" version="3.0"><manifest><item id="chapter2" href="two%20words.xhtml" media-type="application/xhtml+xml"/><item id="chapter1" href="first.xhtml" media-type="application/xhtml+xml"/></manifest><spine><itemref idref="chapter1"/><itemref idref="chapter2"/></spine></package>"#
                ),
            ),
            (
                "EPUB/two words.xhtml",
                "<html><body><p>İkinci bölüm</p></body></html>".to_owned(),
            ),
            (
                "EPUB/first.xhtml",
                "<html><body><h1>İlk bölüm</h1></body></html>".to_owned(),
            ),
        ];
        for (name, content) in files {
            writer
                .start_file(name, zip::write::SimpleFileOptions::default())
                .unwrap();
            writer.write_all(content.as_bytes()).unwrap();
        }
        writer.finish().unwrap();
        let context = Context {
            source: &source,
            destination: &output,
            input: "epub",
            output: "txt",
            options: &serde_json::Map::new(),
            cancelled: &std::sync::atomic::AtomicBool::new(false),
            report: &|_| {},
        };
        convert(&context).unwrap();
        let text = std::fs::read_to_string(output).unwrap();
        assert!(text.find("İlk bölüm").unwrap() < text.find("İkinci bölüm").unwrap());
    }
}
