//! The text of a document or text file someone dropped on the message box, for
//! the model to read with their request (`agent::documents_context`).
//!
//! Word (.docx), PowerPoint (.pptx) and OpenDocument (.odt, .ods, .odp) files
//! are zips of XML; PDFs go through `pdf-extract`. Anything else is read as text
//! when it looks like text (source code in any language, Markdown, CSV, JSON,
//! logs, …), whatever its extension.

use quick_xml::{events::Event, Reader};
use std::io::{Cursor, Read};
use zip::ZipArchive;

/// Larger files are refused without being read.
pub const MAX_BYTES: usize = 64 * 1024 * 1024;

/// At most this much of one XML part is read (a zip can claim any size).
const MAX_PART_BYTES: u64 = 256 * 1024 * 1024;

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    /// Not a document or a text file: a picture, a program, an old binary Office file…
    Unsupported,
    /// Bigger than `MAX_BYTES`.
    TooLarge,
    /// It opened but has no text (an empty document, a scanned PDF).
    Empty,
    /// It is a document but could not be read (damaged or password-protected).
    Unreadable,
}

/// The text of the file called `name`.
pub fn extract_text(name: &str, bytes: &[u8]) -> Result<String, Error> {
    if bytes.len() > MAX_BYTES {
        return Err(Error::TooLarge);
    }
    let ext = name
        .rsplit_once('.')
        .map(|(_, ext)| ext.to_ascii_lowercase())
        .unwrap_or_default();
    let text = match ext.as_str() {
        "docx" | "docm" | "dotx" | "dotm" => tidy(&part_text(bytes, "word/document.xml", &WORD)?),
        "pptx" | "pptm" | "potx" | "ppsx" => tidy(&slides(bytes)?),
        "odt" | "ods" | "odp" | "ott" | "ots" | "otp" => {
            tidy(&part_text(bytes, "content.xml", &ODF)?)
        }
        "pdf" => tidy(&pdf(bytes)?),
        _ => plain_text(bytes).ok_or(Error::Unsupported)?,
    };
    if text.trim().is_empty() {
        return Err(Error::Empty);
    }
    Ok(text)
}

// ---- text files

/// The file as text, or `None` when it looks like anything else.
fn plain_text(bytes: &[u8]) -> Option<String> {
    if let Some(rest) = bytes.strip_prefix(b"\xEF\xBB\xBF") {
        return Some(String::from_utf8_lossy(rest).into_owned());
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFF\xFE") {
        return Some(utf16(rest, u16::from_le_bytes));
    }
    if let Some(rest) = bytes.strip_prefix(b"\xFE\xFF") {
        return Some(utf16(rest, u16::from_be_bytes));
    }
    // Text has no NUL bytes and hardly any other control characters.
    let head = &bytes[..bytes.len().min(8192)];
    let control = head
        .iter()
        .filter(|&&b| b < 0x20 && !matches!(b, b'\t' | b'\n' | b'\r' | 0x0c | 0x1b))
        .count();
    if head.contains(&0) || control * 100 > head.len() {
        return None;
    }
    match std::str::from_utf8(bytes) {
        Ok(text) => Some(text.to_string()),
        // UTF-8 cut off in the middle of a character: keep the rest.
        Err(e) if e.error_len().is_none() && !bytes[..e.valid_up_to()].is_ascii() => {
            Some(String::from_utf8_lossy(bytes).into_owned())
        }
        // Not UTF-8: an older one-byte encoding (Latin-1, Windows-1252).
        Err(_) => Some(bytes.iter().map(|&b| b as char).collect()),
    }
}

fn utf16(bytes: &[u8], unit: fn([u8; 2]) -> u16) -> String {
    let units: Vec<u16> = bytes.chunks_exact(2).map(|c| unit([c[0], c[1]])).collect();
    String::from_utf16_lossy(&units)
}

// ---- PDF

fn pdf(bytes: &[u8]) -> Result<String, Error> {
    // pdf-extract panics on some unusual files; that is a file it cannot read, not a crash.
    std::panic::catch_unwind(|| pdf_extract::extract_text_from_mem(bytes))
        .map_err(|_| Error::Unreadable)?
        .map_err(|_| Error::Unreadable)
}

// ---- zips of XML

/// Which elements of a format's XML hold text and where its lines break.
struct Rules {
    /// Only text inside these elements is kept.
    text_in: &'static [&'static [u8]],
    /// Elements whose end is a line break (a space inside a table cell).
    paragraphs: &'static [&'static [u8]],
    /// A table cell (ends with a tab) and row (ends with a line break).
    cell: &'static [u8],
    row: &'static [u8],
    /// Empty elements that stand for a tab, a line break and spaces.
    tab: &'static [u8],
    line_break: &'static [u8],
    spaces: Option<&'static [u8]>,
    /// Elements left out with everything in them.
    skip: &'static [&'static [u8]],
}

const WORD: Rules = Rules {
    text_in: &[b"t"],
    paragraphs: &[b"p"],
    cell: b"tc",
    row: b"tr",
    tab: b"tab",
    line_break: b"br",
    spaces: None,
    skip: &[b"tabs"], // tab stops, not tabs
};

const SLIDE: Rules = Rules {
    text_in: &[b"t"],
    paragraphs: &[b"p"],
    cell: b"tc",
    row: b"tr",
    tab: b"tab",
    line_break: b"br",
    spaces: None,
    skip: &[b"tabLst", b"fld"], // tab stops; slide numbers and dates
};

const ODF: Rules = Rules {
    text_in: &[b"p", b"h"],
    paragraphs: &[b"p", b"h"],
    cell: b"table-cell",
    row: b"table-row",
    tab: b"tab",
    line_break: b"line-break",
    spaces: Some(b"s"),
    skip: &[b"tracked-changes", b"annotation"], // deleted text, comments
};

fn open(bytes: &[u8]) -> Result<ZipArchive<Cursor<&[u8]>>, Error> {
    ZipArchive::new(Cursor::new(bytes)).map_err(|_| Error::Unreadable)
}

/// One part of the zip as a string, `None` when there is no such part.
fn part(zip: &mut ZipArchive<Cursor<&[u8]>>, name: &str) -> Result<Option<String>, Error> {
    let Ok(file) = zip.by_name(name) else {
        return Ok(None);
    };
    let mut xml = String::new();
    file.take(MAX_PART_BYTES)
        .read_to_string(&mut xml)
        .map_err(|_| Error::Unreadable)?;
    Ok(Some(xml))
}

fn part_text(bytes: &[u8], name: &str, rules: &Rules) -> Result<String, Error> {
    let xml = part(&mut open(bytes)?, name)?.ok_or(Error::Unreadable)?;
    xml_text(&xml, rules)
}

/// The text of a PowerPoint file, slide by slide in the order they are shown,
/// each with its speaker notes.
fn slides(bytes: &[u8]) -> Result<String, Error> {
    let mut zip = open(bytes)?;
    let mut paths = slide_order(&mut zip)?;
    if paths.is_empty() {
        // No usable presentation.xml: go by the slides' file numbers.
        let mut numbered: Vec<(u32, String)> = zip
            .file_names()
            .filter_map(|n| {
                let number = n.strip_prefix("ppt/slides/slide")?.strip_suffix(".xml")?;
                Some((number.parse().ok()?, n.to_string()))
            })
            .collect();
        numbered.sort();
        paths = numbered.into_iter().map(|(_, n)| n).collect();
    }
    let mut out = String::new();
    for (i, path) in paths.iter().enumerate() {
        let Some(xml) = part(&mut zip, path)? else {
            continue;
        };
        out.push_str(&format!("\n\n--- Slide {} ---\n", i + 1));
        out.push_str(&xml_text(&xml, &SLIDE)?);
        let (dir, file) = path.rsplit_once('/').unwrap_or(("", path));
        let rels = part(&mut zip, &format!("{dir}/_rels/{file}.rels"))?.unwrap_or_default();
        let notes = relationships(&rels)
            .into_iter()
            .find(|(_, target)| target.contains("notesSlide"));
        if let Some((_, target)) = notes {
            if let Some(xml) = part(&mut zip, &resolve(dir, &target))? {
                let notes = xml_text(&xml, &SLIDE)?;
                if !notes.trim().is_empty() {
                    out.push_str(&format!("\nNotes:\n{notes}"));
                }
            }
        }
    }
    Ok(out)
}

/// The slides' parts in the order presentation.xml lists them.
fn slide_order(zip: &mut ZipArchive<Cursor<&[u8]>>) -> Result<Vec<String>, Error> {
    let (Some(presentation), Some(rels)) = (
        part(zip, "ppt/presentation.xml")?,
        part(zip, "ppt/_rels/presentation.xml.rels")?,
    ) else {
        return Ok(Vec::new());
    };
    let rels = relationships(&rels);
    let mut order = Vec::new();
    let mut reader = Reader::from_str(&presentation);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == b"sldId" => {
                let id = e
                    .attributes()
                    .flatten()
                    .find(|a| a.key.as_ref() == b"r:id")
                    .map(|a| value(&a));
                if let Some((_, target)) = rels.iter().find(|(rid, _)| Some(rid) == id.as_ref()) {
                    order.push(resolve("ppt", target));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    Ok(order)
}

/// An attribute's value as written. The ones read here are ids, paths and counts, which have
/// nothing to unescape (and the desktop build's quick-xml has no plain `unescape_value`).
fn value(attr: &quick_xml::events::attributes::Attribute) -> String {
    String::from_utf8_lossy(&attr.value).into_owned()
}

/// A `.rels` part's relationships: (Id, Target).
fn relationships(xml: &str) -> Vec<(String, String)> {
    let mut out = Vec::new();
    let mut reader = Reader::from_str(xml);
    loop {
        match reader.read_event() {
            Ok(Event::Start(e) | Event::Empty(e)) if e.local_name().as_ref() == b"Relationship" => {
                let attr = |name: &[u8]| {
                    e.attributes()
                        .flatten()
                        .find(|a| a.key.as_ref() == name)
                        .map(|a| value(&a))
                };
                if let (Some(id), Some(target)) = (attr(b"Id"), attr(b"Target")) {
                    out.push((id, target));
                }
            }
            Ok(Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// A relationship's target as a path in the zip: relative to `dir`, or from the root with a leading "/".
fn resolve(dir: &str, target: &str) -> String {
    if let Some(root) = target.strip_prefix('/') {
        return root.to_string();
    }
    let mut parts: Vec<&str> = dir.split('/').filter(|p| !p.is_empty()).collect();
    for piece in target.split('/') {
        match piece {
            ".." => {
                parts.pop();
            }
            "." | "" => {}
            _ => parts.push(piece),
        }
    }
    parts.join("/")
}

/// The text of one XML part, with line breaks and tabs where `rules` puts them.
fn xml_text(xml: &str, rules: &Rules) -> Result<String, Error> {
    let mut reader = Reader::from_str(xml);
    let mut out = String::new();
    // How deep we are in a text element, a table cell and a skipped element.
    let (mut text, mut cell, mut skip) = (0usize, 0usize, 0usize);
    loop {
        match reader.read_event().map_err(|_| Error::Unreadable)? {
            Event::Start(e) => {
                let name = e.local_name();
                let name = name.as_ref();
                if skip > 0 || rules.skip.contains(&name) {
                    skip += 1;
                    continue;
                }
                if rules.text_in.contains(&name) {
                    text += 1;
                }
                if name == rules.cell {
                    cell += 1;
                }
            }
            Event::End(e) => {
                let name = e.local_name();
                let name = name.as_ref();
                if skip > 0 {
                    skip -= 1;
                    continue;
                }
                if rules.text_in.contains(&name) {
                    text = text.saturating_sub(1);
                }
                if rules.paragraphs.contains(&name) {
                    out.push(if cell > 0 { ' ' } else { '\n' });
                } else if name == rules.cell {
                    cell = cell.saturating_sub(1);
                    // Not the space after the cell's last paragraph.
                    out.truncate(out.trim_end_matches(' ').len());
                    out.push('\t');
                } else if name == rules.row {
                    out.push('\n');
                }
            }
            Event::Empty(e) if skip == 0 => {
                let name = e.local_name();
                let name = name.as_ref();
                if name == rules.tab {
                    out.push('\t');
                } else if name == rules.line_break || rules.paragraphs.contains(&name) {
                    out.push('\n');
                } else if name == rules.cell {
                    out.push('\t');
                } else if rules.spaces == Some(name) {
                    let count = e
                        .attributes()
                        .flatten()
                        .find(|a| a.key.local_name().as_ref() == b"c")
                        .and_then(|a| value(&a).parse().ok())
                        .unwrap_or(1usize);
                    out.extend(std::iter::repeat(' ').take(count.min(100)));
                }
            }
            Event::Text(t) if skip == 0 && text > 0 => match t.unescape() {
                Ok(s) => out.push_str(&s),
                Err(_) => out.push_str(&String::from_utf8_lossy(&t)),
            },
            Event::CData(t) if skip == 0 && text > 0 => {
                out.push_str(&String::from_utf8_lossy(&t));
            }
            Event::Eof => break,
            _ => {}
        }
    }
    Ok(out)
}

/// Lines without trailing spaces or tabs, and at most one blank line in a row.
fn tidy(text: &str) -> String {
    let mut out = String::new();
    let mut blank = false;
    for line in text.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank = true;
            continue;
        }
        if !out.is_empty() {
            out.push_str(if blank { "\n\n" } else { "\n" });
        }
        blank = false;
        out.push_str(line);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip(parts: &[(&str, &str)]) -> Vec<u8> {
        let mut out = zip::ZipWriter::new(Cursor::new(Vec::new()));
        for (name, body) in parts {
            out.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            out.write_all(body.as_bytes()).unwrap();
        }
        out.finish().unwrap().into_inner()
    }

    #[test]
    fn word_paragraphs_tables_and_tabs() {
        let doc = zip(&[(
            "word/document.xml",
            r#"<w:document xmlns:w="w"><w:body>
              <w:p><w:pPr><w:tabs><w:tab w:val="left"/></w:tabs></w:pPr><w:r><w:t>Title</w:t></w:r></w:p>
              <w:p><w:r><w:t>A</w:t><w:tab/><w:t xml:space="preserve">B &amp; C</w:t></w:r><w:r><w:instrText>PAGE</w:instrText></w:r></w:p>
              <w:tbl><w:tr><w:tc><w:p><w:r><w:t>x</w:t></w:r></w:p><w:p><w:r><w:t>y</w:t></w:r></w:p></w:tc><w:tc><w:p><w:r><w:t>z</w:t></w:r></w:p></w:tc></w:tr></w:tbl>
            </w:body></w:document>"#,
        )]);
        assert_eq!(
            extract_text("a.DOCX", &doc).unwrap(),
            "Title\nA\tB & C\nx y\tz"
        );
    }

    #[test]
    fn slides_in_shown_order_with_notes() {
        let slide = |t: &str| {
            format!(
                r#"<p:sld xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>{t}</a:t></a:r></a:p><a:p><a:fld type="slidenum"><a:t>9</a:t></a:fld></a:p></p:sld>"#
            )
        };
        let (one, two) = (slide("First"), slide("Second"));
        let deck = zip(&[
            (
                "ppt/presentation.xml",
                r#"<p:presentation xmlns:p="p" xmlns:r="r"><p:sldIdLst><p:sldId id="1" r:id="rId9"/><p:sldId id="2" r:id="rId8"/></p:sldIdLst></p:presentation>"#,
            ),
            (
                "ppt/_rels/presentation.xml.rels",
                r#"<Relationships><Relationship Id="rId8" Target="slides/slide1.xml"/><Relationship Id="rId9" Target="slides/slide2.xml"/></Relationships>"#,
            ),
            ("ppt/slides/slide1.xml", &one),
            ("ppt/slides/slide2.xml", &two),
            (
                "ppt/slides/_rels/slide2.xml.rels",
                r#"<Relationships><Relationship Id="rId1" Target="../notesSlides/notesSlide1.xml"/></Relationships>"#,
            ),
            (
                "ppt/notesSlides/notesSlide1.xml",
                r#"<p:notes xmlns:p="p" xmlns:a="a"><a:p><a:r><a:t>Say hi</a:t></a:r></a:p></p:notes>"#,
            ),
        ]);
        assert_eq!(
            extract_text("deck.pptx", &deck).unwrap(),
            "--- Slide 1 ---\nSecond\n\nNotes:\nSay hi\n\n--- Slide 2 ---\nFirst"
        );
    }

    #[test]
    fn open_document_text() {
        let doc = zip(&[(
            "content.xml",
            r#"<office:document-content xmlns:office="o" xmlns:text="t"><office:body><office:text>
              <text:h>Heading</text:h><text:p>One<text:s text:c="3"/>two<text:tab/>three<text:line-break/>four</text:p>
              <text:tracked-changes><text:p>deleted</text:p></text:tracked-changes>
            </office:text></office:body></office:document-content>"#,
        )]);
        assert_eq!(
            extract_text("notes.odt", &doc).unwrap(),
            "Heading\nOne   two\tthree\nfour"
        );
    }

    #[test]
    fn text_and_code_files() {
        assert_eq!(
            extract_text("main.rs", b"fn main() {\n    println!(\"hi\");\n}\n").unwrap(),
            "fn main() {\n    println!(\"hi\");\n}\n"
        );
        assert_eq!(
            extract_text("README", "caf\u{e9}".as_bytes()).unwrap(),
            "caf\u{e9}"
        );
        assert_eq!(extract_text("bom.txt", b"\xEF\xBB\xBFhi").unwrap(), "hi");
        assert_eq!(extract_text("utf16.txt", b"\xFF\xFEh\0i\0").unwrap(), "hi");
        assert_eq!(extract_text("latin1.txt", b"caf\xE9").unwrap(), "caf\u{e9}");
        assert_eq!(extract_text("blank.md", b"  \n").unwrap_err(), Error::Empty);
        assert_eq!(
            extract_text("photo.png", b"\x89PNG\r\n\x1a\n\0\0\0\rIHDR").unwrap_err(),
            Error::Unsupported
        );
        assert_eq!(
            extract_text("old.doc", b"\xD0\xCF\x11\xE0\xA1\xB1\x1a\xE1\0\0").unwrap_err(),
            Error::Unsupported
        );
    }

    #[test]
    fn broken_documents() {
        assert_eq!(
            extract_text("x.docx", b"not a zip").unwrap_err(),
            Error::Unreadable
        );
        assert_eq!(
            extract_text("x.pdf", b"%PDF-1.4 nonsense").unwrap_err(),
            Error::Unreadable
        );
        assert_eq!(
            extract_text("x.odt", &zip(&[("other.xml", "<a/>")])).unwrap_err(),
            Error::Unreadable
        );
    }

    /// A one-page PDF with "Hello PDF" on it, its cross-reference offsets worked out.
    fn hello_pdf() -> Vec<u8> {
        let objects = [
            "<< /Type /Catalog /Pages 2 0 R >>",
            "<< /Type /Pages /Kids [3 0 R] /Count 1 >>",
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 300 200] /Contents 4 0 R /Resources << /Font << /F1 5 0 R >> >> >>",
            "<< /Length 40 >>\nstream\nBT /F1 18 Tf 20 100 Td (Hello PDF) Tj ET\nendstream",
            "<< /Type /Font /Subtype /Type1 /BaseFont /Helvetica >>",
        ];
        let mut pdf = b"%PDF-1.4\n".to_vec();
        let mut offsets = Vec::new();
        for (i, body) in objects.iter().enumerate() {
            offsets.push(pdf.len());
            pdf.extend(format!("{} 0 obj\n{body}\nendobj\n", i + 1).bytes());
        }
        let xref = pdf.len();
        pdf.extend(format!("xref\n0 {}\n0000000000 65535 f \n", objects.len() + 1).bytes());
        for offset in offsets {
            pdf.extend(format!("{offset:010} 00000 n \n").bytes());
        }
        pdf.extend(
            format!(
                "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref}\n%%EOF\n",
                objects.len() + 1
            )
            .bytes(),
        );
        pdf
    }

    #[test]
    fn pdf_text() {
        assert_eq!(
            extract_text("hello.pdf", &hello_pdf()).unwrap(),
            "Hello PDF"
        );
    }
}
