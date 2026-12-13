//! Pictures embedded in a published page. An app that shows stored pictures reads them
//! by id at run time (`tinker.files.read`), and on the web there is no library to read
//! from. So the Publish dialog lets the person choose pictures; they are checked, cleaned
//! of metadata (a photo can carry where it was taken) and written into the page as one
//! JSON block of data. The tinker.click site cuts the block out and answers the app's
//! `tinker.files.list / info / read` calls from it. See `service/pages_service.py` there.
//!
//! A server that keeps pictures apart from the pages (its `site_files`) takes each picture
//! once, named by the SHA-256 of its bytes (`Kept`), and the block then lists them by that
//! name (`PageList`, `list`): stored pictures, and the ones the app showed from shared
//! folders and from the web. The site serves them from the server.

use base64::Engine;
use serde::Serialize;
use sha2::{Digest, Sha256};

/// A size as `1.5 MB` (`2 MB`, not `2.0 MB`).
fn megabytes(bytes: u64) -> String {
    let text = format!("{:.1}", bytes as f64 / (1024.0 * 1024.0));
    format!("{} MB", text.strip_suffix(".0").unwrap_or(&text))
}

/// A page name from an app's title: lower-case letters and digits, words joined by `-`, at most 60.
pub fn slugify(title: &str) -> String {
    let mut out = String::new();
    for c in title.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
    }
    let out: String = out.trim_matches('-').chars().take(60).collect();
    let out = out.trim_end_matches('-').to_string();
    if out.is_empty() {
        "my-app".into()
    } else {
        out
    }
}

/// The title a page is published with: the one typed, else the app's own.
pub fn page_title(typed: Option<&str>, app_title: &str) -> String {
    match typed.map(str::trim) {
        Some(t) if !t.is_empty() => t.to_string(),
        _ => app_title.to_string(),
    }
}

/// Where the library remembers which app a page was published from.
pub fn page_key(slug: &str) -> String {
    format!("published:{}", slug.trim().to_lowercase())
}

/// Largest picture, before it is encoded.
pub const MAX_FILE: usize = 3 * 1024 * 1024;
/// Most picture data in one page, before it is encoded.
pub const MAX_TOTAL: usize = 5 * 1024 * 1024;
pub const MAX_FILES: usize = 40;
/// The server's limit for a whole page (`MAX_HTML` in the server's `auth/site.rs`).
pub const MAX_PAGE: usize = 8 * 1024 * 1024;

/// The block the site looks for: it is the same text there.
const MARKER: &str = r#"<script type="application/json" id="tinker-files">"#;

/// The picture types a page may carry, by what their bytes are (not by what they are named).
pub fn picture_mime(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        Some("image/gif")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

/// Is a stored file of a type the dialog can offer (by its recorded type)?
pub fn offered(mime: &str) -> bool {
    matches!(
        mime,
        "image/png" | "image/jpeg" | "image/gif" | "image/webp"
    )
}

/// The picture without its metadata (EXIF, XMP, text chunks, comments), the picture itself
/// unchanged. `Err` for a damaged file.
pub fn clean(bytes: &[u8]) -> Result<Vec<u8>, String> {
    let damaged = || "the picture is damaged".to_string();
    match picture_mime(bytes) {
        Some("image/jpeg") => strip_jpeg(bytes).ok_or_else(damaged),
        Some("image/png") => strip_png(bytes).ok_or_else(damaged),
        Some("image/gif") => strip_gif(bytes).ok_or_else(damaged),
        Some("image/webp") => strip_webp(bytes).ok_or_else(damaged),
        _ => Err("it is not a PNG, JPEG, GIF or WebP picture".into()),
    }
}

/// Drops the segments that hold metadata (EXIF and XMP in APP1, the other application
/// segments but JFIF, ICC colour and Adobe's, and comments); everything the picture needs stays.
fn strip_jpeg(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = vec![0xFF, 0xD8];
    let mut i = 2;
    loop {
        if i + 4 > b.len() || b[i] != 0xFF {
            return None; // no scan before the end
        }
        let marker = b[i + 1];
        if marker == 0xFF {
            i += 1; // padding
            continue;
        }
        if marker == 0xDA {
            out.extend_from_slice(&b[i..]); // the scan, and the rest as it is
            return Some(out);
        }
        let len = u16::from_be_bytes([b[i + 2], b[i + 3]]) as usize;
        let end = i + 2 + len;
        if len < 2 || end > b.len() {
            return None;
        }
        let metadata = matches!(marker, 0xE1 | 0xE3..=0xED | 0xEF | 0xFE);
        if !metadata {
            out.extend_from_slice(&b[i..end]);
        }
        i = end;
    }
}

/// Drops the text, EXIF and time chunks.
fn strip_png(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b[..8].to_vec();
    let mut i = 8;
    while i + 12 <= b.len() {
        let len = u32::from_be_bytes(b[i..i + 4].try_into().ok()?) as usize;
        let end = i.checked_add(12)?.checked_add(len)?;
        if end > b.len() {
            return None;
        }
        let kind = &b[i + 4..i + 8];
        if !matches!(kind, b"tEXt" | b"zTXt" | b"iTXt" | b"eXIf" | b"tIME") {
            out.extend_from_slice(&b[i..end]);
        }
        i = end;
        if kind == b"IEND" {
            return Some(out);
        }
    }
    None
}

/// Drops comment extensions and application extensions other than the looping ones.
fn strip_gif(b: &[u8]) -> Option<Vec<u8>> {
    if b.len() < 13 {
        return None;
    }
    let mut i = 13;
    if b[10] & 0x80 != 0 {
        i += 3 * (1 << ((b[10] & 7) + 1));
    }
    let mut out = b[..i.min(b.len())].to_vec();
    // The data sub-blocks that start at `at`: where they end.
    let blocks_end = |mut at: usize| -> Option<usize> {
        loop {
            let n = *b.get(at)? as usize;
            at += 1 + n;
            if n == 0 {
                return Some(at);
            }
        }
    };
    loop {
        match *b.get(i)? {
            0x3B => {
                out.push(0x3B);
                return Some(out);
            }
            0x21 => {
                let label = *b.get(i + 1)?;
                let end = blocks_end(i + 2)?;
                let looping = label == 0xFF
                    && b.get(i + 3..i + 14)
                        .is_some_and(|n| n == b"NETSCAPE2.0" || n == b"ANIMEXTS1.0");
                if label != 0xFE && (label != 0xFF || looping) {
                    out.extend_from_slice(b.get(i..end)?);
                }
                i = end;
            }
            0x2C => {
                let flags = *b.get(i + 9)?;
                let mut at = i + 10;
                if flags & 0x80 != 0 {
                    at += 3 * (1 << ((flags & 7) + 1));
                }
                let end = blocks_end(at + 1)?; // the code size byte, then the data
                out.extend_from_slice(b.get(i..end)?);
                i = end;
            }
            _ => return None,
        }
    }
}

/// Drops the EXIF and XMP chunks and clears their flags.
fn strip_webp(b: &[u8]) -> Option<Vec<u8>> {
    let mut out = b[..12].to_vec();
    let mut i = 12;
    while i + 8 <= b.len() {
        let len = u32::from_le_bytes(b[i + 4..i + 8].try_into().ok()?) as usize;
        let end = (i + 8).checked_add(len)?.checked_add(len & 1)?;
        if end > b.len() {
            return None;
        }
        let kind = &b[i..i + 4];
        if kind == b"VP8X" && len >= 1 {
            let mut chunk = b[i..end].to_vec();
            chunk[8] &= !0x0C; // the EXIF and XMP flags
            out.extend_from_slice(&chunk);
        } else if kind != b"EXIF" && kind != b"XMP " {
            out.extend_from_slice(&b[i..end]);
        }
        i = end;
    }
    let size = (out.len() - 8) as u32;
    out[4..8].copy_from_slice(&size.to_le_bytes());
    Some(out)
}

/// A picture as a data URL, to look at; `Err` for what a page could not carry.
pub fn preview(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_FILE {
        return Err("The picture is too large to publish.".into());
    }
    let mime = picture_mime(bytes).ok_or("It is not a PNG, JPEG, GIF or WebP picture.")?;
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// One picture of a page.
#[derive(Serialize)]
pub struct Picture {
    pub id: i64,
    pub name: String,
    pub mime: &'static str,
    pub size: usize,
    pub created_at: i64,
    /// base64
    pub data: String,
}

impl Picture {
    /// A stored picture, checked and cleaned: what it is is decided by its bytes.
    pub fn new(id: i64, name: &str, created_at: i64, bytes: &[u8]) -> Result<Picture, String> {
        let fail = |why: String| format!("“{name}”: {why}.");
        if bytes.len() > MAX_FILE {
            return Err(fail(format!(
                "too large to publish ({}; the limit is {})",
                megabytes(bytes.len() as u64),
                megabytes(MAX_FILE as u64)
            )));
        }
        let mime = picture_mime(bytes)
            .ok_or_else(|| fail("it is not a PNG, JPEG, GIF or WebP picture".into()))?;
        let bytes = clean(bytes).map_err(fail)?;
        Ok(Picture {
            id,
            name: name.to_string(),
            mime,
            size: bytes.len(),
            created_at,
            data: base64::engine::general_purpose::STANDARD.encode(&bytes),
        })
    }
}

/// The app with the pictures written into it (after the app, as its last block).
pub fn embed(html: &str, pictures: &[Picture]) -> Result<String, String> {
    if pictures.is_empty() {
        return Ok(html.to_string());
    }
    if pictures.len() > MAX_FILES {
        return Err(format!("A page can carry up to {MAX_FILES} pictures."));
    }
    let total: usize = pictures.iter().map(|p| p.size).sum();
    if total > MAX_TOTAL {
        return Err(format!(
            "The pictures are too large together ({}; the limit is {}).",
            megabytes(total as u64),
            megabytes(MAX_TOTAL as u64)
        ));
    }
    with_block(html, &serde_json::json!({ "files": pictures }))
}

/// The app with `block` written after it as the pictures' block, within the page's limit.
fn with_block(html: &str, block: &serde_json::Value) -> Result<String, String> {
    // `<` `>` `&` escaped, so nothing in a name can end the block.
    let json = block
        .to_string()
        .replace('<', "\\u003c")
        .replace('>', "\\u003e")
        .replace('&', "\\u0026");
    let page = format!("{html}\n{MARKER}{json}</script>\n");
    if page.len() > MAX_PAGE {
        return Err(format!(
            "The page would be too large ({}; the limit is {}). Choose fewer or smaller pictures.",
            megabytes(page.len() as u64),
            megabytes(MAX_PAGE as u64)
        ));
    }
    Ok(page)
}

/// The server's limits for pictures kept apart from the page (`site_files` there).
pub const KEPT_MAX_FILE: usize = 10 * 1024 * 1024;
pub const KEPT_MAX_TOTAL: usize = 50 * 1024 * 1024;
pub const KEPT_MAX_FILES: usize = 200;

/// A picture as the server keeps it: checked, cleaned of metadata, named by the SHA-256
/// of the cleaned bytes.
#[derive(Clone, Debug)]
pub struct Kept {
    pub sha256: String,
    pub mime: &'static str,
    pub bytes: Vec<u8>,
}

impl Kept {
    /// A picture for the server; `name` says which in an error.
    pub fn new(name: &str, bytes: &[u8]) -> Result<Kept, String> {
        let fail = |why: String| format!("“{name}”: {why}.");
        if bytes.len() > KEPT_MAX_FILE {
            return Err(fail(format!(
                "too large to publish ({}; the limit is {})",
                megabytes(bytes.len() as u64),
                megabytes(KEPT_MAX_FILE as u64)
            )));
        }
        let mime = picture_mime(bytes)
            .ok_or_else(|| fail("it is not a PNG, JPEG, GIF or WebP picture".into()))?;
        let bytes = clean(bytes).map_err(fail)?;
        let sha256 = Sha256::digest(&bytes)
            .iter()
            .map(|b| format!("{b:02x}"))
            .collect();
        Ok(Kept {
            sha256,
            mime,
            bytes,
        })
    }
}

/// A stored picture in the page's list.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ListedFile {
    pub id: i64,
    pub name: String,
    pub mime: String,
    pub size: usize,
    pub created_at: i64,
    pub sha256: String,
}

/// A picture the app showed from a shared folder: the folder's name and the path in it.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ListedFolder {
    pub folder: String,
    pub path: String,
    pub mime: String,
    pub size: usize,
    pub modified: i64,
    pub sha256: String,
}

/// A picture the app showed from the web, by the address it asked for.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct ListedWeb {
    pub url: String,
    pub mime: String,
    pub size: usize,
    pub sha256: String,
}

/// The pictures of a page the server keeps, as the page lists them.
#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct PageList {
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<ListedFile>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub folders: Vec<ListedFolder>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub fetched: Vec<ListedWeb>,
}

impl PageList {
    pub fn is_empty(&self) -> bool {
        self.files.is_empty() && self.folders.is_empty() && self.fetched.is_empty()
    }

    /// Every picture once, by SHA-256, with its size, in the order listed.
    pub fn pictures(&self) -> Vec<(String, usize)> {
        let all = self
            .files
            .iter()
            .map(|f| (&f.sha256, f.size))
            .chain(self.folders.iter().map(|f| (&f.sha256, f.size)))
            .chain(self.fetched.iter().map(|f| (&f.sha256, f.size)));
        let mut seen: Vec<(String, usize)> = Vec::new();
        for (sha, size) in all {
            if !seen.iter().any(|(s, _)| s == sha) {
                seen.push((sha.clone(), size));
            }
        }
        seen
    }
}

/// The app with its list of pictures written after it (`list` empty: the app as it is),
/// within the server's limits for one page.
pub fn list(html: &str, pictures: &PageList) -> Result<String, String> {
    if pictures.is_empty() {
        return Ok(html.to_string());
    }
    let all = pictures.pictures();
    if all.len() > KEPT_MAX_FILES {
        return Err(format!("A page can show up to {KEPT_MAX_FILES} pictures."));
    }
    let total: usize = all.iter().map(|(_, size)| size).sum();
    if total > KEPT_MAX_TOTAL {
        return Err(format!(
            "The pictures are too large together ({}; the limit is {}).",
            megabytes(total as u64),
            megabytes(KEPT_MAX_TOTAL as u64)
        ));
    }
    let block = serde_json::to_value(pictures).map_err(|e| e.to_string())?;
    with_block(html, &block)
}

/// Words that mark a number as a stored file's id when it is assigned to a name
/// containing one: `const FILE_ID = 47`, `photoId: 47`, `{ "imageId": 47 }`.
const ID_NAMES: [&str; 6] = ["file", "photo", "image", "img", "pic", "asset"];

/// The stored files an app names in its code: the argument of `files.read(47)`,
/// `files.url(47)`, `files.info(47)`, `files.open(47)`, and a number held in a value named like a file
/// (see `ID_NAMES`), which is how apps usually keep it. Ids in the order they appear.
pub fn referenced_ids(html: &str) -> Vec<i64> {
    let mut hits: Vec<(usize, i64)> = Vec::new();
    for call in ["files.read(", "files.url(", "files.info(", "files.open("] {
        let mut from = 0;
        while let Some(i) = html[from..].find(call) {
            let start = from + i + call.len();
            let after = &html[start..];
            let digits: String = after
                .trim_start()
                .chars()
                .take_while(char::is_ascii_digit)
                .collect();
            if let Ok(id) = digits.parse() {
                hits.push((start, id));
            }
            from = start;
        }
    }
    let b = html.as_bytes();
    let word = |c: u8| c.is_ascii_alphanumeric() || c == b'_' || c == b'$';
    let mut i = 0;
    while i < b.len() {
        if !b[i].is_ascii_digit() {
            i += 1;
            continue;
        }
        let start = i;
        while i < b.len() && b[i].is_ascii_digit() {
            i += 1;
        }
        // A whole integer: not `4.5`, `12px`, `x2` or a longer word.
        let before = start.checked_sub(1).map(|k| b[k]);
        let next = b.get(i).copied();
        if before.is_some_and(|c| word(c) || c == b'.')
            || next.is_some_and(|c| word(c) || c == b'.')
        {
            continue;
        }
        // After a `:` or `=` (and the spaces around), a name that says it is a file.
        let mut k = start;
        while k > 0 && b[k - 1].is_ascii_whitespace() {
            k -= 1;
        }
        let mut assigned = false;
        while k > 0 && matches!(b[k - 1], b'=' | b':') {
            assigned = true;
            k -= 1;
        }
        if !assigned || (k < start && b.get(k) == Some(&b'=') && b.get(k + 1) == Some(&b'>')) {
            continue;
        }
        while k > 0 && (b[k - 1].is_ascii_whitespace() || b[k - 1] == b'"' || b[k - 1] == b'\'') {
            k -= 1;
        }
        let end = k;
        while k > 0 && word(b[k - 1]) {
            k -= 1;
        }
        let name = html[k..end].to_ascii_lowercase();
        if ID_NAMES.iter().any(|w| name.contains(w)) {
            if let Ok(id) = html[start..i].parse() {
                hits.push((start, id));
            }
        }
    }
    hits.sort();
    let mut ids = Vec::new();
    for (_, id) in hits {
        if !ids.contains(&id) {
            ids.push(id);
        }
    }
    ids
}

/// Does the app's code name a stored file by its name, as a string of its own
/// (`'island-bandits.jpg'`, `"logo.png"`, or the end of a path like `'/pics/logo.png'`)?
/// An app that finds its picture with `files.list` and picks it by name names no id.
/// A name without an extension is too likely to be an ordinary word to count.
pub fn names_file(html: &str, name: &str) -> bool {
    if name.len() < 3 || !name.contains('.') || name.starts_with('.') {
        return false;
    }
    let quote = |c: u8| matches!(c, b'"' | b'\'' | b'`');
    let b = html.as_bytes();
    let mut from = 0;
    while let Some(i) = html[from..].find(name) {
        let start = from + i;
        let end = start + name.len();
        let before = start.checked_sub(1).map(|k| b[k]);
        if before.is_some_and(|c| quote(c) || c == b'/') && b.get(end).copied().is_some_and(quote) {
            return true;
        }
        from = start + 1;
    }
    false
}

/// Does the app read stored files at all (whether or not its code names them)?
pub fn reads_files(html: &str) -> bool {
    ["files.read(", "files.url(", "files.list(", "files.info("]
        .iter()
        .any(|c| html.contains(c))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn slugs_come_from_titles() {
        assert_eq!(slugify("Game of Pong!"), "game-of-pong");
        assert_eq!(slugify("  --Tic  Tac Toe--  "), "tic-tac-toe");
        assert_eq!(slugify("Ünïcode ✓"), "n-code");
        assert_eq!(slugify("???"), "my-app");
        assert_eq!(slugify(&"a".repeat(80)).len(), 60);
    }

    #[test]
    fn a_typed_title_wins_over_the_apps() {
        assert_eq!(page_title(Some("  My Pong  "), "Pong"), "My Pong");
        assert_eq!(page_title(Some("   "), "Pong"), "Pong");
        assert_eq!(page_title(None, "Pong"), "Pong");
    }

    const PNG_HEAD: &[u8] = b"\x89PNG\r\n\x1a\n";

    fn png_chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
        let mut c = (data.len() as u32).to_be_bytes().to_vec();
        c.extend_from_slice(kind);
        c.extend_from_slice(data);
        c.extend_from_slice(&[0, 0, 0, 0]); // the checksum is not checked here
        c
    }

    fn png(with_metadata: bool) -> Vec<u8> {
        let mut p = PNG_HEAD.to_vec();
        p.extend(png_chunk(b"IHDR", &[0; 13]));
        if with_metadata {
            p.extend(png_chunk(b"tEXt", b"Location\0Lisbon"));
            p.extend(png_chunk(b"eXIf", b"GPS"));
        }
        p.extend(png_chunk(b"IDAT", b"pixels"));
        p.extend(png_chunk(b"IEND", b""));
        p
    }

    #[test]
    fn types_come_from_the_bytes() {
        assert_eq!(picture_mime(&png(false)), Some("image/png"));
        assert_eq!(picture_mime(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(picture_mime(b"GIF89a.."), Some("image/gif"));
        assert_eq!(picture_mime(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_mime(b"<svg onload=alert(1)>"), None);
        assert_eq!(picture_mime(b"<!doctype html><script>"), None);
        assert!(Picture::new(1, "evil.png", 0, b"<html><script>alert(1)</script>").is_err());
    }

    #[test]
    fn a_png_loses_its_text_and_exif() {
        let cleaned = clean(&png(true)).unwrap();
        assert_eq!(cleaned, png(false));
        assert_eq!(
            clean(&cleaned).unwrap(),
            cleaned,
            "cleaning twice changes nothing"
        );
        assert!(!cleaned.windows(3).any(|w| w == b"GPS"));
        assert!(clean(&png(true)[..30]).is_err(), "cut short");
    }

    #[test]
    fn a_jpeg_loses_exif_and_comments_but_keeps_what_draws_it() {
        let seg = |marker: u8, data: &[u8]| {
            let mut s = vec![0xFF, marker];
            s.extend_from_slice(&((data.len() + 2) as u16).to_be_bytes());
            s.extend_from_slice(data);
            s
        };
        let mut j = vec![0xFF, 0xD8];
        j.extend(seg(0xE0, b"JFIF\0"));
        j.extend(seg(0xE1, b"Exif\0\0GPS-here"));
        j.extend(seg(0xE2, b"ICC_PROFILE\0"));
        j.extend(seg(0xED, b"Photoshop 3.0"));
        j.extend(seg(0xFE, b"a comment"));
        j.extend(seg(0xDB, b"tables"));
        j.extend(seg(0xDA, b"\x01scan"));
        j.extend_from_slice(b"entropy-coded data\xFF\xD9");
        let cleaned = clean(&j).unwrap();
        assert_eq!(
            clean(&cleaned).unwrap(),
            cleaned,
            "cleaning twice changes nothing (the server relies on it)"
        );
        let text = String::from_utf8_lossy(&cleaned).into_owned();
        for gone in ["Exif", "GPS", "Photoshop", "a comment"] {
            assert!(!text.contains(gone), "{gone} should be gone");
        }
        for kept in ["JFIF", "ICC_PROFILE", "tables", "entropy-coded data"] {
            assert!(text.contains(kept), "{kept} should stay");
        }
        assert!(cleaned.ends_with(&[0xFF, 0xD9]));
        assert!(clean(&j[..20]).is_err(), "no scan");
    }

    #[test]
    fn a_gif_loses_comments_and_keeps_looping() {
        let mut g = b"GIF89a".to_vec();
        g.extend_from_slice(&[1, 0, 1, 0, 0, 0, 0]); // 1x1, no colour table
        g.extend_from_slice(&[0x21, 0xFE, 4]);
        g.extend_from_slice(b"hide");
        g.push(0);
        g.extend_from_slice(&[0x21, 0xFF, 11]);
        g.extend_from_slice(b"NETSCAPE2.0");
        g.extend_from_slice(&[3, 1, 0, 0, 0]);
        g.extend_from_slice(&[0x21, 0xFF, 11]);
        g.extend_from_slice(b"XMP DataXMP");
        g.extend_from_slice(&[4, b'g', b'p', b's', b'!', 0]);
        g.extend_from_slice(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 0x01, 0, 0x3B]);
        let cleaned = clean(&g).unwrap();
        assert_eq!(
            clean(&cleaned).unwrap(),
            cleaned,
            "cleaning twice changes nothing (the server relies on it)"
        );
        let text = String::from_utf8_lossy(&cleaned).into_owned();
        assert!(!text.contains("hide") && !text.contains("XMP Data") && !text.contains("gps!"));
        assert!(text.contains("NETSCAPE2.0"));
        assert!(cleaned.ends_with(&[0x2C, 0, 0, 0, 0, 1, 0, 1, 0, 0, 2, 2, 0x44, 0x01, 0, 0x3B]));
    }

    #[test]
    fn a_webp_loses_exif_and_xmp_and_their_flags() {
        let chunk = |kind: &[u8; 4], data: &[u8]| {
            let mut c = kind.to_vec();
            c.extend_from_slice(&(data.len() as u32).to_le_bytes());
            c.extend_from_slice(data);
            if data.len() % 2 == 1 {
                c.push(0);
            }
            c
        };
        let mut body = b"WEBP".to_vec();
        body.extend(chunk(b"VP8X", &[0x2C, 0, 0, 0, 0, 0, 0, 0, 0, 0]));
        body.extend(chunk(b"VP8 ", b"pixel"));
        body.extend(chunk(b"EXIF", b"GPS-here"));
        body.extend(chunk(b"XMP ", b"<x:xmpmeta/>"));
        let mut w = b"RIFF".to_vec();
        w.extend_from_slice(&(body.len() as u32).to_le_bytes());
        w.extend(body);
        let cleaned = clean(&w).unwrap();
        assert_eq!(
            clean(&cleaned).unwrap(),
            cleaned,
            "cleaning twice changes nothing (the server relies on it)"
        );
        let text = String::from_utf8_lossy(&cleaned).into_owned();
        assert!(!text.contains("GPS") && !text.contains("xmpmeta") && text.contains("pixel"));
        assert_eq!(
            cleaned[20], 0x20,
            "only the ICC flag is left (0x2C minus EXIF and XMP)"
        );
        assert_eq!(
            u32::from_le_bytes(cleaned[4..8].try_into().unwrap()) as usize,
            cleaned.len() - 8
        );
    }

    #[test]
    fn pictures_are_embedded_safely_and_within_limits() {
        let p = Picture::new(
            7,
            "cat</script><script>alert(1)</script>&.png",
            5,
            &png(true),
        )
        .unwrap();
        assert_eq!((p.mime, p.id), ("image/png", 7));
        let page = embed("<p>app</p>", &[p]).unwrap();
        assert!(page.starts_with("<p>app</p>") && page.contains(MARKER));
        let block = &page[page.find(MARKER).unwrap()..];
        assert_eq!(
            block.matches("</script>").count(),
            1,
            "only the block's own end"
        );
        assert!(block.contains("\\u003c/script\\u003e") && block.contains("\\u0026"));
        assert_eq!(embed("<p>app</p>", &[]).unwrap(), "<p>app</p>");

        let big = Picture {
            id: 1,
            name: "b".into(),
            mime: "image/png",
            size: MAX_TOTAL,
            created_at: 0,
            data: String::new(),
        };
        let more = Picture {
            id: 2,
            name: "c".into(),
            mime: "image/png",
            size: 1,
            created_at: 0,
            data: String::new(),
        };
        assert!(embed("x", &[big, more]).is_err(), "too much together");
        let mut huge = png(false);
        huge.resize(MAX_FILE + 1, 0);
        assert!(Picture::new(1, "huge.png", 0, &huge).is_err());
    }

    #[test]
    fn a_preview_is_a_data_url_of_a_picture_only() {
        let url = preview(&png(false)).unwrap();
        assert!(url.starts_with("data:image/png;base64,"));
        assert!(preview(b"<html>").is_err());
    }

    #[test]
    fn ids_named_in_the_code_are_found() {
        let html = "tinker.files.read( 12, {encoding:'base64'}); tinker.files.info(7); files.read(id); files.read(12)";
        assert_eq!(referenced_ids(html), [12, 7]);
        // The picture-of-the-day postcard: `<img>` or a background from `files.url`.
        let html = "el.style.backgroundImage = 'url(\"' + await tinker.files.url(156) + '\")'";
        assert_eq!(referenced_ids(html), [156]);
        assert!(referenced_ids("nothing here").is_empty());
    }

    #[test]
    fn an_id_kept_in_a_constant_is_found_too() {
        // The Faial postcard: `FILE_ID=47`, then `tinker.files.read(FILE_ID, ...)`.
        let html = "const $=s=>document.querySelector(s), FILE_ID=47; let x=1; tinker.files.read(FILE_ID,{encoding:'base64'})";
        assert_eq!(referenced_ids(html), [47]);
        let html = r#"const cfg = { photoId: 12, "imageId" : 9, logo_pic = 3 }; const PHOTO = 5;"#;
        assert_eq!(referenced_ids(html), [12, 9, 3, 5]);
    }

    #[test]
    fn ordinary_numbers_are_not_mistaken_for_ids() {
        let html = "width: 47px; opacity: 0.5; id: 5; count = 47; const size = 12; filesize: 3.5; \
                    const fileCount = 12px; items.map(file => 9); x = file2; pic: 7 + 1";
        // `pic: 7` is a number held in a name that says "pic", so it counts; the rest do not.
        assert_eq!(referenced_ids(html), [7]);
    }

    #[test]
    fn a_file_named_in_the_code_is_found() {
        // The band calendar: it lists the files and picks the logo by its name.
        let html = "var f=null;for(var i=0;i<arr.length;i++){if(arr[i].name==='island-bandits.jpg'){f=arr[i]}}";
        assert!(names_file(html, "island-bandits.jpg"));
        assert!(names_file("src: \"/pics/logo.png\"", "logo.png"));
        assert!(!names_file(html, "bandits.jpg"), "a part of another name");
        assert!(
            !names_file("the logo.png is nice", "logo.png"),
            "not a string of its own"
        );
        assert!(!names_file("'logo'", "logo"), "no extension");
    }

    #[test]
    fn reading_files_is_noticed() {
        assert!(reads_files("await tinker.files.list({mime:'image/'})"));
        assert!(reads_files("img.src = await tinker.files.url(id)"));
        assert!(!reads_files("tinker.storage.get('x')"));
    }

    #[test]
    fn a_kept_picture_is_cleaned_and_named_by_its_hash() {
        let k = Kept::new("a.png", &png(true)).unwrap();
        assert_eq!((k.mime, k.bytes.clone()), ("image/png", png(false)));
        assert_eq!(k.sha256.len(), 64);
        assert_eq!(
            k.sha256,
            Kept::new("b.png", &png(false)).unwrap().sha256,
            "the hash of what is kept"
        );
        assert!(Kept::new("x.svg", b"<svg/>").unwrap_err().contains("x.svg"));
        let big = vec![0u8; KEPT_MAX_FILE + 1];
        assert!(Kept::new("big.png", &big)
            .unwrap_err()
            .contains("too large"));
    }

    fn listed(sha: &str, size: usize) -> ListedFile {
        ListedFile {
            id: 1,
            name: "a</script>.png".into(),
            mime: "image/png".into(),
            size,
            created_at: 1,
            sha256: sha.into(),
        }
    }

    #[test]
    fn a_page_lists_its_kept_pictures_once_and_safely() {
        assert_eq!(list("<p>x</p>", &PageList::default()).unwrap(), "<p>x</p>");
        let pics = PageList {
            files: vec![listed("aa", 10)],
            folders: vec![ListedFolder {
                folder: "pictures".into(),
                path: "2024/a.jpg".into(),
                mime: "image/jpeg".into(),
                size: 10,
                modified: 3,
                sha256: "aa".into(),
            }],
            fetched: vec![ListedWeb {
                url: "https://example.com/b.png?x=1&y=2".into(),
                mime: "image/png".into(),
                size: 5,
                sha256: "bb".into(),
            }],
        };
        assert_eq!(
            pics.pictures(),
            vec![("aa".to_string(), 10), ("bb".to_string(), 5)]
        );
        let page = list("<p>x</p>", &pics).unwrap();
        let block = page.split(MARKER).nth(1).unwrap();
        assert!(!block
            .trim_end()
            .trim_end_matches("</script>")
            .contains("</script>"));
        assert!(block.contains("\\u0026y=2") && !block.contains("\"data\""));
        let json: serde_json::Value =
            serde_json::from_str(block.trim_end().trim_end_matches("</script>")).unwrap();
        assert_eq!(json["folders"][0]["path"], "2024/a.jpg");
        assert_eq!(json["files"][0]["sha256"], "aa");
        // Only the lists that have pictures are written.
        let only = PageList {
            files: vec![listed("aa", 1)],
            ..Default::default()
        };
        let page = list("", &only).unwrap();
        assert!(!page.contains("folders") && !page.contains("fetched"));
    }

    #[test]
    fn a_page_lists_pictures_within_the_servers_limits() {
        let many = PageList {
            files: (0..=KEPT_MAX_FILES)
                .map(|i| listed(&format!("{i}"), 1))
                .collect(),
            ..Default::default()
        };
        assert!(list("", &many).unwrap_err().contains("up to"));
        let heavy = PageList {
            files: vec![listed("a", KEPT_MAX_TOTAL), listed("b", 1)],
            ..Default::default()
        };
        assert!(list("", &heavy).unwrap_err().contains("too large together"));
        let twice = PageList {
            files: vec![listed("a", KEPT_MAX_TOTAL), listed("a", KEPT_MAX_TOTAL)],
            ..Default::default()
        };
        assert!(list("", &twice).is_ok(), "the same picture counts once");
    }
}
