//! Apps published to the open web (served by the tinker.click site): each account
//! can claim one handle, and publish snapshots of its apps under `<handle>/<slug>`.
//! A snapshot is the HTML as it was when published, so editing the app later changes
//! nothing online until it is published again.

use super::{err, now, shared, site_files, Auth};
use rusqlite::{params, OptionalExtension};
use serde::Serialize;

/// Largest page: the app plus any pictures embedded in it (see the desktop's Publish dialog).
pub const MAX_HTML: usize = 8 * 1024 * 1024;

/// What apps older than shared data on GUN are told when they reach for it.
pub const UPDATE_FOR_SHARED: &str =
    "Update Tinker to use shared data: this server keeps it in a new way.";
/// Most one account may keep published, in all.
pub const MAX_TOTAL: i64 = 100 * 1024 * 1024;
pub const MAX_PUBLISHED: i64 = 50;
const MAX_TITLE: usize = 120;

/// Names that would collide with the site's own pages.
const RESERVED: &[&str] = &[
    "admin",
    "api",
    "app",
    "apps",
    "assets",
    "about",
    "blog",
    "help",
    "index",
    "login",
    "logout",
    "static",
    "subscribe",
    "support",
    "tinker",
    "tenkts",
    "www",
    "v1",
    "public",
    "report",
    "downloads",
    "secret",
    "terms",
    "privacy",
    "robots",
    "sitemap",
    "favicon",
    "docs",
    "download",
];

#[derive(Serialize, Debug, PartialEq)]
pub struct Published {
    pub slug: String,
    pub title: String,
    pub published_at: i64,
}

#[derive(Serialize, Debug, PartialEq)]
pub struct PublishedPage {
    pub handle: String,
    pub slug: String,
    pub title: String,
    pub html: String,
    pub published_at: i64,
    /// Where the page's shared data lives on GUN: `{owner, uid, relay, arbiter}`, for the
    /// site's wrapper. `None` for a page on the old engine or sharing nothing.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub gun: Option<serde_json::Value>,
    /// `false` when the server's `badge` capability is off: the site leaves out its
    /// Tinker tile. Absent means show it, so older sites and servers keep working.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub badge: Option<bool>,
}

/// Lowercase handle, 3 to 30 characters of a-z, 0-9 and single hyphens inside.
pub fn check_handle(raw: &str) -> Result<String, String> {
    let h = raw.trim().to_lowercase();
    let ok = (3..=30).contains(&h.len())
        && h.chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
        && !h.starts_with('-')
        && !h.ends_with('-')
        && !h.contains("--");
    if !ok {
        return Err(
            "A handle is 3 to 30 letters, digits or hyphens, and cannot start or end with a hyphen.".into(),
        );
    }
    if RESERVED.contains(&h.as_str()) {
        return Err("That handle is reserved.".into());
    }
    Ok(h)
}

/// Lower-case letters and digits of `text`, accents folded to plain letters, everything else
/// dropped: "José Simas" is "josesimas", "jose.simas" is "josesimas".
fn alnum(text: &str) -> String {
    text.chars()
        .filter_map(|c| {
            let c = match c.to_lowercase().next().unwrap_or(c) {
                'á' | 'à' | 'â' | 'ã' | 'ä' | 'å' => 'a',
                'ç' => 'c',
                'é' | 'è' | 'ê' | 'ë' => 'e',
                'í' | 'ì' | 'î' | 'ï' => 'i',
                'ñ' => 'n',
                'ó' | 'ò' | 'ô' | 'õ' | 'ö' => 'o',
                'ú' | 'ù' | 'û' | 'ü' => 'u',
                'ý' | 'ÿ' => 'y',
                c => c,
            };
            (c.is_ascii_lowercase() || c.is_ascii_digit()).then_some(c)
        })
        .collect()
}

/// A handle to offer someone who has none: their name, else the part of their email before the
/// `@`, in lower case without spaces or punctuation. `taken` says whether a name is in use;
/// a name that is, or is reserved, gets a number after it.
pub fn suggest_handle(name: &str, email: &str, taken: impl Fn(&str) -> bool) -> String {
    let local = email.split('@').next().unwrap_or("");
    let base = [name, local]
        .iter()
        .map(|t| alnum(t))
        .find(|b| b.len() >= 3)
        .unwrap_or_else(|| "user".into());
    let base: String = base.chars().take(26).collect();
    let free = |h: &str| check_handle(h).is_ok() && !taken(h);
    if free(&base) {
        return base;
    }
    (2..1000)
        .map(|n| format!("{base}{n}"))
        .find(|h| free(h))
        .unwrap_or(base)
}

/// 1 to 60 characters of letters, digits, `-` and `_`.
pub fn check_slug(raw: &str) -> Result<String, String> {
    let s = raw.trim();
    let ok = (1..=60).contains(&s.len())
        && s.chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
    if !ok {
        return Err("A page name is 1 to 60 letters, digits, hyphens or underscores.".into());
    }
    Ok(s.to_string())
}

impl Auth {
    /// The handle of this account, if it has claimed one.
    pub fn handle_of(&self, user: &str) -> Result<Option<String>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT handle FROM handles WHERE user_id = ?1",
                params![user],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)
    }

    /// Claim a handle. It can be changed only while nothing is published under it.
    pub fn set_handle(&self, user: &str, raw: &str) -> Result<String, String> {
        let handle = check_handle(raw)?;
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let published: i64 = tx
            .query_row(
                "SELECT COUNT(*) FROM published WHERE user_id = ?1",
                params![user],
                |r| r.get(0),
            )
            .map_err(err)?;
        let current: Option<String> = tx
            .query_row(
                "SELECT handle FROM handles WHERE user_id = ?1",
                params![user],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if current.as_deref() == Some(&handle) {
            return Ok(handle);
        }
        if published > 0 {
            return Err("Unpublish your pages before changing your handle.".into());
        }
        let taken = tx
            .query_row(
                "SELECT 1 FROM handles WHERE handle = ?1 AND user_id <> ?2",
                params![handle, user],
                |_| Ok(true),
            )
            .optional()
            .map_err(err)?
            .unwrap_or(false);
        if taken {
            return Err("That handle is taken.".into());
        }
        tx.execute(
            "INSERT INTO handles (user_id, handle) VALUES (?1, ?2)
             ON CONFLICT (user_id) DO UPDATE SET handle = ?2",
            params![user, handle],
        )
        .map_err(err)?;
        tx.commit().map_err(err)?;
        Ok(handle)
    }

    /// Is this handle someone's already?
    pub fn handle_taken(&self, handle: &str) -> bool {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT 1 FROM handles WHERE handle = ?1",
                params![handle],
                |_| Ok(()),
            )
            .optional()
            .ok()
            .flatten()
            .is_some()
    }

    pub fn published_by(&self, user: &str) -> Result<Vec<Published>, String> {
        let db = self.db.lock().unwrap();
        let mut s = db
            .prepare(
                "SELECT slug, title, published_at FROM published WHERE user_id = ?1
                 ORDER BY published_at DESC",
            )
            .map_err(err)?;
        let rows = s
            .query_map(params![user], |r| {
                Ok(Published {
                    slug: r.get(0)?,
                    title: r.get(1)?,
                    published_at: r.get(2)?,
                })
            })
            .map_err(err)?
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        Ok(rows)
    }

    /// Publish (or republish) a snapshot. Needs a handle.
    pub fn publish(
        &self,
        user: &str,
        slug: &str,
        title: &str,
        html: &str,
    ) -> Result<Published, String> {
        self.publish_page(user, slug, title, html, &shared::Settings::default())
    }

    /// `publish`, showing pictures uploaded before (`site_files`), by their SHA-256.
    pub fn publish_with_files(
        &self,
        user: &str,
        slug: &str,
        title: &str,
        html: &str,
        files: &[String],
    ) -> Result<Published, String> {
        self.publish_page_with(user, slug, title, html, &shared::Settings::default(), files)
    }

    /// `publish`, with the page's space on GUN when it shares data (see `shared`). A page
    /// whose `tinker-shared` block is wrong is refused, with the reason.
    pub fn publish_page(
        &self,
        user: &str,
        slug: &str,
        title: &str,
        html: &str,
        settings: &shared::Settings,
    ) -> Result<Published, String> {
        self.publish_page_with(user, slug, title, html, settings, &[])
    }

    /// `publish_page`, showing `files`: pictures the account uploaded (`site_files`), by
    /// their SHA-256. They replace the ones the page showed before.
    pub fn publish_page_with(
        &self,
        user: &str,
        slug: &str,
        title: &str,
        html: &str,
        settings: &shared::Settings,
        files: &[String],
    ) -> Result<Published, String> {
        let slug = check_slug(slug)?;
        if html.trim().is_empty() {
            return Err("There is nothing to publish.".into());
        }
        if html.len() > MAX_HTML {
            return Err(format!(
                "The app is too large to publish (the limit is {} MB).",
                MAX_HTML / 1024 / 1024
            ));
        }
        let title: String = title.trim().chars().take(MAX_TITLE).collect();
        let manifest = tinker_core::shared::find(html).transpose()?;
        if self.handle_of(user)?.is_none() {
            return Err("Choose a handle before publishing.".into());
        }
        // An app older than shared data on GUN publishes a page that shares data without its
        // space: the page would show none, and the space it had would be let go.
        if manifest.is_some() && settings.gun.is_none() && self.gun_config().is_some() {
            return Err(UPDATE_FOR_SHARED.into());
        }
        // What the page held on the old engine moves onto GUN first, so republishing finds it.
        self.move_old_page(user, &slug, settings.gun.as_ref().map(|s| s.uid.as_str()))?;
        // Data on GUN: the super node keeps the app's space before the page goes up. The page
        // shows that app's data only: another app's, published under this name before, stays
        // with that app (kept for a while, as when a page goes).
        let space = settings.gun.as_ref().filter(|_| manifest.is_some());
        if let Some(space) = space {
            if self.gun_config().is_none() {
                return Err(
                    "This server keeps no shared data; update the server or publish without it."
                        .into(),
                );
            }
            self.keep_space(user, space, &slug)?;
        }
        self.release_page_spaces(user, &slug, space.map(|s| s.uid.as_str()));
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().map_err(err)?;
        let exists = tx
            .query_row(
                "SELECT 1 FROM published WHERE user_id = ?1 AND slug = ?2",
                params![user, slug],
                |_| Ok(true),
            )
            .optional()
            .map_err(err)?
            .unwrap_or(false);
        if !exists {
            let n: i64 = tx
                .query_row(
                    "SELECT COUNT(*) FROM published WHERE user_id = ?1",
                    params![user],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if n >= MAX_PUBLISHED {
                return Err(format!("You can publish up to {MAX_PUBLISHED} apps."));
            }
        }
        // The pictures are checked (and listed) first, so the total counts the ones it shows.
        site_files::list(&tx, user, &slug, files)?;
        if site_files::usage_with(&tx, user, &slug, html.len(), files)? > MAX_TOTAL {
            return Err(format!(
                "Your published pages would take more than {} MB in all. Unpublish one first.",
                MAX_TOTAL / 1024 / 1024
            ));
        }
        let at = now();
        tx.execute(
            "INSERT INTO published (user_id, slug, title, html, published_at) VALUES (?1, ?2, ?3, ?4, ?5)
             ON CONFLICT (user_id, slug) DO UPDATE SET title = ?3, html = ?4, published_at = ?5",
            params![user, slug, title, html, at],
        )
        .map_err(err)?;
        // Pictures the page showed before and no page shows now go, once they are old.
        site_files::let_go(&tx, user, site_files::stale())?;
        tx.commit().map_err(err)?;
        Ok(Published {
            slug,
            title,
            published_at: at,
        })
    }

    /// Take a page down, keeping what its visitors sent for a while (see `gun`).
    /// `false` when it was not published.
    pub fn unpublish(&self, user: &str, slug: &str) -> bool {
        self.unpublish_page(user, slug, false)
    }

    /// `unpublish`; `delete_data` also deletes what its visitors sent, at once.
    pub fn unpublish_page(&self, user: &str, slug: &str, delete_data: bool) -> bool {
        let mut db = self.db.lock().unwrap();
        let Ok(tx) = db.transaction() else {
            return false;
        };
        let gone = tx
            .execute(
                "DELETE FROM published WHERE user_id = ?1 AND slug = ?2",
                params![user, slug],
            )
            .unwrap_or(0);
        if shared::unpublished(&tx, user, slug, delete_data).is_err()
            || site_files::unlist(&tx, user, Some(slug)).is_err()
            || site_files::let_go(&tx, user, site_files::stale()).is_err()
        {
            return false;
        }
        let done = tx.commit().is_ok();
        drop(db);
        if done && gone > 0 {
            self.space_unpublished(user, slug, delete_data);
        }
        done && gone > 0
    }

    /// A published page for anyone on the web. Pages of disabled accounts are gone.
    pub fn published_page(&self, handle: &str, slug: &str) -> Option<PublishedPage> {
        let found = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT h.handle, p.slug, p.title, p.html, p.published_at, p.user_id
                 FROM published p
                 JOIN handles h ON h.user_id = p.user_id
                 JOIN users u ON u.id = p.user_id
                 WHERE h.handle = ?1 AND p.slug = ?2 AND u.disabled = 0",
                params![handle, slug],
                |r| {
                    Ok((
                        PublishedPage {
                            handle: r.get(0)?,
                            slug: r.get(1)?,
                            title: r.get(2)?,
                            html: r.get(3)?,
                            published_at: r.get(4)?,
                            gun: None,
                            badge: None,
                        },
                        r.get::<_, String>(5)?,
                    ))
                },
            )
            .optional()
            .ok()
            .flatten();
        // The lock is released by now: `space_of_page` and `badge_enabled` take it again.
        found.map(|(mut page, user)| {
            page.badge = (!self.badge_enabled()).then_some(false);
            if let (Some(space), Some((relay, arbiter))) =
                (self.space_of_page(&user, &page.slug), self.gun_health())
            {
                page.gun = Some(serde_json::json!({
                    "owner": space.owner, "uid": space.uid, "relay": relay, "arbiter": arbiter,
                }));
            }
            page
        })
    }

    /// Delete a handle and every page published under it. `None` when nobody has the
    /// handle, else how many pages went. The handle can be claimed again afterwards.
    pub fn delete_handle(&self, handle: &str) -> Option<usize> {
        self.take_down_handle_spaces(handle, None);
        let mut db = self.db.lock().unwrap();
        let tx = db.transaction().ok()?;
        let user: String = tx
            .query_row(
                "SELECT user_id FROM handles WHERE handle = ?1",
                params![handle],
                |r| r.get(0),
            )
            .optional()
            .ok()??;
        let pages = tx
            .execute("DELETE FROM published WHERE user_id = ?1", params![user])
            .ok()?;
        shared::forget(&tx, &user, None).ok()?;
        site_files::unlist(&tx, &user, None).ok()?;
        site_files::let_go(&tx, &user, None).ok()?;
        tx.execute("DELETE FROM handles WHERE user_id = ?1", params![user])
            .ok()?;
        tx.commit().ok()?;
        Some(pages)
    }

    /// Take down one page of a handle, or all of them (an administrator's takedown), with
    /// what their visitors sent. Returns how many pages went.
    pub fn take_down(&self, handle: &str, slug: Option<&str>) -> usize {
        self.take_down_handle_spaces(handle, slug);
        let mut db = self.db.lock().unwrap();
        let Ok(tx) = db.transaction() else {
            return 0;
        };
        let user: Option<String> = tx
            .query_row(
                "SELECT user_id FROM handles WHERE handle = ?1",
                params![handle],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        let Some(user) = user else {
            return 0;
        };
        let n = tx
            .execute(
                "DELETE FROM published WHERE user_id = ?1 AND (?2 IS NULL OR slug = ?2)",
                params![user, slug],
            )
            .unwrap_or(0);
        // A takedown lets go of the pictures at once, not after a while.
        if shared::forget(&tx, &user, slug).is_err()
            || site_files::unlist(&tx, &user, slug).is_err()
            || site_files::let_go(&tx, &user, None).is_err()
            || tx.commit().is_err()
        {
            return 0;
        }
        n
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Allow;

    fn two() -> (Auth, String, String) {
        let auth = Auth::in_memory(vec![], "https://x", Allow::parse("*"));
        let (_, a) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        let (_, b) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        (auth, a.id, b.id)
    }

    #[test]
    fn a_handle_is_suggested_from_the_name_then_the_email() {
        let free = |_: &str| false;
        assert_eq!(suggest_handle("Jose Simas", "x@y.z", free), "josesimas");
        assert_eq!(
            suggest_handle("José  Simão-Lopes!", "x@y.z", free),
            "josesimaolopes"
        );
        assert_eq!(
            suggest_handle("", "Jose.Simas@Example.com", free),
            "josesimas"
        );
        assert_eq!(suggest_handle("  ", "ann@x.co", free), "ann");
        // Too short to be a handle: the other source, then a plain "user".
        assert_eq!(suggest_handle("Al", "alexandra@x.co", free), "alexandra");
        assert_eq!(suggest_handle("Al", "al@x.co", free), "user");
        assert_eq!(suggest_handle("日本語", "!!@x.co", free), "user");
        // Reserved or taken names get a number.
        assert_eq!(suggest_handle("Admin", "a@x.co", free), "admin2");
        assert_eq!(
            suggest_handle("Ann Lee", "a@x.co", |h| h == "annlee" || h == "annlee2"),
            "annlee3"
        );
        assert_eq!(suggest_handle(&"x".repeat(60), "a@x.co", free).len(), 26);
        for (n, e) in [
            ("Jose Simas", "a@b.c"),
            ("", "weird+tag@x.co"),
            ("Ünï", "uni@x.co"),
        ] {
            assert!(check_handle(&suggest_handle(n, e, free)).is_ok(), "{n} {e}");
        }
    }

    #[test]
    fn handles_are_checked_and_unique() {
        assert_eq!(check_handle(" JoseSimas ").unwrap(), "josesimas");
        let long = "x".repeat(31);
        for bad in [
            "ab",
            "-ab",
            "ab-",
            "a--b",
            "has space",
            "ünï",
            "admin",
            long.as_str(),
        ] {
            assert!(check_handle(bad).is_err(), "{bad}");
        }
        let (auth, ann, bob) = two();
        assert_eq!(auth.set_handle(&ann, "ann").unwrap(), "ann");
        assert!(auth.set_handle(&bob, "ANN").is_err());
        assert_eq!(auth.set_handle(&ann, "ann").unwrap(), "ann");
        assert_eq!(auth.handle_of(&ann).unwrap().as_deref(), Some("ann"));
    }

    #[test]
    fn publish_serve_republish_and_unpublish() {
        let (auth, ann, bob) = two();
        assert!(
            auth.publish(&ann, "Pong", "Pong", "<p>1</p>").is_err(),
            "needs a handle"
        );
        auth.set_handle(&ann, "ann").unwrap();
        auth.publish(&ann, "MyGameOfPong", "Pong", "<p>1</p>")
            .unwrap();
        let page = auth.published_page("ann", "mygameofpong").unwrap();
        assert_eq!(
            (page.title.as_str(), page.html.as_str()),
            ("Pong", "<p>1</p>")
        );
        auth.publish(&ann, "mygameofpong", "Pong 2", "<p>2</p>")
            .unwrap();
        assert_eq!(auth.published_by(&ann).unwrap().len(), 1);
        assert_eq!(
            auth.published_page("ann", "MyGameOfPong").unwrap().html,
            "<p>2</p>"
        );
        assert!(!auth.unpublish(&bob, "MyGameOfPong"), "not bob's");
        assert!(auth.unpublish(&ann, "MyGameOfPong"));
        assert!(auth.published_page("ann", "MyGameOfPong").is_none());
    }

    #[test]
    fn a_page_says_to_leave_out_the_badge_only_when_it_is_off() {
        let (auth, ann, _) = two();
        auth.set_handle(&ann, "ann").unwrap();
        auth.publish(&ann, "pong", "Pong", "<p>1</p>").unwrap();
        let page = auth.published_page("ann", "pong").unwrap();
        assert_eq!(page.badge, None);
        let json = serde_json::to_value(&page).unwrap();
        assert!(json.get("badge").is_none(), "older sites see no change");
        auth.set_capability("badge", false).unwrap();
        let page = auth.published_page("ann", "pong").unwrap();
        assert_eq!(serde_json::to_value(&page).unwrap()["badge"], false);
        auth.set_capability("badge", true).unwrap();
        assert_eq!(auth.published_page("ann", "pong").unwrap().badge, None);
    }

    #[test]
    fn limits_and_handle_lock() {
        let (auth, ann, _) = two();
        auth.set_handle(&ann, "ann").unwrap();
        assert!(auth.publish(&ann, "bad name", "t", "<p/>").is_err());
        assert!(auth
            .publish(&ann, "big", "t", &"x".repeat(MAX_HTML + 1))
            .is_err());
        assert!(auth.publish(&ann, "empty", "t", "  ").is_err());
        auth.publish(&ann, "one", "t", "<p/>").unwrap();
        assert!(
            auth.set_handle(&ann, "other").is_err(),
            "locked while published"
        );
        auth.unpublish(&ann, "one");
        assert_eq!(auth.set_handle(&ann, "other").unwrap(), "other");
        for i in 0..MAX_PUBLISHED {
            auth.publish(&ann, &format!("p{i}"), "t", "<p/>").unwrap();
        }
        assert!(auth.publish(&ann, "overflow", "t", "<p/>").is_err());
        assert!(
            auth.publish(&ann, "p0", "again", "<p/>").is_ok(),
            "republishing is not new"
        );
    }

    #[test]
    fn deleting_a_handle_removes_its_pages_and_frees_the_name() {
        let (auth, ann, bob) = two();
        auth.set_handle(&ann, "ann").unwrap();
        auth.set_handle(&bob, "bob").unwrap();
        auth.publish(&ann, "a", "t", "<p/>").unwrap();
        auth.publish(&ann, "b", "t", "<p/>").unwrap();
        auth.publish(&bob, "a", "t", "<p/>").unwrap();
        assert_eq!(auth.delete_handle("nobody"), None);
        assert_eq!(auth.delete_handle("ann"), Some(2));
        assert!(auth.published_page("ann", "a").is_none());
        assert!(auth.published_by(&ann).unwrap().is_empty());
        assert_eq!(auth.handle_of(&ann).unwrap(), None);
        assert!(
            auth.published_page("bob", "a").is_some(),
            "others are untouched"
        );
        // The name is free again, and Ann can publish anew.
        assert_eq!(auth.set_handle(&ann, "ann").unwrap(), "ann");
        auth.publish(&ann, "c", "t", "<p/>").unwrap();
    }

    #[test]
    fn one_account_cannot_keep_more_than_the_total() {
        let (auth, ann, _) = two();
        auth.set_handle(&ann, "ann").unwrap();
        let big = "x".repeat(MAX_HTML);
        let fits = (MAX_TOTAL as usize / MAX_HTML) as i64;
        for i in 0..fits {
            auth.publish(&ann, &format!("p{i}"), "t", &big).unwrap();
        }
        assert!(auth.publish(&ann, "one-too-many", "t", &big).is_err());
        // Replacing a page counts the new size, not both.
        assert!(auth.publish(&ann, "p0", "t", &big).is_ok());
        auth.unpublish(&ann, "p1");
        assert!(auth.publish(&ann, "one-too-many", "t", &big).is_ok());
    }

    #[test]
    fn disabled_accounts_and_takedown() {
        let (auth, ann, _) = two();
        auth.set_handle(&ann, "ann").unwrap();
        auth.publish(&ann, "a", "t", "<p/>").unwrap();
        auth.set_disabled("ann@x.co", true).unwrap();
        assert!(auth.published_page("ann", "a").is_none());
        auth.set_disabled("ann@x.co", false).unwrap();
        assert!(auth.published_page("ann", "a").is_some());
        auth.publish(&ann, "b", "t", "<p/>").unwrap();
        assert_eq!(auth.take_down("ann", Some("B")), 1);
        assert!(auth.published_page("ann", "a").is_some());
        assert_eq!(auth.take_down("ann", None), 1);
        assert!(auth.published_page("ann", "a").is_none());
    }
}
