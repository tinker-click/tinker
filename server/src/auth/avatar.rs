//! Each person's picture, shown in a circle in the corner of the app. Set on the
//! create-your-account card or later; someone without one gets the first two letters of
//! their name, drawn by the app. The app makes it small (256 by 256) before it sends it.

use super::{err, now, Auth};
use rusqlite::{params, OptionalExtension};

/// Largest picture.
pub const MAX_AVATAR: usize = 256 * 1024;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS avatars (
    user_id    TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    mime       TEXT NOT NULL,
    data       BLOB NOT NULL,
    updated_at INTEGER NOT NULL
);
";

/// The kind of picture `bytes` is, by its first bytes: PNG, JPEG or WebP only.
pub fn picture_kind(bytes: &[u8]) -> Option<&'static str> {
    if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some("image/png")
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        Some("image/jpeg")
    } else if bytes.len() >= 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        Some("image/webp")
    } else {
        None
    }
}

impl Auth {
    /// The person's picture and its kind, or `None` when they have not set one.
    pub fn avatar(&self, user_id: &str) -> Result<Option<(String, Vec<u8>)>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT mime, data FROM avatars WHERE user_id = ?1",
                params![user_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)
    }

    /// Set the person's picture. `Err` says, in words for them, why it was refused.
    pub fn set_avatar(&self, user_id: &str, bytes: &[u8]) -> Result<(), String> {
        if bytes.is_empty() {
            return Err("The picture is empty.".into());
        }
        if bytes.len() > MAX_AVATAR {
            return Err(format!(
                "The picture is too large: at most {} KB.",
                MAX_AVATAR / 1024
            ));
        }
        let Some(mime) = picture_kind(bytes) else {
            return Err("The picture must be a PNG, JPEG or WebP image.".into());
        };
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO avatars (user_id, mime, data, updated_at) VALUES (?1, ?2, ?3, ?4)
                 ON CONFLICT (user_id) DO UPDATE SET mime = excluded.mime, data = excluded.data,
                 updated_at = excluded.updated_at",
                params![user_id, mime, bytes, now()],
            )
            .map(|_| ())
            .map_err(err)
    }

    /// Back to the letters of their name.
    pub fn remove_avatar(&self, user_id: &str) -> Result<(), String> {
        self.db
            .lock()
            .unwrap()
            .execute("DELETE FROM avatars WHERE user_id = ?1", params![user_id])
            .map(|_| ())
            .map_err(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kinds_by_their_first_bytes() {
        assert_eq!(picture_kind(b"\x89PNG\r\n\x1a\nrest"), Some("image/png"));
        assert_eq!(picture_kind(&[0xFF, 0xD8, 0xFF, 0xE0]), Some("image/jpeg"));
        assert_eq!(picture_kind(b"RIFF\0\0\0\0WEBPVP8 "), Some("image/webp"));
        assert_eq!(picture_kind(b"<svg onload=alert(1)>"), None);
        assert_eq!(picture_kind(b"GIF89a"), None);
    }
}
