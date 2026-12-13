//! SoundFonts: the instruments every app plays through `tk.synth` (see
//! `widget_kit.js`). The catalog, the built-in font and the fonts kept in a
//! folder are `tinker_core::soundfonts`, shared with the iOS app; this is the
//! desktop's part: where the folder is, and downloading. The built-in font
//! ships inside TenKts; the others are downloaded from the links in
//! `core/soundfonts/catalog.toml`, or added by the person from a link or a
//! file. They stay on this device: the files live in `data_dir()/soundfonts`,
//! next to `added.json`, and the current one is `soundfont` in `config.toml`.

use sha2::{Digest, Sha256};
use std::{
    io::Write,
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};
pub use tinker_core::soundfonts::{
    builtin, name_from, new_id, Entry, Font, Kind, BUILTIN, BUILTIN_ID, CANCELLED, NOT_A_FONT,
    TOO_LARGE,
};
use tinker_core::soundfonts::{hex, is_expected, sniff, Soundfonts, CHANGED, MAX_BYTES};

fn fonts() -> Soundfonts {
    Soundfonts::new(dir())
}

pub fn dir() -> PathBuf {
    crate::state::data_dir().join("soundfonts")
}

/// The file of a downloaded font. One name whatever the format: the synth reads the header.
pub fn file(id: &str) -> PathBuf {
    fonts().file(id)
}

pub fn added() -> Vec<Entry> {
    fonts().added()
}

pub fn save_added(list: &[Entry]) -> Result<(), String> {
    fonts().save_added(list)
}

/// The font called `id` and what kind it is.
pub fn find(id: &str) -> Option<(Entry, Kind)> {
    fonts().find(id)
}

pub fn is_downloaded(id: &str) -> bool {
    fonts().is_downloaded(id)
}

/// The font apps play: the chosen one while its file is there, else the built-in one.
pub fn current_id(chosen: Option<&str>) -> String {
    fonts().current_id(chosen)
}

pub fn list(chosen: Option<&str>) -> Vec<Font> {
    fonts().list(chosen)
}

/// The bytes of a font, for the widget scheme.
pub fn bytes(id: &str) -> Option<Vec<u8>> {
    fonts().bytes(id)
}

/// Changes whenever the file does, so a URL with it can be cached for good.
pub fn version(id: &str) -> String {
    fonts().version(id)
}

/// Put `src` (a downloaded or picked file) in place as the font `id`: a font
/// file is copied as it is, a zip gives up its first font. Leaves `src` alone.
pub fn install(src: &Path, id: &str) -> Result<u64, String> {
    fonts().install(src, id)
}

/// Remove a downloaded font's file (the built-in one has none).
pub fn remove_file(id: &str) -> Result<(), String> {
    fonts().remove_file(id)
}

/// Download `url` into the font `id`. `expect` is the catalog's size and
/// SHA-256; `progress(done, total)` is called now and then; setting `cancel`
/// stops it. Answers the font's size.
pub async fn download(
    http: &reqwest::Client,
    id: &str,
    url: &str,
    expect: Option<(u64, &str)>,
    cancel: &AtomicBool,
    progress: impl Fn(u64, Option<u64>),
) -> Result<u64, String> {
    use futures_util::StreamExt;
    let resp = http
        .get(url)
        .send()
        .await
        .and_then(|r| r.error_for_status())
        .map_err(|e| format!("Could not download the SoundFont: {e}"))?;
    let total = resp.content_length().or(expect.map(|(size, _)| size));
    if total.is_some_and(|t| t > MAX_BYTES) {
        return Err(TOO_LARGE.into());
    }
    std::fs::create_dir_all(dir()).map_err(|e| format!("Could not save: {e}"))?;
    let part = file(id).with_extension("part");
    let result = async {
        let mut out = std::fs::File::create(&part).map_err(|e| format!("Could not save: {e}"))?;
        let mut hash = Sha256::new();
        let mut head = Vec::with_capacity(12);
        let mut done = 0u64;
        let mut told = 0u64;
        let mut stream = resp.bytes_stream();
        progress(0, total);
        while let Some(chunk) = stream.next().await {
            if cancel.load(Ordering::Relaxed) {
                return Err(CANCELLED.to_string());
            }
            let chunk = chunk.map_err(|e| format!("Could not download the SoundFont: {e}"))?;
            if head.len() < 12 {
                head.extend(chunk.iter().take(12 - head.len()));
                if head.len() == 12 && sniff(&head).is_none() {
                    return Err(NOT_A_FONT.to_string());
                }
            }
            done += chunk.len() as u64;
            if done > MAX_BYTES {
                return Err(TOO_LARGE.to_string());
            }
            hash.update(&chunk);
            out.write_all(&chunk)
                .map_err(|e| format!("Could not save: {e}"))?;
            if done - told >= 256 * 1024 {
                told = done;
                progress(done, total);
            }
        }
        out.flush().map_err(|e| format!("Could not save: {e}"))?;
        drop(out);
        progress(done, total);
        if let Some((size, sha)) = expect {
            let got = hex(&hash.finalize());
            if !is_expected(done, &got, size, sha) {
                return Err(CHANGED.to_string());
            }
        }
        install(&part, id)
    }
    .await;
    let _ = std::fs::remove_file(&part);
    result
}
