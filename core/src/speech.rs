//! Speech to text: Whisper (whisper.cpp, through the `whisper-rs` crate). Apps
//! listen through the page's own microphone capture and ask the host to
//! transcribe each utterance (`speech_transcribe`, see docs/speech-protocol.md).
//! No model ships in the app: the ones in `speech/catalog.toml` are downloaded
//! on demand into a folder and managed in the `/speech` card. The desktop, iOS
//! and Android apps share this part; each does the downloading its own way
//! (`Models` has the pieces: where the partial file is, what to ask for to
//! resume, what a reply means, the check at the end) and keeps which model is
//! chosen (`speech_model` in its settings). The person may add models of their
//! own, from a link or a file: they are kept in `added.json` in the same folder,
//! with no pinned checksum, and checked for what they are instead.

use crate::soundfonts::check_file;
/// "Download cancelled." and "The downloaded file is not the one expected…": the same words as the SoundFonts.
pub use crate::soundfonts::{CANCELLED, CHANGED};
use serde::{Deserialize, Serialize};
use std::{
    io::{Read, Write},
    path::{Path, PathBuf},
    sync::{
        atomic::{AtomicBool, AtomicUsize, Ordering},
        Mutex, OnceLock,
    },
    time::{Duration, Instant},
};

const CATALOG: &str = include_str!("../speech/catalog.toml");

/// What the models and the page agree on: 16 kHz, mono, signed 16-bit.
pub const SAMPLE_RATE: usize = 16_000;
/// Longest audio accepted: 30 s of 16-bit samples, in bytes.
pub const MAX_PCM_BYTES: usize = 30 * SAMPLE_RATE * 2;
/// One transcription runs at a time; this many more may wait.
pub const MAX_QUEUED: usize = 4;
/// The loaded model is dropped after this long without a request.
pub const IDLE: Duration = Duration::from_secs(5 * 60);

pub const NO_MODEL: &str = "No speech model is installed. Download one in /speech.";
pub const BUSY: &str = "Busy";
pub const TOO_LONG: &str = "The audio is longer than 30 seconds.";
pub const BAD_PCM: &str = "The audio must be 16-bit mono samples at 16 kHz.";
pub const NO_AUDIO: &str = "There is no audio to transcribe.";
pub const NOT_WHISPER: &str = "This file is not a Whisper model (a whisper.cpp .bin file).";
pub const NOT_A_VOICE: &str = "This file is not a Piper voice: use a voice's .onnx file (with its .onnx.json) or a sherpa-onnx vits-piper-….tar.bz2 archive.";
/// A plain Piper voice comes as two files.
pub const NO_VOICE_CONFIG: &str = "The voice's .onnx.json file must be next to its .onnx file.";
pub const TOO_LARGE: &str = "This speech model is larger than 4 GB.";
/// The largest model the person may add, whose size is not known before it comes.
pub const MAX_BYTES: u64 = 4 << 30;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct Entry {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub about: String,
    /// Bytes.
    pub size: u64,
    pub url: String,
    pub sha256: String,
    #[serde(default)]
    pub license: String,
    /// "multilingual", or "en" for an English-only model. A voice model: "en,zh", or the one
    /// language of a Piper voice ("pt-BR").
    pub languages: String,
}

#[derive(Deserialize)]
struct Catalog {
    model: Vec<Entry>,
}

/// The models on offer.
pub fn catalog() -> &'static [Entry] {
    static LIST: OnceLock<Vec<Entry>> = OnceLock::new();
    LIST.get_or_init(|| {
        toml::from_str::<Catalog>(CATALOG)
            .map(|c| c.model)
            .unwrap_or_default()
    })
}

/// Ids name files, so only plain ones are used.
pub fn valid_id(id: &str) -> bool {
    !id.is_empty()
        && id.len() <= 64
        && id
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
}

/// A model as the Speech card shows it.
#[derive(Debug, Serialize)]
pub struct Model {
    #[serde(flatten)]
    pub entry: Entry,
    pub installed: bool,
    pub current: bool,
    /// Bytes of an interrupted download kept to resume from (0: none).
    pub partial: u64,
    /// The person added it, from a link or a file (deleting it takes it off the list).
    pub added: bool,
}

/// A model as `speech_status` tells a widget.
#[derive(Debug, Serialize)]
pub struct StatusModel {
    pub id: String,
    pub name: String,
    pub size: u64,
    pub languages: String,
    pub installed: bool,
}

/// What `speech_status` answers.
#[derive(Debug, Serialize)]
pub struct Status {
    pub ready: bool,
    pub model: Option<String>,
    pub models: Vec<StatusModel>,
}

/// What `speech_transcribe` answers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transcript {
    pub text: String,
    pub lang: String,
}

/// How to go on once the server has answered a request for a file from `offset`.
#[derive(Debug, PartialEq, Eq)]
pub enum Plan {
    /// The reply continues the partial file: append it.
    Append,
    /// The reply is the whole file: start the partial file over.
    Fresh,
    /// The partial file is all there is: check it.
    Complete,
    /// The partial file is no use: delete it and ask again from the start.
    Restart,
}

/// The bytes of a reply (`Fetch`).
pub struct Reply {
    pub status: u16,
    /// The `Content-Range` header, if any.
    pub content_range: Option<String>,
    pub body: Box<dyn Read>,
}

/// What a folder of models holds.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Shelf {
    /// `speech/catalog.toml`: one file each.
    Whisper,
    /// `speech/voices.toml`: archives, unpacked into a folder each.
    #[cfg(feature = "voices")]
    Voices,
}

/// The models kept in one folder: `<id>.bin`, and `<id>.bin.part` while one
/// downloads. A voice model ends up as the folder `<id>` instead.
#[derive(Clone, Debug)]
pub struct Models {
    dir: PathBuf,
    shelf: Shelf,
}

impl Models {
    pub fn new(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            shelf: Shelf::Whisper,
        }
    }

    /// The voice models (`voices.rs`) kept in a folder.
    #[cfg(feature = "voices")]
    pub fn voices(dir: impl Into<PathBuf>) -> Self {
        Self {
            dir: dir.into(),
            shelf: Shelf::Voices,
        }
    }

    fn catalog(&self) -> &'static [Entry] {
        match self.shelf {
            Shelf::Whisper => catalog(),
            #[cfg(feature = "voices")]
            Shelf::Voices => crate::voices::catalog(),
        }
    }

    /// The models on offer here: the catalog's, then the ones the person added.
    fn entries(&self) -> Vec<Entry> {
        let mut all = self.catalog().to_vec();
        all.extend(self.added());
        all
    }

    /// The models the person added, from a link or a file (`added.json`).
    pub fn added(&self) -> Vec<Entry> {
        std::fs::read_to_string(self.dir.join("added.json"))
            .ok()
            .and_then(|s| serde_json::from_str::<Vec<Entry>>(&s).ok())
            .unwrap_or_default()
            .into_iter()
            .filter(|e| valid_id(&e.id) && !self.catalog().iter().any(|c| c.id == e.id))
            .collect()
    }

    fn save_added(&self, list: &[Entry]) -> Result<(), String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Could not save: {e}"))?;
        let text = serde_json::to_string_pretty(list).map_err(|e| e.to_string())?;
        std::fs::write(self.dir.join("added.json"), text)
            .map_err(|e| format!("Could not save: {e}"))
    }

    pub fn is_added(&self, id: &str) -> bool {
        self.added().iter().any(|e| e.id == id)
    }

    /// Add a model to download from `url` (http or https); its size and what it
    /// is are learned when it comes. A link already added answers its model.
    pub fn add_link(&self, url: &str) -> Result<Entry, String> {
        let mut url = huggingface_file(url.trim());
        #[cfg(feature = "voices")]
        if self.shelf == Shelf::Voices {
            // A link to a Piper voice's config stands for the voice.
            let cut = url.find(['?', '#']).unwrap_or(url.len());
            if url[..cut].to_ascii_lowercase().ends_with(".onnx.json") {
                url.replace_range(cut - 5..cut, "");
            }
        }
        let (scheme, rest) = url.split_once("://").unwrap_or_default();
        if !matches!(scheme.to_ascii_lowercase().as_str(), "http" | "https")
            || rest
                .split(['/', '?', '#'])
                .next()
                .unwrap_or_default()
                .is_empty()
        {
            return Err(format!("Not a valid address: {url}"));
        }
        let mut list = self.added();
        if let Some(e) = list.iter().find(|e| e.url == url) {
            return Ok(e.clone());
        }
        let entry = Entry {
            id: crate::soundfonts::new_id(),
            name: self.name_from(&url),
            url,
            ..Default::default()
        };
        list.push(entry.clone());
        self.save_added(&list)?;
        Ok(entry)
    }

    /// Add the model in the file at `src`: copied in, checked for what it is and
    /// put in place. It blocks for as long as that takes.
    pub fn import(&self, src: &Path) -> Result<Entry, String> {
        let size = std::fs::metadata(src)
            .map_err(|e| format!("Could not read the file: {e}"))?
            .len();
        if size > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        let entry = Entry {
            id: crate::soundfonts::new_id(),
            name: self.name_from(&src.to_string_lossy()),
            size,
            ..Default::default()
        };
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Could not save: {e}"))?;
        #[cfg(feature = "voices")]
        if self.shelf == Shelf::Voices
            && src
                .extension()
                .is_some_and(|x| x.eq_ignore_ascii_case("onnx"))
        {
            let mut config = src.as_os_str().to_owned();
            config.push(".json");
            std::fs::copy(&config, self.voice_config(&entry.id))
                .map_err(|_| NO_VOICE_CONFIG.to_string())?;
        }
        if let Err(e) = std::fs::copy(src, self.part(&entry.id)) {
            self.discard_part(&entry.id);
            return Err(format!("Could not save: {e}"));
        }
        let mut list = self.added();
        list.push(entry.clone());
        self.save_added(&list)?;
        self.finish(&entry)?;
        self.find(&entry.id).ok_or_else(|| NO_MODEL.to_string())
    }

    /// A name for a model added from a link or a file: its file name without the
    /// extension (a Piper voice: "Piper" and the voice's name).
    fn name_from(&self, path_or_url: &str) -> String {
        let last = path_or_url
            .split(['?', '#'])
            .next()
            .unwrap_or_default()
            .trim_end_matches('/')
            .rsplit(['/', '\\'])
            .next()
            .unwrap_or_default();
        let last = percent_encoding::percent_decode_str(last).decode_utf8_lossy();
        let stem = [".tar.bz2", ".bin", ".gguf", ".onnx"]
            .iter()
            .find_map(|x| last.strip_suffix(x))
            .unwrap_or(&last);
        #[cfg(feature = "voices")]
        if self.shelf == Shelf::Voices {
            if let Some(name) = crate::voices::piper_name(stem) {
                return name;
            }
        }
        let name = stem.replace('_', " ");
        let name = name.trim();
        if name.is_empty() {
            "Whisper".into()
        } else {
            name.chars().take(80).collect()
        }
    }

    /// What an added model turned out to be, once it is in place: the languages
    /// of a Whisper model, the one of a voice.
    fn describe(&self, entry: &mut Entry) -> Result<(), String> {
        match self.shelf {
            Shelf::Whisper => {
                let mut head = [0u8; 8];
                let n = std::fs::File::open(self.file(&entry.id))
                    .and_then(|mut f| f.read(&mut head))
                    .map_err(|e| format!("Could not read the file: {e}"))?;
                let vocab = whisper_vocab(&head[..n]).ok_or(NOT_WHISPER)?;
                // whisper.cpp's own test: the English-only models have the smaller vocabulary.
                entry.languages = if vocab >= 51865 { "multilingual" } else { "en" }.into();
            }
            #[cfg(feature = "voices")]
            Shelf::Voices => {
                let voice = crate::voices::piper_at(&self.file(&entry.id)).ok_or(NOT_A_VOICE)?;
                entry.languages = voice.lang.into_owned();
            }
        }
        Ok(())
    }

    pub fn dir(&self) -> &Path {
        &self.dir
    }

    pub fn find(&self, id: &str) -> Option<Entry> {
        let found = self.catalog().iter().find(|e| e.id == id).cloned();
        found.or_else(|| self.added().into_iter().find(|e| e.id == id))
    }

    /// The file (a voice model: the folder) of an installed model.
    pub fn file(&self, id: &str) -> PathBuf {
        match self.shelf {
            Shelf::Whisper => self.dir.join(format!("{id}.bin")),
            #[cfg(feature = "voices")]
            Shelf::Voices => self.dir.join(id),
        }
    }

    /// Where the `.onnx.json` of a plain Piper voice waits for its model to come.
    pub fn voice_config(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.onnx.json"))
    }

    /// Where a download is kept until it is complete and checked.
    pub fn part(&self, id: &str) -> PathBuf {
        self.dir.join(format!("{id}.bin.part"))
    }

    pub fn is_installed(&self, id: &str) -> bool {
        valid_id(id) && self.find(id).is_some() && self.file(id).exists()
    }

    /// The file to load for `id`, if installed.
    pub fn path(&self, id: &str) -> Option<PathBuf> {
        self.is_installed(id).then(|| self.file(id))
    }

    /// The model in use: the chosen one while it is installed.
    pub fn current_id(&self, chosen: Option<&str>) -> Option<String> {
        chosen
            .filter(|id| self.is_installed(id))
            .map(str::to_string)
    }

    /// The model to choose once `id` is installed: the one already chosen if it
    /// still is, else `id` (installing the first model selects it).
    pub fn chosen_after_install(&self, chosen: Option<&str>, id: &str) -> String {
        self.current_id(chosen).unwrap_or_else(|| id.to_string())
    }

    /// Bytes of the interrupted download of `id`.
    pub fn partial(&self, id: &str) -> u64 {
        std::fs::metadata(self.part(id)).map_or(0, |m| m.len())
    }

    pub fn list(&self, chosen: Option<&str>) -> Vec<Model> {
        let current = self.current_id(chosen);
        let added = self.added();
        self.entries()
            .into_iter()
            .map(|e| Model {
                installed: self.is_installed(&e.id),
                current: current.as_deref() == Some(e.id.as_str()),
                partial: self.partial(&e.id),
                added: added.iter().any(|a| a.id == e.id),
                entry: e,
            })
            .collect()
    }

    pub fn status(&self, chosen: Option<&str>) -> Status {
        let model = self.current_id(chosen);
        Status {
            ready: model.is_some(),
            model,
            models: self
                .entries()
                .iter()
                .map(|e| StatusModel {
                    id: e.id.clone(),
                    name: e.name.clone(),
                    size: e.size,
                    languages: e.languages.clone(),
                    installed: self.is_installed(&e.id),
                })
                .collect(),
        }
    }

    /// Bytes the folder holds (models and interrupted downloads).
    pub fn disk_used(&self) -> u64 {
        fn size(dir: &Path) -> u64 {
            std::fs::read_dir(dir)
                .into_iter()
                .flatten()
                .flatten()
                .filter_map(|e| e.metadata().ok().map(|m| (e.path(), m)))
                .map(|(p, m)| if m.is_dir() { size(&p) } else { m.len() })
                .sum()
        }
        size(&self.dir)
    }

    /// Delete a model and what is left of its download; one the person added
    /// leaves the list as well.
    pub fn delete(&self, id: &str) -> Result<(), String> {
        if !valid_id(id) {
            return Ok(());
        }
        let mut list = self.added();
        if list.iter().any(|e| e.id == id) {
            list.retain(|e| e.id != id);
            self.save_added(&list)?;
        }
        for path in [self.file(id), self.part(id), self.voice_config(id)] {
            let removed = if path.is_dir() {
                std::fs::remove_dir_all(path)
            } else {
                std::fs::remove_file(path)
            };
            match removed {
                Err(e) if e.kind() != std::io::ErrorKind::NotFound => {
                    return Err(format!("Could not delete: {e}"))
                }
                _ => {}
            }
        }
        Ok(())
    }

    /// Delete the interrupted download of `id` (so the next one starts over).
    pub fn discard_part(&self, id: &str) {
        let _ = std::fs::remove_file(self.part(id));
    }

    /// Where to resume downloading `entry` from: the bytes already kept, or 0
    /// (a partial file as large as the model or larger is thrown away, and so is
    /// one of an added model whose size is not known yet).
    pub fn resume_offset(&self, entry: &Entry) -> u64 {
        let have = self.partial(&entry.id);
        if have >= entry.size {
            self.discard_part(&entry.id);
            return 0;
        }
        have
    }

    /// The `Range` header to ask for the file from `offset` (none from 0).
    pub fn range_header(offset: u64) -> Option<String> {
        (offset > 0).then(|| format!("bytes={offset}-"))
    }

    /// What a reply to a request from `offset` means for the partial file.
    /// `Err` when the server answered with something else.
    pub fn plan(
        entry: &Entry,
        offset: u64,
        status: u16,
        content_range: Option<&str>,
    ) -> Result<Plan, String> {
        match status {
            206 if offset > 0 => {
                // "bytes 100-199/200": from where we asked, of the file we know
                let (start, total) = parse_content_range(content_range.unwrap_or_default())
                    .ok_or_else(|| CHANGED.to_string())?;
                if start != offset || entry.size == 0 || total.is_some_and(|t| t != entry.size) {
                    return Ok(Plan::Restart);
                }
                Ok(Plan::Append)
            }
            // the server ignored the range and sends it all
            200 | 206 => Ok(Plan::Fresh),
            416 if offset == entry.size && offset > 0 => Ok(Plan::Complete),
            416 => Ok(Plan::Restart),
            s => Err(format!("Could not download the speech model: HTTP {s}")),
        }
    }

    /// Open the partial file of `id`: to add to what is there, or empty.
    pub fn open_part(&self, id: &str, append: bool) -> Result<std::fs::File, String> {
        std::fs::create_dir_all(&self.dir).map_err(|e| format!("Could not save: {e}"))?;
        let mut opts = std::fs::OpenOptions::new();
        if append {
            opts.append(true);
        } else {
            opts.write(true).create(true).truncate(true);
        }
        opts.open(self.part(id))
            .map_err(|e| format!("Could not save: {e}"))
    }

    /// The download is complete: check its size and SHA-256 against the
    /// catalog and put it in place. A file that is not the one pinned is deleted.
    /// A model the person added has no checksum: it is checked for what it is
    /// instead, and what it turned out to be (size, languages) is kept; one that
    /// is not a model of this kind leaves the list.
    pub fn finish(&self, entry: &Entry) -> Result<(), String> {
        let part = self.part(&entry.id);
        if let Some(mut added) = self.added().into_iter().find(|e| e.id == entry.id) {
            added.size = std::fs::metadata(&part).map_or(0, |m| m.len());
            let placed = self
                .check_added(&part, added.size)
                .and_then(|()| self.place(entry, &part))
                .and_then(|()| self.describe(&mut added));
            let _ = std::fs::remove_file(&part);
            if let Err(e) = placed {
                let _ = self.delete(&entry.id);
                return Err(e);
            }
            let mut list = self.added();
            if let Some(e) = list.iter_mut().find(|e| e.id == added.id) {
                *e = added;
            }
            return self.save_added(&list);
        }
        if let Err(e) = check_file(&part, entry.size, &entry.sha256) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        self.place(entry, &part)
    }

    /// A file of `size` bytes the person added is, on the face of it, a model of
    /// this kind: whisper.cpp's header, or a bzip2 archive (what a voice archive
    /// holds is checked once it is unpacked).
    fn check_added(&self, part: &Path, size: u64) -> Result<(), String> {
        if size > MAX_BYTES {
            return Err(TOO_LARGE.into());
        }
        let mut head = [0u8; 8];
        let n = std::fs::File::open(part)
            .and_then(|mut f| f.read(&mut head))
            .map_err(|e| format!("Could not read the file: {e}"))?;
        let head = &head[..n];
        match self.shelf {
            Shelf::Whisper => whisper_vocab(head)
                .map(drop)
                .ok_or_else(|| NOT_WHISPER.into()),
            #[cfg(feature = "voices")]
            Shelf::Voices if crate::voices::is_onnx(head) => {
                let id = part
                    .file_name()
                    .and_then(|n| n.to_str())
                    .and_then(|n| n.strip_suffix(".bin.part"));
                match id {
                    Some(id) if self.voice_config(id).is_file() => Ok(()),
                    _ => Err(NO_VOICE_CONFIG.into()),
                }
            }
            #[cfg(feature = "voices")]
            Shelf::Voices => head
                .starts_with(b"BZh")
                .then_some(())
                .ok_or_else(|| NOT_A_VOICE.into()),
        }
    }

    /// Put a checked download in place: a Whisper model as its file, a voice
    /// model unpacked into its folder.
    fn place(&self, entry: &Entry, part: &Path) -> Result<(), String> {
        #[cfg(feature = "voices")]
        if self.shelf == Shelf::Voices {
            // Into a folder of its own first, so a half-unpacked model is never taken for installed.
            let unpacking = self.dir.join(format!("{}.unpacking", entry.id));
            let _ = std::fs::remove_dir_all(&unpacking);
            let config = self.voice_config(&entry.id);
            let plain = config.is_file();
            let made = if plain {
                crate::voices::convert_piper(part, &config, &unpacking)
            } else {
                crate::voices::unpack(part, &unpacking, &entry.id)
            };
            let unpacked = made.and_then(|()| {
                std::fs::rename(&unpacking, self.file(&entry.id))
                    .map_err(|e| format!("Could not save: {e}"))
            });
            if unpacked.is_err() {
                let _ = std::fs::remove_dir_all(&unpacking);
            }
            let _ = std::fs::remove_file(part);
            if plain {
                let _ = std::fs::remove_file(&config);
            }
            return unpacked;
        }
        std::fs::rename(part, self.file(&entry.id)).map_err(|e| format!("Could not save: {e}"))
    }

    /// Download `entry`, resuming what an earlier try left. `fetch(url, from)`
    /// does the request (sending `Range: bytes=<from>-` when `from > 0`);
    /// `progress(done, total)` is called now and then; setting `cancel` stops
    /// it, keeping the partial file for the next try. For callers with a
    /// blocking client; one with an async one drives the pieces above itself.
    pub fn download(
        &self,
        entry: &Entry,
        fetch: &mut dyn FnMut(&str, u64) -> Result<Reply, String>,
        cancel: &AtomicBool,
        progress: &mut dyn FnMut(u64, u64),
    ) -> Result<(), String> {
        let mut offset = self.resume_offset(entry);
        let mut restarted = false;
        loop {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.into());
            }
            let reply = fetch(&entry.url, offset)?;
            let plan = Self::plan(entry, offset, reply.status, reply.content_range.as_deref())?;
            match plan {
                Plan::Complete => return self.finish(entry),
                Plan::Restart if restarted || offset == 0 => return Err(CHANGED.into()),
                Plan::Restart => {
                    self.discard_part(&entry.id);
                    (offset, restarted) = (0, true);
                    continue;
                }
                Plan::Fresh => offset = 0,
                Plan::Append => {}
            }
            let mut out = self.open_part(&entry.id, plan == Plan::Append)?;
            let limit = if entry.size > 0 {
                entry.size
            } else {
                MAX_BYTES
            };
            // An added model's size is not known: no total to tell.
            let known = entry.size > 0;
            let mut told = |d: u64, t: u64| progress(d, if known { t } else { 0 });
            let done = copy_body(reply.body, &mut out, offset, limit, cancel, &mut told)?;
            drop(out);
            if entry.size > 0 && done != entry.size {
                // kept: the next try resumes from here
                return Err(format!(
                    "Could not download the speech model: the connection ended after {done} of {} bytes",
                    entry.size
                ));
            }
            return self.finish(entry);
        }
    }
}

/// A whisper.cpp model's vocabulary size, from the first bytes of its file
/// (the magic "ggml" as a little-endian word, then the size); `None` for any
/// other file.
pub fn whisper_vocab(head: &[u8]) -> Option<u32> {
    let word = |at: usize| Some(u32::from_le_bytes(head.get(at..at + 4)?.try_into().ok()?));
    (word(0)? == 0x6767_6d6c)
        .then(|| word(4))
        .flatten()
        .filter(|&n| n > 0)
}

/// A Hugging Face link to a file's page (`/blob/`) as the link to the file
/// itself (`/resolve/`), which is the one people copy from the browser.
pub fn huggingface_file(url: &str) -> String {
    match url.split_once("huggingface.co/") {
        Some((head, path)) if !head.contains('/') || head.ends_with("//") => {
            format!(
                "{head}huggingface.co/{}",
                path.replacen("/blob/", "/resolve/", 1)
            )
        }
        _ => url.to_string(),
    }
}

/// `bytes 100-199/200` as (100, Some(200)); the total may be `*`.
pub fn parse_content_range(value: &str) -> Option<(u64, Option<u64>)> {
    let rest = value.trim().strip_prefix("bytes")?.trim_start();
    let (range, total) = rest.split_once('/')?;
    let (start, _) = range.split_once('-')?;
    Some((start.trim().parse().ok()?, total.trim().parse().ok()))
}

/// Copy a reply's body to `out`, which already holds `from` bytes; the size of
/// the file when it ends. Stops at `cancel` (`Err`) or when the body is larger
/// than the model (the file has changed).
pub fn copy_body(
    mut body: impl Read,
    out: &mut impl Write,
    from: u64,
    total: u64,
    cancel: &AtomicBool,
    progress: &mut dyn FnMut(u64, u64),
) -> Result<u64, String> {
    let mut buf = vec![0u8; 64 * 1024];
    let (mut done, mut told) = (from, from);
    progress(done, total);
    loop {
        if cancel.load(Ordering::Relaxed) {
            return Err(CANCELLED.into());
        }
        let n = match body.read(&mut buf) {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => continue,
            Err(e) => return Err(format!("Could not download the speech model: {e}")),
        };
        done += n as u64;
        if done > total {
            return Err(CHANGED.into());
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("Could not save: {e}"))?;
        if done - told >= 256 * 1024 {
            told = done;
            progress(done, total);
        }
    }
    out.flush().map_err(|e| format!("Could not save: {e}"))?;
    progress(done, total);
    Ok(done)
}

// ---- audio

/// 16-bit little-endian mono samples, as the page sends them.
pub fn pcm_from_le_bytes(bytes: &[u8]) -> Result<Vec<i16>, String> {
    if bytes.is_empty() {
        return Err(NO_AUDIO.into());
    }
    if bytes.len() > MAX_PCM_BYTES {
        return Err(TOO_LONG.into());
    }
    if bytes.len() % 2 != 0 {
        return Err(BAD_PCM.into());
    }
    Ok(bytes
        .chunks_exact(2)
        .map(|b| i16::from_le_bytes([b[0], b[1]]))
        .collect())
}

/// The same, base64-encoded (the `pcm` of `speech_transcribe`).
pub fn pcm_from_base64(text: &str) -> Result<Vec<i16>, String> {
    use base64::Engine as _;
    // refuse before decoding what is far too long (base64 is 4 characters per 3 bytes)
    if text.len() > MAX_PCM_BYTES / 3 * 4 + 8 {
        return Err(TOO_LONG.into());
    }
    let bytes = base64::engine::general_purpose::STANDARD
        .decode(text.trim())
        .map_err(|_| BAD_PCM.to_string())?;
    pcm_from_le_bytes(&bytes)
}

/// A language as Whisper names it: "pt-BR" and "PT" are "pt"; none, "" and
/// "auto" mean detect (`None`). `Err` for what is not a language code.
pub fn normalize_lang(lang: Option<&str>) -> Result<Option<String>, String> {
    let lang = lang.map(str::trim).unwrap_or_default();
    if lang.is_empty() || lang.eq_ignore_ascii_case("auto") {
        return Ok(None);
    }
    let base = lang.split(['-', '_']).next().unwrap_or_default();
    if !(2..=3).contains(&base.len()) || !base.bytes().all(|b| b.is_ascii_alphabetic()) {
        return Err(format!("Not a language code: {lang}"));
    }
    Ok(Some(base.to_ascii_lowercase()))
}

/// What Whisper hears in silence, and notes in brackets, are not words.
fn clean_text(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while let Some(i) = rest.find('[') {
        out.push_str(&rest[..i]);
        match rest[i..].find(']') {
            Some(j) if rest[i..i + j].to_ascii_uppercase().contains("BLANK_AUDIO") => {
                rest = &rest[i + j + 1..]
            }
            Some(j) => {
                out.push_str(&rest[i..i + j + 1]);
                rest = &rest[i + j + 1..];
            }
            None => {
                out.push_str(&rest[i..]);
                rest = "";
            }
        }
    }
    out.push_str(rest);
    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

// ---- the engine

/// What runs the model. `Whisper` is the real one; the tests use a fake.
pub trait Backend: Send + Sync + 'static {
    type Model: Send;
    fn load(path: &Path) -> Result<Self::Model, String>;
    fn run(
        model: &mut Self::Model,
        pcm: &[i16],
        lang: Option<&str>,
        prompt: Option<&str>,
    ) -> Result<Transcript, String>;
}

struct Slot<B: Backend> {
    loaded: Option<(PathBuf, B::Model)>,
    last_used: Instant,
}

/// One loaded model, loaded on first use and dropped after `idle`; requests
/// run one at a time, and at most `MAX_QUEUED` wait their turn.
pub struct Engine<B: Backend> {
    slot: Mutex<Slot<B>>,
    /// Running and waiting.
    in_flight: AtomicUsize,
    idle: Duration,
}

impl<B: Backend> Engine<B> {
    pub fn new(idle: Duration) -> Self {
        Self {
            slot: Mutex::new(Slot {
                loaded: None,
                last_used: Instant::now(),
            }),
            in_flight: AtomicUsize::new(0),
            idle,
        }
    }

    /// Blocks until its turn and until done: call it off the UI thread.
    pub fn transcribe(
        &self,
        model_path: &Path,
        pcm: &[i16],
        lang: Option<&str>,
        prompt: Option<&str>,
    ) -> Result<Transcript, String> {
        if pcm.is_empty() {
            return Err(NO_AUDIO.into());
        }
        if pcm.len() * 2 > MAX_PCM_BYTES {
            return Err(TOO_LONG.into());
        }
        let lang = normalize_lang(lang)?;
        if self.in_flight.fetch_add(1, Ordering::SeqCst) > MAX_QUEUED {
            self.in_flight.fetch_sub(1, Ordering::SeqCst);
            return Err(BUSY.into());
        }
        let result = (|| {
            let mut slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
            if !model_path.is_file() {
                return Err(NO_MODEL.to_string());
            }
            if slot.loaded.as_ref().map_or(true, |(p, _)| p != model_path) {
                slot.loaded = None; // free the old one before loading the next
                slot.loaded = Some((model_path.to_path_buf(), B::load(model_path)?));
            }
            let (_, model) = slot.loaded.as_mut().expect("loaded above");
            let prompt = prompt.map(str::trim).filter(|p| !p.is_empty());
            let out = B::run(model, pcm, lang.as_deref(), prompt);
            slot.last_used = Instant::now();
            out
        })();
        self.in_flight.fetch_sub(1, Ordering::SeqCst);
        result
    }

    /// Drop the loaded model now (after it is deleted, or to free memory).
    pub fn unload(&self) {
        self.slot.lock().unwrap_or_else(|e| e.into_inner()).loaded = None;
    }

    /// Drop the loaded model if it has been idle long enough and nothing is running.
    pub fn sweep(&self) -> bool {
        let Ok(mut slot) = self.slot.try_lock() else {
            return false;
        };
        if slot.loaded.is_some() && slot.last_used.elapsed() >= self.idle {
            slot.loaded = None;
            return true;
        }
        false
    }

    pub fn loaded(&self) -> Option<PathBuf> {
        let slot = self.slot.lock().unwrap_or_else(|e| e.into_inner());
        slot.loaded.as_ref().map(|(p, _)| p.clone())
    }
}

pub struct Whisper;

impl Backend for Whisper {
    type Model = whisper_rs::WhisperContext;

    fn load(path: &Path) -> Result<Self::Model, String> {
        whisper_rs::WhisperContext::new_with_params(
            path,
            whisper_rs::WhisperContextParameters::default(),
        )
        .map_err(|e| format!("Could not load the speech model: {e}"))
    }

    fn run(
        ctx: &mut Self::Model,
        pcm: &[i16],
        lang: Option<&str>,
        prompt: Option<&str>,
    ) -> Result<Transcript, String> {
        use whisper_rs::{FullParams, SamplingStrategy};
        let fail = |e: whisper_rs::WhisperError| format!("Could not transcribe: {e}");
        // an English-only model hears everything as English
        let multilingual = ctx.is_multilingual();
        let lang = if multilingual { lang } else { Some("en") };
        if let Some(l) = lang {
            if whisper_rs::get_lang_id(l).is_none() {
                return Err(format!("Not a language Whisper knows: {l}"));
            }
        }
        // Whisper wants at least a second: pad with silence
        let mut samples = vec![0f32; pcm.len().max(SAMPLE_RATE)];
        for (to, from) in samples.iter_mut().zip(pcm) {
            *to = f32::from(*from) / 32768.0;
        }
        let mut state = ctx.create_state().map_err(fail)?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some(lang.unwrap_or("auto")));
        if let Some(p) = prompt {
            params.set_initial_prompt(&p.chars().take(400).collect::<String>());
        }
        let threads = std::thread::available_parallelism().map_or(4, |n| n.get().min(8));
        params.set_n_threads(threads as i32);
        params.set_translate(false);
        params.set_no_context(true);
        params.set_print_special(false);
        params.set_print_progress(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        state.full(params, &samples).map_err(fail)?;
        let text = state
            .as_iter()
            .map(|s| s.to_str_lossy().map(|t| t.into_owned()))
            .collect::<Result<Vec<_>, _>>()
            .map_err(fail)?
            .join(" ");
        let detected = whisper_rs::get_lang_str(state.full_lang_id_from_state());
        Ok(Transcript {
            text: clean_text(&text),
            lang: lang.or(detected).unwrap_or("en").to_string(),
        })
    }
}

fn engine() -> &'static Engine<Whisper> {
    static ENGINE: OnceLock<Engine<Whisper>> = OnceLock::new();
    ENGINE.get_or_init(|| {
        // A thread that drops the model once it has been idle for a while.
        let _ = std::thread::Builder::new()
            .name("speech-idle".into())
            .spawn(|| loop {
                std::thread::sleep(Duration::from_secs(20));
                engine().sweep();
            });
        Engine::new(IDLE)
    })
}

/// Transcribe up to 30 s of 16 kHz mono speech with the model file at
/// `model_path`. `lang`: a code ("en", "pt-BR") or none/"auto" to detect.
/// `prompt` hints at names and jargon. One model stays loaded (loaded on first
/// use, dropped after 5 idle minutes); calls run one at a time and a fifth
/// waiting one is refused with `BUSY`. It blocks: call it off the UI thread.
pub fn transcribe(
    model_path: &Path,
    pcm: &[i16],
    lang: Option<&str>,
    prompt: Option<&str>,
) -> Result<Transcript, String> {
    engine().transcribe(model_path, pcm, lang, prompt)
}

/// Drop the loaded model (call it before deleting the model's file).
pub fn unload() {
    engine().unload();
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha2::{Digest, Sha256};
    use std::{
        io::Cursor,
        sync::{atomic::AtomicU32, Arc},
    };

    fn scratch() -> PathBuf {
        let dir =
            std::env::temp_dir().join(format!("tinker-speech-{}", crate::soundfonts::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    /// A model of `len` bytes with a made-up entry for it.
    fn fake(len: usize) -> (Vec<u8>, Entry) {
        let bytes: Vec<u8> = (0..len).map(|i| (i * 7 % 251) as u8).collect();
        let entry = Entry {
            id: "fake".into(),
            name: "Fake".into(),
            size: len as u64,
            url: "https://example.org/fake.bin".into(),
            sha256: crate::soundfonts::hex(&Sha256::digest(&bytes)),
            license: "MIT".into(),
            languages: "en".into(),
            ..Default::default()
        };
        (bytes, entry)
    }

    /// A server of ranges over `bytes`: honors `Range` unless `ranges` is false.
    fn server(
        bytes: Vec<u8>,
        ranges: bool,
        asked: Arc<Mutex<Vec<u64>>>,
    ) -> impl FnMut(&str, u64) -> Result<Reply, String> {
        move |_, from| {
            asked.lock().unwrap().push(from);
            if ranges && from > 0 {
                let total = bytes.len() as u64;
                if from >= total {
                    return Ok(Reply {
                        status: 416,
                        content_range: None,
                        body: Box::new(Cursor::new(vec![])),
                    });
                }
                Ok(Reply {
                    status: 206,
                    content_range: Some(format!("bytes {from}-{}/{total}", total - 1)),
                    body: Box::new(Cursor::new(bytes[from as usize..].to_vec())),
                })
            } else {
                Ok(Reply {
                    status: 200,
                    content_range: None,
                    body: Box::new(Cursor::new(bytes.clone())),
                })
            }
        }
    }

    #[test]
    fn the_catalog_reads_and_every_entry_is_pinned() {
        let list = catalog();
        assert!(list.len() >= 5);
        for e in list {
            assert!(valid_id(&e.id), "{}", e.id);
            assert!(
                e.size > 1_000_000 && !e.name.is_empty() && !e.license.is_empty(),
                "{}",
                e.id
            );
            assert!(
                matches!(e.languages.as_str(), "multilingual" | "en"),
                "{}",
                e.id
            );
            assert_eq!(e.sha256.len(), 64, "{}", e.id);
            assert!(e.sha256.bytes().all(|b| b.is_ascii_hexdigit()), "{}", e.id);
            // pinned to a commit of the Hugging Face repo, never a branch
            let rest = e
                .url
                .strip_prefix("https://huggingface.co/ggerganov/whisper.cpp/resolve/")
                .unwrap_or_else(|| panic!("{}: {}", e.id, e.url));
            let (commit, file) = rest.split_once('/').unwrap();
            assert!(
                commit.len() == 40 && commit.bytes().all(|b| b.is_ascii_hexdigit()),
                "{}",
                e.id
            );
            assert!(file.ends_with(".bin") && !file.contains('/'), "{}", e.id);
        }
        let mut ids: Vec<_> = list.iter().map(|e| e.id.as_str()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
    }

    /// Nothing is shipped: no model file in the repository, none embedded in the build.
    #[test]
    fn no_model_is_in_the_repository_or_embedded() {
        fn walk(needle: &str, dir: &Path, found: &mut Vec<PathBuf>, embedded: &mut Vec<PathBuf>) {
            for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
                let path = e.path();
                let name = e.file_name().to_string_lossy().to_string();
                if path.is_dir() {
                    if !matches!(
                        name.as_str(),
                        "target" | ".git" | "node_modules" | "build" | "Pods"
                    ) {
                        walk(needle, &path, found, embedded);
                    }
                } else if name.ends_with(".gguf")
                    || name.starts_with("ggml-") && name.ends_with(".bin")
                {
                    found.push(path);
                } else if name.ends_with(".rs") && path.to_string_lossy().contains("/src") {
                    let text = std::fs::read_to_string(&path).unwrap_or_default();
                    if text.lines().any(|l| {
                        let l = l.trim_start();
                        !l.starts_with("//")
                            && l.contains(needle)
                            && (l.contains("ggml") || l.contains("whisper") || l.contains(".bin\""))
                    }) {
                        embedded.push(path);
                    }
                }
            }
        }
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
        let needle = ["include", "_bytes!"].concat();
        let (mut found, mut embedded) = (vec![], vec![]);
        walk(&needle, root, &mut found, &mut embedded);
        assert!(found.is_empty(), "model files in the repository: {found:?}");
        assert!(embedded.is_empty(), "models embedded: {embedded:?}");
        // and nothing in the catalog's folder but the catalog
        let names: Vec<_> = std::fs::read_dir(root.join("core/speech"))
            .unwrap()
            .flatten()
            .map(|e| e.file_name().to_string_lossy().to_string())
            .collect();
        let mut names = names;
        names.sort();
        assert_eq!(names, ["catalog.toml", "voices.toml"]);
    }

    #[test]
    fn decodes_pcm_and_enforces_the_limits() {
        assert_eq!(
            pcm_from_le_bytes(&[1, 0, 0xff, 0xff, 0, 0x80]).unwrap(),
            [1, -1, i16::MIN]
        );
        assert_eq!(pcm_from_le_bytes(&[]), Err(NO_AUDIO.into()));
        assert_eq!(pcm_from_le_bytes(&[1, 2, 3]), Err(BAD_PCM.into()));
        assert!(pcm_from_le_bytes(&vec![0; MAX_PCM_BYTES]).is_ok());
        assert_eq!(
            pcm_from_le_bytes(&vec![0; MAX_PCM_BYTES + 2]),
            Err(TOO_LONG.into())
        );
        assert_eq!(MAX_PCM_BYTES, 960_000);

        use base64::Engine as _;
        let b64 = base64::engine::general_purpose::STANDARD.encode([5u8, 0, 6, 0]);
        assert_eq!(pcm_from_base64(&b64).unwrap(), [5, 6]);
        assert_eq!(pcm_from_base64("not base64!!"), Err(BAD_PCM.into()));
        let long = base64::engine::general_purpose::STANDARD.encode(vec![0u8; MAX_PCM_BYTES + 2]);
        assert_eq!(pcm_from_base64(&long), Err(TOO_LONG.into()));
        assert_eq!(
            pcm_from_base64(&"A".repeat(MAX_PCM_BYTES / 3 * 4 + 100)),
            Err(TOO_LONG.into())
        );
    }

    #[test]
    fn languages_are_normalized() {
        assert_eq!(normalize_lang(None), Ok(None));
        assert_eq!(normalize_lang(Some("")), Ok(None));
        assert_eq!(normalize_lang(Some(" Auto ")), Ok(None));
        assert_eq!(normalize_lang(Some("pt-BR")), Ok(Some("pt".into())));
        assert_eq!(normalize_lang(Some("EN")), Ok(Some("en".into())));
        assert!(normalize_lang(Some("english!")).is_err());
        assert!(normalize_lang(Some("1")).is_err());
    }

    #[test]
    fn silence_markers_are_not_text() {
        assert_eq!(clean_text(" [BLANK_AUDIO]"), "");
        assert_eq!(clean_text(" Hello  [BLANK_AUDIO] world "), "Hello world");
        assert_eq!(clean_text("a [Music] b [x"), "a [Music] b [x");
    }

    #[test]
    fn ids_cannot_leave_the_folder() {
        let models = Models::new(scratch());
        for bad in ["", "../x", "a/b", "A", "x.bin"] {
            assert!(!valid_id(bad), "{bad}");
            assert!(models.path(bad).is_none());
        }
        assert!(models.delete("../library").is_ok());
    }

    #[test]
    fn chosen_installed_current_and_status() {
        let dir = scratch();
        let models = Models::new(&dir);
        let first = catalog()[0].id.clone();
        let second = catalog()[1].id.clone();
        let st = models.status(None);
        assert!(!st.ready && st.model.is_none() && st.models.len() == catalog().len());
        assert!(st.models.iter().all(|m| !m.installed));
        // chosen but not installed: nothing is current
        assert_eq!(models.current_id(Some(&first)), None);
        assert_eq!(models.chosen_after_install(None, &first), first);

        std::fs::write(models.file(&first), b"x").unwrap();
        std::fs::write(models.file(&second), b"yy").unwrap();
        std::fs::write(models.file("not-in-catalog"), b"z").unwrap();
        assert!(models.is_installed(&first) && !models.is_installed("not-in-catalog"));
        assert_eq!(models.current_id(Some(&second)), Some(second.clone()));
        // the first install selects itself; a later one keeps the choice
        assert_eq!(models.chosen_after_install(Some(&first), &second), first);
        assert_eq!(models.chosen_after_install(None, &second), second);
        let st = models.status(Some(&second));
        assert!(st.ready && st.model.as_deref() == Some(second.as_str()));
        assert_eq!(st.models.iter().filter(|m| m.installed).count(), 2);
        let json = serde_json::to_value(&st).unwrap();
        assert_eq!(json["models"][0]["languages"], "multilingual");
        let list = models.list(Some(&second));
        assert_eq!(list.iter().filter(|m| m.current).count(), 1);
        assert!(list.iter().find(|m| m.entry.id == second).unwrap().current);

        std::fs::write(models.part("whisper-small"), b"abc").unwrap();
        assert_eq!(models.disk_used(), 1 + 2 + 1 + 3);
        assert_eq!(
            models
                .list(None)
                .iter()
                .find(|m| m.entry.id == "whisper-small")
                .unwrap()
                .partial,
            3
        );
        models.delete(&first).unwrap();
        models.delete("whisper-small").unwrap();
        assert!(!models.is_installed(&first) && models.partial("whisper-small") == 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn hash_and_size_are_verified() {
        let dir = scratch();
        let models = Models::new(&dir);
        let (bytes, entry) = fake(5000);
        std::fs::write(models.part("fake"), &bytes).unwrap();
        models.finish(&entry).unwrap();
        assert!(models.file("fake").is_file() && !models.part("fake").exists());

        // one byte off, or one byte short: refused, and nothing is kept
        let mut bad = bytes.clone();
        bad[10] ^= 1;
        std::fs::write(models.part("fake"), &bad).unwrap();
        assert_eq!(models.finish(&entry), Err(CHANGED.into()));
        assert!(!models.part("fake").exists());
        std::fs::write(models.part("fake"), &bytes[..4999]).unwrap();
        assert_eq!(models.finish(&entry), Err(CHANGED.into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn replies_to_a_range_request_are_understood() {
        let (_, e) = fake(1000);
        let plan = |offset, status, cr: Option<&str>| Models::plan(&e, offset, status, cr);
        assert_eq!(Models::range_header(0), None);
        assert_eq!(Models::range_header(300).as_deref(), Some("bytes=300-"));
        assert_eq!(plan(0, 200, None), Ok(Plan::Fresh));
        assert_eq!(plan(300, 206, Some("bytes 300-999/1000")), Ok(Plan::Append));
        assert_eq!(plan(300, 206, Some("bytes 300-999/*")), Ok(Plan::Append));
        // from somewhere else, or of a file of another size
        assert_eq!(plan(300, 206, Some("bytes 0-999/1000")), Ok(Plan::Restart));
        assert_eq!(
            plan(300, 206, Some("bytes 300-1999/2000")),
            Ok(Plan::Restart)
        );
        assert!(plan(300, 206, None).is_err());
        assert_eq!(plan(300, 200, None), Ok(Plan::Fresh));
        assert_eq!(plan(1000, 416, None), Ok(Plan::Complete));
        assert_eq!(plan(300, 416, None), Ok(Plan::Restart));
        assert!(plan(0, 404, None).unwrap_err().contains("404"));
        assert!(plan(300, 503, None).is_err());
        assert_eq!(parse_content_range("bytes 5-9/10"), Some((5, Some(10))));
        assert_eq!(parse_content_range("items 5-9/10"), None);
    }

    #[test]
    fn a_download_resumes_where_it_stopped() {
        let dir = scratch();
        let models = Models::new(&dir);
        let (bytes, entry) = fake(300_000);
        let asked = Arc::new(Mutex::new(vec![]));
        // a first try cancelled part-way through: the partial file stays
        let cancel = AtomicBool::new(false);
        let r = models.download(
            &entry,
            &mut server(bytes.clone(), true, asked.clone()),
            &cancel,
            &mut |d, _| {
                if d > 100_000 {
                    cancel.store(true, Ordering::Relaxed);
                }
            },
        );
        assert_eq!(r, Err(CANCELLED.into()));
        let kept = models.partial("fake");
        assert!(kept > 100_000 && kept < 300_000, "{kept}");
        assert!(!models.is_installed("fake"));

        // the second asks for the rest only
        let mut seen = vec![];
        let mut server2 = server(bytes.clone(), true, asked.clone());
        models
            .download(
                &entry,
                &mut server2,
                &AtomicBool::new(false),
                &mut |d, t| seen.push((d, t)),
            )
            .unwrap();
        assert_eq!(*asked.lock().unwrap(), [0, kept]);
        assert_eq!(std::fs::read(models.file("fake")).unwrap(), bytes);
        assert_eq!(seen.first(), Some(&(kept, 300_000)));
        assert_eq!(seen.last(), Some(&(300_000, 300_000)));
        assert!(!models.part("fake").exists());

        // a server that ignores Range: start over, still correct
        models.delete("fake").unwrap();
        std::fs::write(models.part("fake"), &bytes[..1000]).unwrap();
        asked.lock().unwrap().clear();
        models
            .download(
                &entry,
                &mut server(bytes.clone(), false, asked.clone()),
                &AtomicBool::new(false),
                &mut |_, _| {},
            )
            .unwrap();
        assert_eq!(*asked.lock().unwrap(), [1000]);
        assert_eq!(std::fs::read(models.file("fake")).unwrap(), bytes);

        // a partial file from a different file: the checksum catches it and nothing is kept
        models.delete("fake").unwrap();
        let mut other = bytes[..2000].to_vec();
        other[5] ^= 0xff;
        std::fs::write(models.part("fake"), &other).unwrap();
        let r = models.download(
            &entry,
            &mut server(bytes.clone(), true, asked.clone()),
            &AtomicBool::new(false),
            &mut |_, _| {},
        );
        assert_eq!(r, Err(CHANGED.into()));
        assert!(!models.part("fake").exists() && !models.is_installed("fake"));

        // a connection that drops: kept, then finished by the next try
        let cut = bytes[..150_000].to_vec();
        let r = models.download(
            &entry,
            &mut server(cut, false, asked.clone()),
            &AtomicBool::new(false),
            &mut |_, _| {},
        );
        assert!(r.unwrap_err().contains("ended after 150000"));
        assert_eq!(models.partial("fake"), 150_000);
        models
            .download(
                &entry,
                &mut server(bytes.clone(), true, asked.clone()),
                &AtomicBool::new(false),
                &mut |_, _| {},
            )
            .unwrap();
        assert_eq!(std::fs::read(models.file("fake")).unwrap(), bytes);

        // a server that sends more than the catalog says
        models.delete("fake").unwrap();
        let mut longer = bytes.clone();
        longer.push(0);
        let r = models.download(
            &entry,
            &mut server(longer, false, asked.clone()),
            &AtomicBool::new(false),
            &mut |_, _| {},
        );
        assert_eq!(r, Err(CHANGED.into()));
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A backend that only counts, to test the engine's rules without a model.
    struct Fake;
    static LOADS: AtomicU32 = AtomicU32::new(0);
    impl Backend for Fake {
        type Model = String;
        fn load(path: &Path) -> Result<String, String> {
            LOADS.fetch_add(1, Ordering::SeqCst);
            Ok(path.display().to_string())
        }
        fn run(
            m: &mut String,
            pcm: &[i16],
            lang: Option<&str>,
            prompt: Option<&str>,
        ) -> Result<Transcript, String> {
            std::thread::sleep(Duration::from_millis(150));
            Ok(Transcript {
                text: format!("{} samples, prompt {:?}", pcm.len(), prompt),
                lang: lang.unwrap_or("en").to_string() + if m.is_empty() { "?" } else { "" },
            })
        }
    }

    #[test]
    fn the_engine_loads_lazily_serializes_queues_and_drops_the_idle_model() {
        let dir = scratch();
        let (a, b) = (dir.join("a.bin"), dir.join("b.bin"));
        std::fs::write(&a, b"a").unwrap();
        std::fs::write(&b, b"b").unwrap();
        let engine = Arc::new(Engine::<Fake>::new(Duration::from_millis(50)));
        assert!(engine.loaded().is_none());
        let pcm = vec![0i16; 1600];

        assert_eq!(
            engine.transcribe(&dir.join("gone.bin"), &pcm, None, None),
            Err(NO_MODEL.into())
        );
        assert_eq!(engine.transcribe(&a, &[], None, None), Err(NO_AUDIO.into()));
        assert_eq!(
            engine.transcribe(&a, &vec![0; MAX_PCM_BYTES / 2 + 1], None, None),
            Err(TOO_LONG.into())
        );
        assert!(engine.transcribe(&a, &pcm, Some("nope!!"), None).is_err());
        assert_eq!(
            LOADS.load(Ordering::SeqCst),
            0,
            "nothing loads before a valid request"
        );

        let t = engine
            .transcribe(&a, &pcm, Some("pt-BR"), Some("  "))
            .unwrap();
        assert_eq!(
            (t.lang.as_str(), t.text.as_str()),
            ("pt", "1600 samples, prompt None")
        );
        engine.transcribe(&a, &pcm, None, Some("Tinker")).unwrap();
        assert_eq!(LOADS.load(Ordering::SeqCst), 1, "the model stays loaded");
        engine.transcribe(&b, &pcm, None, None).unwrap();
        assert_eq!(LOADS.load(Ordering::SeqCst), 2, "another model replaces it");
        assert_eq!(engine.loaded(), Some(b.clone()));

        // idle: dropped by the sweep, loaded again on the next use
        assert!(!engine.sweep());
        std::thread::sleep(Duration::from_millis(80));
        assert!(engine.sweep() && engine.loaded().is_none());
        engine.transcribe(&b, &pcm, None, None).unwrap();
        assert_eq!(LOADS.load(Ordering::SeqCst), 3);
        engine.unload();
        assert!(engine.loaded().is_none());

        // one runs, four wait, the rest are refused
        let results: Vec<_> = (0..8)
            .map(|_| {
                let (engine, a, pcm) = (engine.clone(), a.clone(), pcm.clone());
                let h = std::thread::spawn(move || engine.transcribe(&a, &pcm, None, None));
                std::thread::sleep(Duration::from_millis(10));
                h
            })
            .collect::<Vec<_>>()
            .into_iter()
            .map(|h| h.join().unwrap())
            .collect();
        let busy = results.iter().filter(|r| **r == Err(BUSY.into())).count();
        assert_eq!(results.iter().filter(|r| r.is_ok()).count(), 1 + MAX_QUEUED);
        assert_eq!(busy, 8 - 1 - MAX_QUEUED);
        assert_eq!(engine.in_flight.load(Ordering::SeqCst), 0);
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// With a real model: `SPEECH_TEST_MODEL=<ggml file> SPEECH_TEST_PCM=<16 kHz mono s16le>
    /// cargo test -p tinker-core --features speech -- --ignored real_model` (neither is in the repository).
    #[test]
    #[ignore]
    fn transcribes_with_a_real_model() {
        let (Ok(model), Ok(pcm)) = (
            std::env::var("SPEECH_TEST_MODEL"),
            std::env::var("SPEECH_TEST_PCM"),
        ) else {
            return;
        };
        let pcm = pcm_from_le_bytes(&std::fs::read(pcm).unwrap()).unwrap();
        let t = transcribe(Path::new(&model), &pcm, None, Some("Tinker")).unwrap();
        println!("{t:?}");
        assert!(t.text.to_lowercase().contains("hello"), "{t:?}");
        assert_eq!(t.lang, "en");
        let again = transcribe(Path::new(&model), &pcm, Some("en"), None).unwrap();
        assert_eq!(again.lang, "en");
        unload();
    }

    /// The start of a whisper.cpp model with this vocabulary, and some more bytes.
    fn ggml(vocab: u32) -> Vec<u8> {
        let mut bytes = 0x6767_6d6cu32.to_le_bytes().to_vec();
        bytes.extend(vocab.to_le_bytes());
        bytes.extend((0..5000u32).map(|i| (i % 251) as u8));
        bytes
    }

    #[test]
    fn whisper_files_are_told_by_their_header() {
        assert_eq!(whisper_vocab(&ggml(51864)), Some(51864));
        assert_eq!(whisper_vocab(b"lmgg"), None);
        assert_eq!(whisper_vocab(b"<!DOCTYPE html>"), None);
        assert_eq!(whisper_vocab(b"GGUF\x03\0\0\0"), None);
        assert_eq!(
            huggingface_file("https://huggingface.co/a/b/blob/main/ggml-x.bin"),
            "https://huggingface.co/a/b/resolve/main/ggml-x.bin"
        );
        let other = "https://example.org/blob/x.bin";
        assert_eq!(huggingface_file(other), other);
    }

    #[test]
    fn models_added_from_a_file_are_checked_listed_and_removed() {
        let tmp = scratch();
        let models = Models::new(tmp.join("speech"));
        let src = tmp.join("ggml-medium.en.bin");
        std::fs::write(&src, ggml(51864)).unwrap();
        let entry = models.import(&src).unwrap();
        assert!(entry.id.starts_with("added-") && valid_id(&entry.id));
        assert_eq!(
            (entry.name.as_str(), entry.languages.as_str()),
            ("ggml-medium.en", "en")
        );
        assert_eq!(entry.size, ggml(51864).len() as u64);
        assert!(models.is_installed(&entry.id) && !models.part(&entry.id).exists());
        assert_eq!(std::fs::read(models.file(&entry.id)).unwrap(), ggml(51864));
        let listed = models.list(Some(&entry.id));
        let mine = listed.iter().find(|m| m.entry.id == entry.id).unwrap();
        assert!(mine.added && mine.installed && mine.current);
        assert!(
            listed.iter().filter(|m| m.added).count() == 1 && listed.len() == catalog().len() + 1
        );
        assert!(models.status(None).models.iter().any(|m| m.id == entry.id));

        // not a model: refused, and nothing is kept
        let html = tmp.join("page.bin");
        std::fs::write(&html, "<!DOCTYPE html><html>a page, not a model</html>").unwrap();
        assert_eq!(models.import(&html).unwrap_err(), NOT_WHISPER);
        assert_eq!(models.added().len(), 1);
        assert_eq!(
            std::fs::read_dir(models.dir()).unwrap().count(),
            2,
            "the model and added.json"
        );

        models.delete(&entry.id).unwrap();
        assert!(models.added().is_empty() && models.find(&entry.id).is_none());
        assert!(!models.file(&entry.id).exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }

    #[test]
    fn a_model_added_from_a_link_learns_its_size_when_it_comes() {
        let tmp = scratch();
        let models = Models::new(&tmp);
        assert!(models.add_link("ftp://example.org/x.bin").is_err());
        assert!(models.add_link("https://").is_err());
        let url = "https://huggingface.co/someone/whisper/blob/main/ggml-large-v3-q5_0.bin";
        let entry = models.add_link(url).unwrap();
        assert_eq!(entry.url, url.replace("/blob/", "/resolve/"));
        assert_eq!((entry.name.as_str(), entry.size), ("ggml-large-v3-q5 0", 0));
        assert_eq!(
            models.add_link(url).unwrap().id,
            entry.id,
            "the same link, the same model"
        );
        let listed = models.list(None);
        let row = listed.iter().find(|m| m.entry.id == entry.id).unwrap();
        assert!(row.added && !row.installed);

        let bytes = ggml(51866);
        let asked = Arc::new(Mutex::new(vec![]));
        let mut totals = vec![];
        models
            .download(
                &entry,
                &mut server(bytes.clone(), true, asked.clone()),
                &AtomicBool::new(false),
                &mut |_, t| totals.push(t),
            )
            .unwrap();
        assert!(
            totals.iter().all(|&t| t == 0),
            "no size to tell: {totals:?}"
        );
        let got = models.find(&entry.id).unwrap();
        assert_eq!(
            (got.size, got.languages.as_str()),
            (bytes.len() as u64, "multilingual")
        );
        assert!(models.is_installed(&entry.id));

        // a link to a page instead of a model leaves the list
        let page = models.add_link("https://example.org/model").unwrap();
        let r = models.download(
            &page,
            &mut server(b"<html>sign in</html>".to_vec(), true, asked),
            &AtomicBool::new(false),
            &mut |_, _| {},
        );
        assert_eq!(r, Err(NOT_WHISPER.into()));
        assert!(models.find(&page.id).is_none() && !models.part(&page.id).exists());
        let _ = std::fs::remove_dir_all(&tmp);
    }
}
