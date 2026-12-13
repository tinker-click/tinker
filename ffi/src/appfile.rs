//! Saved-app `.html` files, the same as the desktop's: the app's HTML with a
//! first-line comment holding its title and request.

use crate::{failed, CoreError};
use tinker_core::{appfile, library::clean_title, prompt::today_utc};

/// An app read from a file.
#[derive(Debug, PartialEq, Eq, uniffi::Record)]
pub struct AppFile {
    pub title: String,
    /// The request it was built from (the file name when the file does not say).
    pub prompt: String,
    pub html: String,
}

/// The file for an app: its HTML with the title and request on the first line.
#[uniffi::export]
pub fn encode_app_file(title: String, prompt: String, html: String) -> String {
    let meta = appfile::Meta {
        title,
        prompt,
        saved: today_utc(),
    };
    appfile::encode(&meta, &html)
}

/// Read an app file (or any self-contained page). `file_stem` is the file's
/// name without its extension, used when the file has no title or request.
#[uniffi::export]
pub fn decode_app_file(text: String, file_stem: String) -> Result<AppFile, CoreError> {
    let (meta, html) = appfile::decode(&text);
    if html.trim().is_empty() {
        return Err(failed("That file is empty."));
    }
    let meta = meta.unwrap_or_default();
    let prompt = if meta.prompt.trim().is_empty() {
        file_stem.clone()
    } else {
        meta.prompt
    };
    Ok(AppFile {
        title: clean_title(&meta.title, &html, &file_stem),
        prompt,
        html,
    })
}

/// The app that stands for a web page: titled with its host, a launcher that opens the
/// page in the browser. The same as the desktop makes when `/save-app` runs on the browser.
#[derive(Debug, PartialEq, Eq, uniffi::Record)]
pub struct WebPageApp {
    pub title: String,
    pub html: String,
}

/// Turn the web page on screen into an app to save to the library.
#[uniffi::export]
pub fn web_page_app(url: String) -> Result<WebPageApp, CoreError> {
    let (title, html) = appfile::web_page_app(&url).map_err(failed)?;
    Ok(WebPageApp { title, html })
}

/// A safe file name for an app's title (`Tic Tac Toe.html`).
#[uniffi::export]
pub fn app_file_name(title: String) -> String {
    appfile::file_name(&title)
}

/// A title made safe as a file name (without its extension), never empty.
#[uniffi::export]
pub fn file_stem(title: String, fallback: String) -> String {
    appfile::file_stem(&title, &fallback)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn files_round_trip() {
        let file = encode_app_file("Clock".into(), "a clock".into(), "<p>1</p>".into());
        let back = decode_app_file(file, "whatever".into()).unwrap();
        assert_eq!(
            back,
            AppFile {
                title: "Clock".into(),
                prompt: "a clock".into(),
                html: "<p>1</p>".into()
            }
        );
        // A plain page: the name comes from its <title>, the request from the file name.
        let plain =
            decode_app_file("<html><title>Notes</title></html>".into(), "notes".into()).unwrap();
        assert_eq!(
            (plain.title.as_str(), plain.prompt.as_str()),
            ("Notes", "notes")
        );
        assert!(decode_app_file("  ".into(), "x".into()).is_err());
        assert_eq!(app_file_name("A/B".into()), "A B.html");
    }
}
