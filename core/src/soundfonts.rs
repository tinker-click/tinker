//! SoundFonts: the instruments every app plays through `tk.synth` (see
//! `widget_kit.js`). One font is current for the whole app. The built-in one
//! ships inside the app; the others are downloaded from the links in
//! `soundfonts/catalog.toml`, or added by the person from a link or a file.
//! They stay on the device: the files live in a folder next to `added.json`
//! (the fonts the person added). The desktop and the iOS app share this part;
//! each does the downloading its own way and keeps which font is current.

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::OnceLock,
};

pub const BUILTIN_ID: &str = "super-small";
pub const BUILTIN: &[u8] = include_bytes!("../soundfonts/super-small-font.sf2");
const CATALOG: &str = include_str!("../soundfonts/catalog.toml");
/// Largest font accepted (and largest file read out of a zip).
pub const MAX_BYTES: u64 = 2 << 30;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub about: String,
    /// Bytes; for an added font, known once it is downloaded.
    #[serde(default)]
    pub size: u64,
    /// Where it is downloaded from (none for the built-in font or one added from a file).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub sha256: Option<String>,
    #[serde(default)]
    pub license: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub license_url: Option<String>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub homepage: Option<String>,
}

#[derive(Deserialize)]
struct Catalog {
    font: Vec<Entry>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Kind {
    Builtin,
    Curated,
    Added,
}

/// A font as the Soundfonts card shows it.
#[derive(Debug, Serialize)]
pub struct Font {
    #[serde(flatten)]
    pub entry: Entry,
    pub kind: Kind,
    pub downloaded: bool,
    pub current: bool,
}

pub fn builtin() -> Entry {
    Entry {
        id: BUILTIN_ID.into(),
        name: "Super Small 'Font".into(),
        author: "NitroShoe".into(),
        about: "Tiny and always here: all 128 General MIDI instruments and a drum kit in 15 KB."
            .into(),
        size: BUILTIN.len() as u64,
        url: None,
        sha256: None,
        license: "CC BY 4.0".into(),
        license_url: Some("https://creativecommons.org/licenses/by/4.0/".into()),
        homepage: Some("https://github.com/nitro-shoe/super-small-font".into()),
    }
}

/// The larger fonts on offer besides the built-in one.
pub fn catalog() -> &'static [Entry] {
    static LIST: OnceLock<Vec<Entry>> = OnceLock::new();
    LIST.get_or_init(|| {
        toml::from_str::<Catalog>(CATALOG)
            .map(|c| c.font)
            .unwrap_or_default()
    })
}

/// Ids name files and URL paths, so only plain ones are used.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A new id for a font the person adds.
pub fn new_id() -> String {
    use std::hash::BuildHasher;
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = std::collections::hash_map::RandomState::new().hash_one((now, std::process::id()));
    format!("added-{:012x}", n & 0xffff_ffff_ffff)
}

#[derive(Debug, PartialEq, Eq)]
pub enum Sniff {
    Font,
    Zip,
}

/// What the first bytes of a file say it is: a SoundFont (SF2 and SF3 alike),
/// a DLS bank, a zip that may hold one, or something else.
pub fn sniff(head: &[u8]) -> Option<Sniff> {
    if head.starts_with(b"PK\x03\x04") {
        return Some(Sniff::Zip);
    }
    (head.len() >= 12 && &head[..4] == b"RIFF" && matches!(&head[8..12], b"sfbk" | b"DLS "))
        .then_some(Sniff::Font)
}

pub const NOT_A_FONT: &str = "This file is not a SoundFont (SF2, SF3 or DLS).";
pub const NO_FONT_IN_ZIP: &str = "There is no SoundFont in this zip file.";
pub const TOO_LARGE: &str = "This SoundFont is larger than 2 GB.";
pub const CHANGED: &str =
    "The downloaded file is not the one expected; it may have changed at its source.";
pub const CANCELLED: &str = "Download cancelled.";

/// A name for a font added from a link or a file: its file name without the extension.
pub fn name_from(path_or_url: &str) -> String {
    let last = path_or_url
        .trim_end_matches('/')
        .rsplit(['/', '\\'])
        .next()
        .unwrap_or_default();
    let last = last.split(['?', '#']).next().unwrap_or_default();
    let stem = last.rsplit_once('.').map_or(last, |(s, _)| s);
    let name = percent_encoding::percent_decode_str(stem)
        .decode_utf8_lossy()
        .replace(['_', '.'], " ");
    let name = name.trim();
    if name.is_empty() {
        "SoundFont".into()
    } else {
        name.chars().take(80).collect()
    }
}

/// Lowercase hex of `bytes`.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Whether a download of `done` bytes with SHA-256 `got` is the file the
/// catalog pinned (`size`, `sha`).
pub fn is_expected(done: u64, got: &str, size: u64, sha: &str) -> bool {
    done == size && got.eq_ignore_ascii_case(sha)
}

/// `Err(CHANGED)` unless the file at `path` has the size and SHA-256 pinned.
pub fn check_file(path: &Path, size: u64, sha: &str) -> Result<(), String> {
    use std::io::Read;
    let mut file =
        std::fs::File::open(path).map_err(|e| format!("Could not read the file: {e}"))?;
    let mut hash = Sha256::new();
    let mut done = 0u64;
    let mut buf = vec![0u8; 256 * 1024];
    loop {
        let n = file
            .read(&mut buf)
            .map_err(|e| format!("Could not read the file: {e}"))?;
        if n == 0 {
            break;
        }
        done += n as u64;
        hash.update(&buf[..n]);
    }
    if is_expected(done, &hex(&hash.finalize()), size, sha) {
        Ok(())
    } else {
        Err(CHANGED.into())
    }
}

/// The fonts kept in one folder: downloaded files, and `added.json` for the
/// fonts the person added.
#[derive(Clone, Debug)]
pub struct Soundfonts {
    dir: PathBuf,
}

impl Soundfonts {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self { dir: dir.into() }
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    /// The file of a downloaded font. One name whatever the format: the synth reads the header.
    pub fn file(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.sf"))
    }

    pub fn added(&self) -> Vec<Entry> {
        std::fs::read_to_string(self.dir.join("added.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<Entry>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| valid_id(&e.id))
            .collect()
    }

    pub fn save_added(&self, list: &[Entry]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Could not save: {e}"))?;
        let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join("added.json"), text)
            .map_err(|e| format!("Could not save: {e}"))
    }

    /// The font called `id` and what kind it is.
    pub fn find(&self, id: &str) -> Option<(Entry, Kind)> {
        if id == BUILTIN_ID {
            return Some((builtin(), Kind::Builtin));
        }
        if let Some(e) = catalog().iter().find(|e| e.id == id) {
            return Some((e.clone(), Kind::Curated));
        }
        self.added()
            .into_iter()
            .find(|e| e.id == id)
            .map(|e| (e, Kind::Added))
    }

    pub fn is_downloaded(&self, id: &str) -> bool {
        id == BUILTIN_ID || (valid_id(id) && self.file(id).is_file())
    }

    /// The font apps play: the chosen one while its file is there, else the built-in one.
    pub fn current_id(&self, chosen: Option<&str>) -> String {
        match chosen {
            Some(id) if self.is_downloaded(id) && self.find(id).is_some() => id.to_string(),
            _ => BUILTIN_ID.to_string(),
        }
    }

    pub fn list(&self, chosen: Option<&str>) -> Vec<Font> {
        let current = self.current_id(chosen);
        let mut out = vec![(builtin(), Kind::Builtin)];
        out.extend(catalog().iter().cloned().map(|e| (e, Kind::Curated)));
        out.extend(self.added().into_iter().map(|e| (e, Kind::Added)));
        out.into_iter()
            .map(|(entry, kind)| Font {
                downloaded: self.is_downloaded(&entry.id),
                current: entry.id == current,
                entry,
                kind,
            })
            .collect()
    }

    /// The bytes of a font, for the widget scheme.
    pub fn bytes(&self, id: &str) -> Option<Vec<u8>> {
        if id == BUILTIN_ID {
            return Some(BUILTIN.to_vec());
        }
        valid_id(id)
            .then(|| std::fs::read(self.file(id)).ok())
            .flatten()
    }

    /// Changes whenever the file does, so a URL with it can be cached for good.
    pub fn version(&self, id: &str) -> String {
        if id == BUILTIN_ID {
            return "b1".into();
        }
        std::fs::metadata(self.file(id))
            .map(|m| {
                let t = m
                    .modified()
                    .ok()
                    .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
                    .map_or(0, |d| d.as_secs());
                format!("{}-{t}", m.len())
            })
            .unwrap_or_default()
    }

    /// Put `src` (a downloaded or picked file) in place as the font `id`: a font
    /// file is copied as it is, a zip gives up its first font. Leaves `src` alone.
    pub fn install(&self, src: &Path, id: &str) -> Result<u64, String> {
        use std::io::Read;
        if !valid_id(id) || id == BUILTIN_ID {
            return Err("Not a name a SoundFont can have.".into());
        }
        let mut head = [0u8; 12];
        let n = std::fs::File::open(src)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| format!("Could not read the file: {e}"))?;
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Could not save: {e}"))?;
        let dest = self.file(id);
        let tmp = dest.with_extension("tmp");
        let size = match sniff(&head[..n]) {
            Some(Sniff::Font) => {
                std::fs::copy(src, &tmp).map_err(|e| format!("Could not save: {e}"))?
            }
            Some(Sniff::Zip) => unzip_font(src, &tmp)?,
            None => return Err(NOT_A_FONT.into()),
        };
        if size > MAX_BYTES {
            let _ = std::fs::remove_file(&tmp);
            return Err(TOO_LARGE.into());
        }
        std::fs::rename(&tmp, &dest).map_err(|e| {
            let _ = std::fs::remove_file(&tmp);
            format!("Could not save: {e}")
        })?;
        Ok(size)
    }

    /// Remove a downloaded font's file (the built-in one has none).
    pub fn remove_file(&self, id: &str) -> Result<(), String> {
        if !valid_id(id) || id == BUILTIN_ID {
            return Ok(());
        }
        match std::fs::remove_file(self.file(id)) {
            Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                Err(format!("Could not delete: {e}"))
            }
            _ => Ok(()),
        }
    }
}

/// The first SoundFont inside a zip, written to `dest`; its size.
pub fn unzip_font(src: &Path, dest: &Path) -> Result<u64, String> {
    use std::io::Read;
    let f = std::fs::File::open(src).map_err(|e| format!("Could not read the file: {e}"))?;
    let mut zip = zip::ZipArchive::new(f).map_err(|_| NOT_A_FONT.to_string())?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let name = entry.name().to_ascii_lowercase();
        if !entry.is_file() || ![".sf2", ".sf3", ".dls"].iter().any(|x| name.ends_with(x)) {
            continue;
        }
        if entry.size() > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        let mut head = [0u8; 12];
        entry
            .read_exact(&mut head)
            .map_err(|_| NOT_A_FONT.to_string())?;
        if sniff(&head) != Some(Sniff::Font) {
            continue;
        }
        let mut out = std::fs::File::create(dest).map_err(|e| format!("Could not save: {e}"))?;
        let save = |e: std::io::Error| format!("Could not save: {e}");
        out.write_all(&head).map_err(save)?;
        let copied = std::io::copy(&mut entry.take(MAX_BYTES), &mut out).map_err(save)?;
        return Ok(copied + head.len() as u64);
    }
    Err(NO_FONT_IN_ZIP.into())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn scratch() -> PathBuf {
        let dir = std::env::temp_dir().join(format!("tinker-sf-{}", new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    #[test]
    fn the_builtin_font_is_a_soundfont() {
        assert_eq!(sniff(BUILTIN), Some(Sniff::Font));
        assert_eq!(builtin().size, 15432);
    }

    #[test]
    fn the_catalog_reads_and_every_entry_is_pinned() {
        let list = catalog();
        assert!(list.len() >= 3);
        for e in list {
            assert!(valid_id(&e.id) && e.id != BUILTIN_ID, "{}", e.id);
            assert!(
                e.size > 0 && !e.name.is_empty() && !e.license.is_empty(),
                "{}",
                e.id
            );
            assert!(
                e.url.as_deref().is_some_and(|u| u.starts_with("https://")),
                "{}",
                e.id
            );
            assert_eq!(e.sha256.as_deref().map(str::len), Some(64), "{}", e.id);
        }
        let mut ids: Vec<_> = list.iter().map(|e| &e.id).collect();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
    }

    #[test]
    fn sniffs_fonts_zips_and_other_files() {
        assert_eq!(sniff(b"RIFF\0\0\0\0sfbkLIST"), Some(Sniff::Font));
        assert_eq!(sniff(b"RIFF\0\0\0\0DLS LIST"), Some(Sniff::Font));
        assert_eq!(sniff(b"PK\x03\x04rest"), Some(Sniff::Zip));
        assert_eq!(sniff(b"RIFF\0\0\0\0WAVEfmt "), None);
        assert_eq!(sniff(b"<html>"), None);
    }

    #[test]
    fn ids_cannot_leave_the_folder() {
        assert!(valid_id("added-1a2b3c"));
        assert!(valid_id(&new_id()));
        for bad in ["", "../x", "a/b", "A", "x.sf", "a\\b"] {
            assert!(!valid_id(bad), "{bad}");
        }
        assert!(Soundfonts::new(scratch()).bytes("../library").is_none());
    }

    #[test]
    fn names_come_from_the_file_name() {
        assert_eq!(
            name_from("https://x.org/f/Arachno_SoundFont%20v1.sf2?dl=1"),
            "Arachno SoundFont v1"
        );
        assert_eq!(name_from(r"C:\Music\FluidR3_GM.sf2"), "FluidR3 GM");
        assert_eq!(name_from("https://x.org/"), "x");
    }

    #[test]
    fn the_chosen_font_falls_back_to_the_builtin_one() {
        let fonts = Soundfonts::new(scratch());
        assert_eq!(fonts.current_id(None), BUILTIN_ID);
        assert_eq!(
            fonts.current_id(Some("not-downloaded-anywhere")),
            BUILTIN_ID
        );
    }

    #[test]
    fn installs_fonts_from_files_and_zips_and_lists_them() {
        let tmp = scratch();
        let fonts = Soundfonts::new(tmp.join("fonts"));
        let zipped = tmp.join("f.zip");
        {
            let mut z = zip::ZipWriter::new(std::fs::File::create(&zipped).unwrap());
            let opts = zip::write::SimpleFileOptions::default();
            z.start_file("readme.txt", opts).unwrap();
            z.write_all(b"hello").unwrap();
            z.start_file("Fonts/Tiny.SF2", opts).unwrap();
            z.write_all(BUILTIN).unwrap();
            z.finish().unwrap();
        }
        let out = tmp.join("out.sf");
        assert_eq!(unzip_font(&zipped, &out).unwrap(), BUILTIN.len() as u64);
        assert_eq!(std::fs::read(&out).unwrap(), BUILTIN);

        let id = new_id();
        assert_eq!(fonts.install(&zipped, &id).unwrap(), BUILTIN.len() as u64);
        assert!(fonts.is_downloaded(&id) && fonts.bytes(&id).unwrap() == BUILTIN);
        assert_eq!(
            fonts.install(&tmp.join("f.zip"), "Bad/Id"),
            Err("Not a name a SoundFont can have.".into())
        );
        let text = tmp.join("a.txt");
        std::fs::write(&text, "hello world, not a font").unwrap();
        assert_eq!(fonts.install(&text, &id), Err(NOT_A_FONT.into()));

        fonts
            .save_added(&[Entry {
                id: id.clone(),
                name: "Mine".into(),
                ..Default::default()
            }])
            .unwrap();
        let list = fonts.list(Some(&id));
        assert_eq!(list.first().map(|f| f.entry.id.as_str()), Some(BUILTIN_ID));
        let mine = list.iter().find(|f| f.entry.id == id).unwrap();
        assert!(mine.current && mine.downloaded && mine.kind == Kind::Added);
        assert!(!list.iter().any(|f| f.current && f.entry.id != id));
        assert!(fonts.version(&id).starts_with(&BUILTIN.len().to_string()));

        // the pinned size and checksum
        let sha = hex(&Sha256::digest(BUILTIN));
        assert!(check_file(&out, BUILTIN.len() as u64, &sha).is_ok());
        assert_eq!(check_file(&out, 1, &sha), Err(CHANGED.into()));

        fonts.remove_file(&id).unwrap();
        assert!(!fonts.is_downloaded(&id));
        assert_eq!(fonts.current_id(Some(&id)), BUILTIN_ID);
        std::fs::remove_dir_all(&tmp).unwrap();
    }
}
