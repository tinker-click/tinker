//! SoundFonts on iOS: the fonts `tk.synth` plays, kept in a folder on the device
//! (`tinker_core::soundfonts`, the desktop's own code). The app downloads a font
//! to a temporary file, hands it over to be checked and put in place, and keeps
//! which font is current; the engine knows the catalog and the folder.

use crate::{failed, CoreError};
use tinker_core::soundfonts::{self as sf, Entry, Kind, Soundfonts};

/// A font as the SoundFonts screen shows it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SoundFontInfo {
    pub id: String,
    pub name: String,
    pub author: String,
    pub about: String,
    /// Bytes; for an added font, known once it is downloaded (0 before).
    pub size: u64,
    /// Where it is downloaded from (none for the built-in font or one added from a file).
    pub url: Option<String>,
    pub license: String,
    pub license_url: Option<String>,
    pub homepage: Option<String>,
    /// `builtin`, `curated` or `added`.
    pub kind: String,
    pub downloaded: bool,
    pub current: bool,
}

fn info(entry: Entry, kind: Kind, downloaded: bool, current: bool) -> SoundFontInfo {
    SoundFontInfo {
        id: entry.id,
        name: entry.name,
        author: entry.author,
        about: entry.about,
        size: entry.size,
        url: entry.url,
        license: entry.license,
        license_url: entry.license_url,
        homepage: entry.homepage,
        kind: match kind {
            Kind::Builtin => "builtin",
            Kind::Curated => "curated",
            Kind::Added => "added",
        }
        .into(),
        downloaded,
        current,
    }
}

#[derive(uniffi::Object)]
pub struct SoundFontShelf {
    fonts: Soundfonts,
}

#[uniffi::export]
impl SoundFontShelf {
    /// The fonts kept in the folder `dir` (made when a font arrives).
    #[uniffi::constructor]
    pub fn open(dir: String) -> Self {
        Self {
            fonts: Soundfonts::new(dir),
        }
    }

    /// The built-in font, the catalog's and the ones added, with which is current
    /// (`chosen` while it is downloaded, else the built-in one).
    pub fn list(&self, chosen: Option<String>) -> Vec<SoundFontInfo> {
        self.fonts
            .list(chosen.as_deref())
            .into_iter()
            .map(|f| info(f.entry, f.kind, f.downloaded, f.current))
            .collect()
    }

    /// The font apps play.
    pub fn current(&self, chosen: Option<String>) -> SoundFontInfo {
        let id = self.fonts.current_id(chosen.as_deref());
        let (entry, kind) = self
            .fonts
            .find(&id)
            .unwrap_or((sf::builtin(), Kind::Builtin));
        info(entry, kind, true, true)
    }

    /// Whether `id` is a font that is downloaded (the built-in one always is).
    pub fn is_downloaded(&self, id: String) -> bool {
        self.fonts.is_downloaded(&id)
    }

    /// Where a downloaded font's file is; none for the built-in font, which `builtin_bytes` has.
    pub fn file_path(&self, id: String) -> Option<String> {
        (id != sf::BUILTIN_ID && sf::valid_id(&id) && self.fonts.is_downloaded(&id))
            .then(|| self.fonts.file(&id).display().to_string())
    }

    /// Changes whenever the font's file does, so a URL with it can be cached for good.
    pub fn version(&self, id: String) -> String {
        self.fonts.version(&id)
    }

    /// Add a font to download from a link (`http` or `https`); answers its id.
    pub fn add_url(&self, url: String, name: Option<String>) -> Result<String, CoreError> {
        let url = url.trim().to_string();
        let parsed =
            reqwest::Url::parse(&url).map_err(|_| failed(format!("Not a valid address: {url}")))?;
        if !matches!(parsed.scheme(), "http" | "https") {
            return Err(failed("Only http and https addresses can be opened."));
        }
        let mut list = self.fonts.added();
        if let Some(e) = list.iter().find(|e| e.url.as_deref() == Some(url.as_str())) {
            return Ok(e.id.clone());
        }
        let id = sf::new_id();
        let name = name
            .map(|n| n.trim().chars().take(80).collect::<String>())
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| sf::name_from(parsed.path()));
        list.push(Entry {
            id: id.clone(),
            name,
            homepage: Some(format!(
                "{}://{}",
                parsed.scheme(),
                parsed.host_str().unwrap_or_default()
            )),
            url: Some(url),
            ..Default::default()
        });
        self.fonts.save_added(&list).map_err(failed)?;
        Ok(id)
    }

    /// Add a font from a file (`.sf2`, `.sf3`, `.dls` or a zip holding one); answers its id.
    pub fn add_file(&self, path: String) -> Result<String, CoreError> {
        let id = sf::new_id();
        let size = self.fonts.install(path.as_ref(), &id).map_err(failed)?;
        let mut list = self.fonts.added();
        list.push(Entry {
            id: id.clone(),
            name: sf::name_from(&path),
            size,
            ..Default::default()
        });
        self.fonts.save_added(&list).map_err(failed)?;
        Ok(id)
    }

    /// A download of font `id` is in `path`: check it against the size and checksum the
    /// catalog pins (a font from a link has none) and put it in place.
    pub fn install_download(&self, id: String, path: String) -> Result<(), CoreError> {
        let (entry, kind) = self
            .fonts
            .find(&id)
            .ok_or_else(|| failed("No SoundFont by that name."))?;
        if kind == Kind::Builtin {
            return Err(failed("The built-in SoundFont is always there."));
        }
        if let (Kind::Curated, Some(sha)) = (kind, entry.sha256.as_deref()) {
            sf::check_file(path.as_ref(), entry.size, sha).map_err(failed)?;
        }
        let size = self.fonts.install(path.as_ref(), &id).map_err(failed)?;
        if kind == Kind::Added {
            let mut list = self.fonts.added();
            if let Some(e) = list.iter_mut().find(|e| e.id == id) {
                e.size = size;
            }
            self.fonts.save_added(&list).map_err(failed)?;
        }
        Ok(())
    }

    /// Delete a downloaded font's file; one the person added leaves the list as well.
    pub fn delete(&self, id: String) -> Result<(), CoreError> {
        let (_, kind) = self
            .fonts
            .find(&id)
            .ok_or_else(|| failed("No SoundFont by that name."))?;
        if kind == Kind::Builtin {
            return Err(failed("The built-in SoundFont cannot be deleted."));
        }
        self.fonts.remove_file(&id).map_err(failed)?;
        if kind == Kind::Added {
            let mut list = self.fonts.added();
            list.retain(|e| e.id != id);
            self.fonts.save_added(&list).map_err(failed)?;
        }
        Ok(())
    }
}

/// The built-in font, which is inside the app.
#[uniffi::export]
pub fn builtin_soundfont() -> Vec<u8> {
    sf::BUILTIN.to_vec()
}

/// The built-in font's id.
#[uniffi::export]
pub fn builtin_soundfont_id() -> String {
    sf::BUILTIN_ID.to_string()
}

/// Whether the bytes begin like a SoundFont, a DLS bank or a zip (what `add_file` accepts).
#[uniffi::export]
pub fn looks_like_soundfont(head: Vec<u8>) -> bool {
    sf::sniff(&head).is_some()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn adds_installs_and_deletes() {
        let dir = std::env::temp_dir().join(format!("tinker-shelf-{}", sf::new_id()));
        let shelf = SoundFontShelf::open(dir.join("fonts").display().to_string());
        assert!(shelf
            .list(None)
            .iter()
            .any(|f| f.id == sf::BUILTIN_ID && f.current));
        assert!(shelf.add_url("ftp://x.org/a.sf2".into(), None).is_err());
        let id = shelf
            .add_url("https://x.org/f/My_Font.sf2".into(), None)
            .unwrap();
        assert_eq!(
            shelf
                .add_url("https://x.org/f/My_Font.sf2".into(), None)
                .unwrap(),
            id
        );
        let fonts = shelf.list(None);
        assert_eq!(fonts.iter().find(|f| f.id == id).unwrap().name, "My Font");
        assert!(!shelf.is_downloaded(id.clone()));
        std::fs::create_dir_all(&dir).unwrap();
        let download = dir.join("download");
        std::fs::write(&download, sf::BUILTIN).unwrap();
        shelf
            .install_download(id.clone(), download.display().to_string())
            .unwrap();
        assert!(shelf.file_path(id.clone()).is_some());
        assert_eq!(shelf.current(Some(id.clone())).id, id);
        assert_eq!(
            shelf.list(None).iter().find(|f| f.id == id).unwrap().size,
            sf::BUILTIN.len() as u64
        );
        let other = shelf.add_file(download.display().to_string()).unwrap();
        assert_eq!(
            shelf
                .list(None)
                .iter()
                .filter(|f| f.kind == "added")
                .count(),
            2
        );
        shelf.delete(id.clone()).unwrap();
        shelf.delete(other).unwrap();
        assert_eq!(
            shelf
                .list(Some(id))
                .iter()
                .filter(|f| f.kind == "added")
                .count(),
            0
        );
        assert!(shelf.delete(sf::BUILTIN_ID.into()).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
