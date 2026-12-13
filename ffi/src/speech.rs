//! Speech models on iOS and Android: the Whisper models apps dictate with
//! (`tinker_core::speech`, the desktop's own code). None ships with the app: the
//! app downloads one from the catalog into a folder on the device, hands it over
//! to be checked, and keeps which model is chosen; the engine knows the catalog,
//! the folder and how to transcribe. The person may add a model of their own,
//! from a link (downloaded like the catalog's) or a file on the device.

use crate::{failed, CoreError};
use tinker_core::speech::{self as sp, Models};

/// A model as the Speech screen shows it.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SpeechModelInfo {
    pub id: String,
    pub name: String,
    pub about: String,
    /// Bytes.
    pub size: u64,
    pub url: String,
    pub license: String,
    /// `multilingual`, or `en` for an English-only model.
    pub languages: String,
    pub installed: bool,
    pub current: bool,
    /// Bytes of an interrupted download kept to resume from (0: none).
    pub partial: u64,
    /// The person added it, from a link (`url` set) or a file (`url` empty);
    /// deleting it takes it off the list. Its `size` is 0 until it has come.
    pub added: bool,
}

/// What dictation answers: the text and the language it was in.
#[derive(Clone, Debug, uniffi::Record)]
pub struct SpeechTranscript {
    pub text: String,
    pub lang: String,
}

#[derive(uniffi::Object)]
pub struct SpeechShelf {
    models: Models,
}

#[uniffi::export]
impl SpeechShelf {
    /// The models kept in the folder `dir` (made when a model arrives).
    #[uniffi::constructor]
    pub fn open(dir: String) -> Self {
        Self {
            models: Models::new(dir),
        }
    }

    /// The catalog, with which models are installed and which is current
    /// (`chosen` while it is installed, else the first installed one).
    pub fn list(&self, chosen: Option<String>) -> Vec<SpeechModelInfo> {
        self.models
            .list(chosen.as_deref())
            .into_iter()
            .map(|m| SpeechModelInfo {
                id: m.entry.id,
                name: m.entry.name,
                about: m.entry.about,
                size: m.entry.size,
                url: m.entry.url,
                license: m.entry.license,
                languages: m.entry.languages,
                installed: m.installed,
                current: m.current,
                partial: m.partial,
                added: m.added,
            })
            .collect()
    }

    /// What a widget's `speech_status` call answers, as JSON.
    pub fn status_json(&self, chosen: Option<String>) -> String {
        serde_json::to_string(&self.models.status(chosen.as_deref())).unwrap_or_default()
    }

    /// The model apps listen with, if one is installed.
    pub fn current_id(&self, chosen: Option<String>) -> Option<String> {
        self.models.current_id(chosen.as_deref())
    }

    /// Which model is chosen once `id` is installed: the one already chosen, else `id`.
    pub fn chosen_after_install(&self, chosen: Option<String>, id: String) -> String {
        self.models.chosen_after_install(chosen.as_deref(), &id)
    }

    pub fn is_installed(&self, id: String) -> bool {
        self.models.is_installed(&id)
    }

    /// Where a download of `id` is kept while it is under way (`<id>.bin.part`): a
    /// download that resumes appends here, from `resume_offset`.
    pub fn part_path(&self, id: String) -> Result<String, CoreError> {
        self.entry(&id)?;
        Ok(self.models.part(&id).display().to_string())
    }

    /// Where to resume downloading `id` from: the bytes already kept, or 0.
    pub fn resume_offset(&self, id: String) -> Result<u64, CoreError> {
        Ok(self.models.resume_offset(&self.entry(&id)?))
    }

    /// The model's address in the catalog (pinned to a commit).
    pub fn url(&self, id: String) -> Result<String, CoreError> {
        Ok(self.entry(&id)?.url)
    }

    /// A finished download is in `part_path`: check its size and checksum against the
    /// catalog (a model the person added: that it is a Whisper model) and put it in
    /// place. A bad file is deleted and the error says so; an added model that is not
    /// a Whisper model leaves the list.
    pub fn finish_part(&self, id: String) -> Result<(), CoreError> {
        self.models.finish(&self.entry(&id)?).map_err(failed)
    }

    /// A whole download of `id` is in the file `path` (from a system downloader): move it
    /// into the folder, check it and put it in place.
    pub fn install_download(&self, id: String, path: String) -> Result<(), CoreError> {
        let entry = self.entry(&id)?;
        std::fs::create_dir_all(self.models.dir()).map_err(|e| failed(e.to_string()))?;
        let part = self.models.part(&id);
        if std::fs::rename(&path, &part).is_err() {
            std::fs::copy(&path, &part).map_err(|e| failed(e.to_string()))?;
            let _ = std::fs::remove_file(&path);
        }
        self.models.finish(&entry).map_err(failed)
    }

    /// Add a model to download from `url` (http or https; a Hugging Face page's
    /// link is taken as its file's): answers its id, to download next. Its size
    /// and languages are learned when it has come. A link already added answers
    /// that model.
    pub fn add_link(&self, url: String) -> Result<String, CoreError> {
        Ok(self.models.add_link(&url).map_err(failed)?.id)
    }

    /// Add the model in the file at `path` (a whisper.cpp `.bin`): copied into the
    /// folder, checked and put in place; answers its id. It blocks while the file is
    /// copied, so call it off the main thread. A file that is not a model is refused
    /// and nothing is kept.
    pub fn import_file(&self, path: String) -> Result<String, CoreError> {
        Ok(self
            .models
            .import(std::path::Path::new(&path))
            .map_err(failed)?
            .id)
    }

    pub fn is_added(&self, id: String) -> bool {
        self.models.is_added(&id)
    }

    /// Throw away the interrupted download of `id`, so the next one starts over.
    pub fn discard_part(&self, id: String) {
        self.models.discard_part(&id);
    }

    /// Delete a model (and what is left of its download); one the person added leaves
    /// the list as well.
    pub fn delete(&self, id: String) -> Result<(), CoreError> {
        sp::unload();
        self.models.delete(&id).map_err(failed)
    }

    /// Bytes the folder holds (models and interrupted downloads).
    pub fn disk_used(&self) -> u64 {
        self.models.disk_used()
    }

    /// Transcribe up to 30 s of speech, 16-bit little-endian mono at 16 kHz, in base64
    /// (as a page sends it). `lang`: a code ("en", "pt-BR") or none to detect. It blocks
    /// while the model works, so call it off the main thread. A fifth waiting call
    /// answers "Busy"; with no model installed it says to download one.
    pub fn transcribe(
        &self,
        chosen: Option<String>,
        pcm_base64: String,
        lang: Option<String>,
        prompt: Option<String>,
    ) -> Result<SpeechTranscript, CoreError> {
        let id = self
            .models
            .current_id(chosen.as_deref())
            .ok_or_else(|| failed(sp::NO_MODEL))?;
        let path = self.models.path(&id).ok_or_else(|| failed(sp::NO_MODEL))?;
        let pcm = sp::pcm_from_base64(&pcm_base64).map_err(failed)?;
        let t = sp::transcribe(&path, &pcm, lang.as_deref(), prompt.as_deref()).map_err(failed)?;
        Ok(SpeechTranscript {
            text: t.text,
            lang: t.lang,
        })
    }
}

impl SpeechShelf {
    fn entry(&self, id: &str) -> Result<sp::Entry, CoreError> {
        self.models
            .find(id)
            .ok_or_else(|| failed("No speech model by that name."))
    }
}
