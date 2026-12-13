//! Documents and text files attached to the message box: their text goes to
//! the model with the next request (`tinker_core::documents`, the same reader
//! the desktop uses, and `agent::documents_context` for how the model gets it).

use tinker_core::agent::{self, Document};
use tinker_core::documents::{self, Error};

/// What reading a file for the message box found.
#[derive(Clone, Debug, uniffi::Enum)]
pub enum DocumentRead {
    /// Its text.
    Text { text: String },
    /// Not a document or a text file (a picture, a program…): the app stores it instead.
    NotADocument,
    /// Larger than the reader accepts (64 MB).
    TooLarge,
    /// It opened but has no text (an empty document, a scanned PDF).
    Empty,
    /// A document that could not be read (damaged or password-protected).
    Unreadable,
}

/// The text of the file called `name` (Word, PowerPoint, OpenDocument, PDF, or
/// text and code in any language).
#[uniffi::export]
pub fn read_document(name: String, data: Vec<u8>) -> DocumentRead {
    match documents::extract_text(&name, &data) {
        Ok(text) => DocumentRead::Text { text },
        Err(Error::Unsupported) => DocumentRead::NotADocument,
        Err(Error::TooLarge) => DocumentRead::TooLarge,
        Err(Error::Empty) => DocumentRead::Empty,
        Err(Error::Unreadable) => DocumentRead::Unreadable,
    }
}

/// An attached document, already read.
#[derive(Clone, Debug, uniffi::Record)]
pub struct AttachedDocument {
    pub name: String,
    pub text: String,
}

/// What the model gets after the request when documents are attached (empty without any).
#[uniffi::export]
pub fn documents_context(documents: Vec<AttachedDocument>) -> String {
    let docs: Vec<Document> = documents
        .into_iter()
        .map(|d| Document {
            name: d.name,
            text: d.text,
        })
        .collect();
    agent::documents_context(&docs)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_text_and_wraps_it() {
        let DocumentRead::Text { text } = read_document("a.py".into(), b"print(1)\n".to_vec())
        else {
            panic!("not text");
        };
        let ctx = documents_context(vec![AttachedDocument {
            name: "a.py".into(),
            text,
        }]);
        assert!(
            ctx.contains(r#"<document name="a.py">"#) && ctx.contains("print(1)"),
            "{ctx}"
        );
        assert!(matches!(
            read_document("b.bin".into(), vec![0, 1, 2, 0]),
            DocumentRead::NotADocument
        ));
        assert_eq!(documents_context(vec![]), "");
    }
}
