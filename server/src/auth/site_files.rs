//! Pictures of published pages, kept apart from the pages' HTML. The app uploads each
//! picture once, named by the SHA-256 of its bytes, and a page lists the ones it shows
//! when it is published; the tinker.click site serves them by that name. So a page no
//! longer carries its pictures as text, republishing sends only the pictures that are
//! new, and a picture two pages show is kept (and counted) once.
//!
//! A picture is served only while a page that lists it is published, and only as one of
//! that page's: what was uploaded and never published stays out of sight, and is let go
//! after `KEEP_UNLISTED`. Like the pages, pictures count towards the account's
//! `site::MAX_TOTAL`.

use super::site::MAX_TOTAL;
use super::{err, now, Auth};
use rusqlite::{params, OptionalExtension, Transaction};
use sha2::{Digest, Sha256};
use std::collections::{HashMap, HashSet};

/// Largest picture.
pub const MAX_FILE: usize = 10 * 1024 * 1024;
/// Most pictures one page may show.
pub const MAX_PAGE_FILES: usize = 200;
/// Most picture data one page may show, in all.
pub const MAX_PAGE_BYTES: i64 = 50 * 1024 * 1024;
/// How long a picture no page lists is kept: long enough for the app to finish
/// uploading a page's pictures and publish it.
pub const KEEP_UNLISTED: i64 = 60 * 60;

/// A picture's name: 64 hex digits, lower case.
pub fn check_sha(raw: &str) -> Result<String, String> {
    let s = raw.trim().to_ascii_lowercase();
    if s.len() == 64 && s.bytes().all(|c| c.is_ascii_hexdigit()) {
        Ok(s)
    } else {
        Err(format!("“{raw}” is not the SHA-256 of a picture."))
    }
}

fn sha256_hex(bytes: &[u8]) -> String {
    Sha256::digest(bytes)
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect()
}

fn megabytes(bytes: i64) -> i64 {
    bytes / 1024 / 1024
}

/// The sizes of the account's pictures, by name.
fn sizes(tx: &Transaction, user: &str) -> Result<HashMap<String, i64>, String> {
    let mut s = tx
        .prepare("SELECT sha256, size FROM site_files WHERE user_id = ?1")
        .map_err(err)?;
    let rows = s
        .query_map(params![user], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<Result<HashMap<_, _>, _>>()
        .map_err(err);
    rows
}

/// The pictures the account's pages list, but page `slug`'s (all of them, without one).
fn listed_by_others(
    tx: &Transaction,
    user: &str,
    slug: Option<&str>,
) -> Result<HashSet<String>, String> {
    let mut s = tx
        .prepare(
            "SELECT DISTINCT sha256 FROM site_page_files
             WHERE user_id = ?1 AND (?2 IS NULL OR slug <> ?2)",
        )
        .map_err(err)?;
    let rows = s
        .query_map(params![user, slug], |r| r.get(0))
        .map_err(err)?
        .collect::<Result<HashSet<String>, _>>()
        .map_err(err);
    rows
}

/// What the account's pages take once page `slug` holds `html` and shows `files`: the
/// other pages' HTML, this one's, and every picture a page lists, each counted once.
pub(super) fn usage_with(
    tx: &Transaction,
    user: &str,
    slug: &str,
    html: usize,
    files: &[String],
) -> Result<i64, String> {
    let others: i64 = tx
        .query_row(
            "SELECT COALESCE(SUM(length(html)), 0) FROM published WHERE user_id = ?1 AND slug <> ?2",
            params![user, slug],
            |r| r.get(0),
        )
        .map_err(err)?;
    let sizes = sizes(tx, user)?;
    let mut listed = listed_by_others(tx, user, Some(slug))?;
    listed.extend(files.iter().cloned());
    let pictures: i64 = listed.iter().filter_map(|f| sizes.get(f)).sum();
    Ok(others + html as i64 + pictures)
}

/// Make `files` the pictures page `slug` shows (in place of the ones it showed). Each
/// must have been uploaded; the error names the ones that were not.
pub(super) fn list(
    tx: &Transaction,
    user: &str,
    slug: &str,
    files: &[String],
) -> Result<(), String> {
    if files.len() > MAX_PAGE_FILES {
        return Err(format!("A page can show up to {MAX_PAGE_FILES} pictures."));
    }
    let files: Vec<String> = files
        .iter()
        .map(|f| check_sha(f))
        .collect::<Result<_, _>>()?;
    let sizes = sizes(tx, user)?;
    let missing: Vec<&str> = files
        .iter()
        .filter(|f| !sizes.contains_key(*f))
        .map(String::as_str)
        .collect();
    if !missing.is_empty() {
        return Err(format!(
            "Some pictures were not uploaded (or were let go): {}. Publish again.",
            missing.join(", ")
        ));
    }
    let unique: HashSet<&String> = files.iter().collect();
    let total: i64 = unique.iter().filter_map(|f| sizes.get(*f)).sum();
    if total > MAX_PAGE_BYTES {
        return Err(format!(
            "The page's pictures are too large together ({} MB; the limit is {} MB).",
            megabytes(total),
            megabytes(MAX_PAGE_BYTES)
        ));
    }
    unlist(tx, user, Some(slug))?;
    for f in unique {
        tx.execute(
            "INSERT INTO site_page_files (user_id, slug, sha256) VALUES (?1, ?2, ?3)",
            params![user, slug, f],
        )
        .map_err(err)?;
    }
    Ok(())
}

/// Page `slug` shows no pictures any more (no page of the account does, without one).
pub(super) fn unlist(tx: &Transaction, user: &str, slug: Option<&str>) -> Result<(), String> {
    tx.execute(
        "DELETE FROM site_page_files WHERE user_id = ?1 AND (?2 IS NULL OR slug = ?2)",
        params![user, slug],
    )
    .map_err(err)?;
    Ok(())
}

/// Let go of the account's pictures that no page lists and that were uploaded before
/// `before` (all of them, without it). How many went.
pub(super) fn let_go(tx: &Transaction, user: &str, before: Option<i64>) -> Result<usize, String> {
    tx.execute(
        "DELETE FROM site_files WHERE user_id = ?1 AND (?2 IS NULL OR added_at < ?2)
         AND sha256 NOT IN (SELECT sha256 FROM site_page_files WHERE user_id = ?1)",
        params![user, before],
    )
    .map_err(err)
}

/// Pictures nothing lists that are older than `KEEP_UNLISTED`.
pub(super) fn stale() -> Option<i64> {
    Some(now() - KEEP_UNLISTED)
}

impl Auth {
    /// Which of these pictures the account has not uploaded (in the order asked).
    pub fn site_files_missing(&self, user: &str, files: &[String]) -> Result<Vec<String>, String> {
        if files.len() > MAX_PAGE_FILES {
            return Err(format!(
                "Ask about up to {MAX_PAGE_FILES} pictures at a time."
            ));
        }
        let files: Vec<String> = files
            .iter()
            .map(|f| check_sha(f))
            .collect::<Result<_, _>>()?;
        let db = self.db.lock().unwrap();
        let mut s = db
            .prepare("SELECT 1 FROM site_files WHERE user_id = ?1 AND sha256 = ?2")
            .map_err(err)?;
        let mut missing = Vec::new();
        for f in files {
            let have = s
                .query_row(params![user, f], |_| Ok(()))
                .optional()
                .map_err(err)?
                .is_some();
            if !have && !missing.contains(&f) {
                missing.push(f);
            }
        }
        Ok(missing)
    }

    /// Keep a picture for the account's pages, under the SHA-256 of its bytes. It must be
    /// a PNG, JPEG, GIF or WebP already cleaned of metadata (as the app's Publish dialog
    /// cleans it, `tinker_core::publish::clean`): the server keeps it as it came, so that
    /// its name stays its hash, and refuses one that still carries where it was taken.
    /// Uploading a picture the account has is nothing (it is kept a while longer).
    pub fn put_site_file(&self, user: &str, sha: &str, bytes: &[u8]) -> Result<(), String> {
        let sha = check_sha(sha)?;
        if bytes.len() > MAX_FILE {
            return Err(format!(
                "The picture is too large to publish (the limit is {} MB).",
                megabytes(MAX_FILE as i64)
            ));
        }
        if sha256_hex(bytes) != sha {
            return Err("The picture does not match its SHA-256; upload it again.".into());
        }
        let mime = tinker_core::publish::picture_mime(bytes)
            .ok_or("It is not a PNG, JPEG, GIF or WebP picture.")?;
        let clean = tinker_core::publish::clean(bytes).map_err(|e| format!("The picture: {e}."))?;
        if clean != bytes {
            return Err(
                "The picture still carries metadata (such as where it was taken); clean it before uploading."
                    .into(),
            );
        }
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let at = now();
        let kept = tx
            .execute(
                "UPDATE site_files SET added_at = ?3 WHERE user_id = ?1 AND sha256 = ?2",
                params![user, sha, at],
            )
            .map_err(err)?;
        if kept == 0 {
            let_go(&tx, user, stale())?;
            let pages: i64 = tx
                .query_row(
                    "SELECT COALESCE(SUM(length(html)), 0) FROM published WHERE user_id = ?1",
                    params![user],
                    |r| r.get(0),
                )
                .map_err(err)?;
            let pictures: i64 = sizes(&tx, user)?.values().sum();
            if pages + pictures + bytes.len() as i64 > MAX_TOTAL {
                return Err(format!(
                    "Your published pages and their pictures would take more than {} MB in all. Unpublish one first.",
                    megabytes(MAX_TOTAL)
                ));
            }
            tx.execute(
                "INSERT INTO site_files (user_id, sha256, mime, size, data, added_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6)",
                params![user, sha, mime, bytes.len() as i64, bytes, at],
            )
            .map_err(err)?;
        }
        tx.commit().map_err(err)
    }

    /// A picture of a published page, for anyone on the web: `(mime, bytes)`. `None` when
    /// the page is not published (or its account is disabled) or does not show it.
    pub fn site_file(&self, handle: &str, slug: &str, sha: &str) -> Option<(String, Vec<u8>)> {
        let sha = check_sha(sha).ok()?;
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT f.mime, f.data
                 FROM handles h
                 JOIN users u ON u.id = h.user_id AND u.disabled = 0
                 JOIN published p ON p.user_id = h.user_id AND p.slug = ?2
                 JOIN site_page_files l ON l.user_id = p.user_id AND l.slug = p.slug AND l.sha256 = ?3
                 JOIN site_files f ON f.user_id = l.user_id AND f.sha256 = l.sha256
                 WHERE h.handle = ?1",
                params![handle, slug, sha],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// The pictures page `slug` of this account shows, by name (for the page's JSON).
    pub fn site_page_files(&self, user: &str, slug: &str) -> Vec<String> {
        let db = self.db.lock().unwrap();
        let Ok(mut s) = db.prepare(
            "SELECT sha256 FROM site_page_files WHERE user_id = ?1 AND slug = ?2 ORDER BY sha256",
        ) else {
            return Vec::new();
        };
        s.query_map(params![user, slug], |r| r.get(0))
            .and_then(|rows| rows.collect())
            .unwrap_or_default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Allow;

    fn png(seed: u8, len: usize) -> Vec<u8> {
        // A PNG signature, an IHDR chunk and an IEND chunk: enough for what the server checks.
        fn chunk(kind: &[u8; 4], data: &[u8]) -> Vec<u8> {
            let mut c = (data.len() as u32).to_be_bytes().to_vec();
            c.extend_from_slice(kind);
            c.extend_from_slice(data);
            c.extend_from_slice(&[0, 0, 0, 0]);
            c
        }
        let mut p = b"\x89PNG\r\n\x1a\n".to_vec();
        p.extend(chunk(b"IHDR", &[0, 0, 0, 1, 0, 0, 0, 1, 8, 6, 0, 0, 0]));
        p.extend(chunk(b"IDAT", &vec![seed; len]));
        p.extend(chunk(b"IEND", &[]));
        p
    }

    fn setup() -> (Auth, String, String) {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let (_, a) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        let (_, b) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        auth.set_handle(&a.id, "ann").unwrap();
        auth.set_handle(&b.id, "bob").unwrap();
        (auth, a.id, b.id)
    }

    fn put(auth: &Auth, user: &str, bytes: &[u8]) -> String {
        let sha = sha256_hex(bytes);
        auth.put_site_file(user, &sha, bytes).unwrap();
        sha
    }

    #[test]
    fn names_are_hashes() {
        assert!(check_sha(&"A".repeat(64)).is_ok());
        assert!(check_sha("abc").is_err());
        assert!(check_sha(&"g".repeat(64)).is_err());
        let (auth, ann, _) = setup();
        let p = png(1, 10);
        assert!(
            auth.put_site_file(&ann, &"0".repeat(64), &p).is_err(),
            "the name must be the bytes' hash"
        );
        assert!(auth
            .put_site_file(&ann, &sha256_hex(b"<svg/>"), b"<svg/>")
            .is_err());
    }

    #[test]
    fn a_picture_with_metadata_is_refused() {
        let (auth, ann, _) = setup();
        let mut p = png(1, 10);
        let iend = p.len() - 12;
        let mut text = (11u32).to_be_bytes().to_vec();
        text.extend_from_slice(b"tEXtGPS\0here!!!");
        text.extend_from_slice(&[0, 0, 0, 0]);
        p.splice(iend..iend, text);
        let e = auth.put_site_file(&ann, &sha256_hex(&p), &p).unwrap_err();
        assert!(e.contains("metadata"), "{e}");
    }

    #[test]
    fn only_a_published_page_serves_its_own_pictures() {
        let (auth, ann, bob) = setup();
        let a = put(&auth, &ann, &png(1, 10));
        let b = put(&auth, &ann, &png(2, 10));
        assert_eq!(
            auth.site_files_missing(&ann, &[a.clone(), "c".repeat(64), b.clone()])
                .unwrap(),
            vec!["c".repeat(64)]
        );
        assert_eq!(
            auth.site_files_missing(&bob, &[a.clone()]).unwrap(),
            vec![a.clone()]
        );
        assert!(
            auth.site_file("ann", "pics", &a).is_none(),
            "not published yet"
        );
        auth.publish_with_files(&ann, "pics", "Pics", "<p/>", &[a.clone()])
            .unwrap();
        let (mime, bytes) = auth.site_file("ann", "pics", &a).unwrap();
        assert_eq!((mime.as_str(), bytes), ("image/png", png(1, 10)));
        assert!(
            auth.site_file("ann", "PICS", &a).is_some(),
            "names ignore case"
        );
        assert!(
            auth.site_file("ann", "pics", &b).is_none(),
            "uploaded, not listed"
        );
        assert!(auth.site_file("bob", "pics", &a).is_none());
        assert_eq!(auth.site_page_files(&ann, "pics"), vec![a.clone()]);
        // Bob cannot list Ann's picture without having it.
        assert!(auth
            .publish_with_files(&bob, "pics", "Pics", "<p/>", &[a.clone()])
            .unwrap_err()
            .contains("not uploaded"));
        // Republishing without it: the page no longer serves it.
        auth.publish_with_files(&ann, "pics", "Pics", "<p/>", &[b.clone()])
            .unwrap();
        assert!(auth.site_file("ann", "pics", &a).is_none());
        assert!(auth.site_file("ann", "pics", &b).is_some());
        assert!(auth.unpublish(&ann, "pics"));
        assert!(auth.site_file("ann", "pics", &b).is_none());
    }

    #[test]
    fn unlisted_pictures_are_let_go_after_a_while() {
        let (auth, ann, _) = setup();
        let a = put(&auth, &ann, &png(1, 10));
        let b = put(&auth, &ann, &png(2, 10));
        auth.publish_with_files(&ann, "one", "One", "<p/>", &[a.clone()])
            .unwrap();
        {
            let mut db = auth.db.lock().unwrap();
            let tx = db.transaction().unwrap();
            tx.execute("UPDATE site_files SET added_at = 0", [])
                .unwrap();
            assert_eq!(
                let_go(&tx, &ann, stale()).unwrap(),
                1,
                "b only: a is listed"
            );
            tx.commit().unwrap();
        }
        assert_eq!(
            auth.site_files_missing(&ann, &[a.clone(), b.clone()])
                .unwrap(),
            vec![b]
        );
        // A takedown lets go of everything the pages showed.
        assert_eq!(auth.take_down("ann", None), 1);
        assert_eq!(
            auth.site_files_missing(&ann, &[a.clone()]).unwrap(),
            vec![a]
        );
    }

    #[test]
    fn pictures_count_once_towards_the_total() {
        let (auth, ann, _) = setup();
        let a = put(&auth, &ann, &png(1, 1000));
        auth.publish_with_files(&ann, "one", "t", "<p/>", &[a.clone()])
            .unwrap();
        auth.publish_with_files(&ann, "two", "t", "<p/>", &[a.clone(), a.clone()])
            .unwrap();
        let size = png(1, 1000).len() as i64;
        let mut db = auth.db.lock().unwrap();
        let tx = db.transaction().unwrap();
        assert_eq!(
            usage_with(&tx, &ann, "three", 5, &[]).unwrap(),
            4 + 4 + 5 + size
        );
    }

    #[test]
    fn a_page_shows_a_limited_number_of_pictures() {
        let (auth, ann, _) = setup();
        let many: Vec<String> = (0..=MAX_PAGE_FILES).map(|i| format!("{i:064x}")).collect();
        assert!(auth
            .publish_with_files(&ann, "many", "t", "<p/>", &many)
            .unwrap_err()
            .contains("up to"));
    }

    #[test]
    fn a_deleted_account_takes_its_pictures() {
        let (auth, ann, _) = setup();
        let a = put(&auth, &ann, &png(1, 10));
        auth.publish_with_files(&ann, "one", "t", "<p/>", &[a])
            .unwrap();
        auth.delete_user("ann@x.co").unwrap();
        let db = auth.db.lock().unwrap();
        let n: i64 = db
            .query_row("SELECT COUNT(*) FROM site_files", [], |r| r.get(0))
            .unwrap();
        assert_eq!(n, 0);
    }
}
