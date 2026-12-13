//! Public apps and the pictures shown in the galleries.

use super::SqliteStore;
use crate::db::{Optional, Result};
use crate::model::{PublicListed, DESCRIPTION_MAX};
use crate::params;

impl SqliteStore {
    /// Share the app with the other people on the server (`true`) or keep it
    /// to its owner. `false` when there is no such app.
    pub fn set_app_public(&self, app_id: i64, public: bool) -> Result<bool> {
        let conn = self.db();
        let n = conn.execute(
            "UPDATE apps SET public = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id, public as i64],
        )?;
        Ok(n > 0)
    }

    /// The ids of the categories an app can be put in, in the order to show them.
    pub fn categories(&self) -> Result<Vec<String>> {
        let conn = self.db();
        let mut stmt =
            conn.prepare("SELECT id FROM categories ORDER BY id = 'other', position, id")?;
        let rows = stmt.query_map(params![], |r| r.get(0))?;
        rows.collect()
    }

    /// Put the app in a category (one in `categories`). `false` when there is no
    /// such app; an unknown category is an error.
    pub fn set_app_category(&self, app_id: i64, category: &str) -> Result<bool> {
        let conn = self.db();
        let known: bool = conn.query_row(
            "SELECT count(*) > 0 FROM categories WHERE id = ?1",
            params![category],
            |r| r.get(0),
        )?;
        if !known {
            return Err(crate::db::Error::Msg(format!(
                "Unknown category “{category}”."
            )));
        }
        let n = conn.execute(
            "UPDATE apps SET category = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id, category],
        )?;
        Ok(n > 0)
    }

    /// Record the design system selected on the app's last turn (`None`: no built-in
    /// or public one, see `tinker_core::design::gallery_name`). `false` when there is no such app.
    pub fn set_app_design_system(&self, app_id: i64, name: Option<&str>) -> Result<bool> {
        let n = self.db().execute(
            "UPDATE apps SET design_system = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id, name],
        )?;
        Ok(n > 0)
    }

    /// Save the sources the app cites (a JSON array, see `apps.citations`),
    /// replacing any saved before. `false` when there is no such app.
    pub fn set_app_citations(&self, app_id: i64, citations: &str) -> Result<bool> {
        let conn = self.db();
        let n = conn.execute(
            "UPDATE apps SET citations = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id, citations],
        )?;
        Ok(n > 0)
    }

    /// The sources the app cites (a JSON array), if any were saved.
    pub fn app_citations(&self, app_id: i64) -> Result<Option<String>> {
        let conn = self.db();
        Ok(conn
            .query_row(
                "SELECT citations FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                params![app_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// Allow (`true`) or stop allowing people who are not signed in to read the app,
    /// as long as it is public. `false` when there is no such app.
    pub fn set_app_anon_readable(&self, app_id: i64, readable: bool) -> Result<bool> {
        let conn = self.db();
        let n = conn.execute(
            "UPDATE apps SET anon_readable = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id, readable as i64],
        )?;
        Ok(n > 0)
    }

    /// Whether people who are not signed in may read the app (it must be public too).
    /// A missing app is not readable.
    pub fn app_anon_readable(&self, app_id: i64) -> Result<bool> {
        let conn = self.db();
        Ok(conn
            .query_row(
                "SELECT anon_readable FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                params![app_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            != 0)
    }

    /// Show (`true`) or hide the requests that made the app to the people it is
    /// public to. `false` when there is no such app.
    pub fn set_app_prompts_public(&self, app_id: i64, public: bool) -> Result<bool> {
        let conn = self.db();
        let n = conn.execute(
            "UPDATE apps SET prompts_public = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id, public as i64],
        )?;
        Ok(n > 0)
    }

    /// Whether the requests that made the app are shown with it once it is public.
    /// A missing app shows none.
    pub fn app_prompts_public(&self, app_id: i64) -> Result<bool> {
        let conn = self.db();
        Ok(conn
            .query_row(
                "SELECT prompts_public FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                params![app_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            != 0)
    }

    /// What the gallery says about the app, written as it is made public (cut to
    /// `DESCRIPTION_MAX` characters). An empty one removes it: the gallery then shows
    /// the first request, when the owner shares the requests. `false` when there is no
    /// such app.
    pub fn set_app_description(&self, app_id: i64, description: &str) -> Result<bool> {
        let text: String = description.trim().chars().take(DESCRIPTION_MAX).collect();
        let text = text.trim();
        let conn = self.db();
        let n = conn.execute(
            "UPDATE apps SET description = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id, (!text.is_empty()).then_some(text)],
        )?;
        Ok(n > 0)
    }

    /// The app's description for the gallery; `None` when it has none or is missing.
    pub fn app_description(&self, app_id: i64) -> Result<Option<String>> {
        let conn = self.db();
        Ok(conn
            .query_row(
                "SELECT description FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                params![app_id],
                |r| r.get::<_, Option<String>>(0),
            )
            .optional()?
            .flatten())
    }

    /// Keep the picture of the app (`None` removes it). `false` when there is no such app.
    pub fn set_app_thumb(&self, app_id: i64, data: Option<&str>) -> Result<bool> {
        let conn = self.db();
        let Some(data) = data else {
            conn.execute(
                "DELETE FROM app_thumbs WHERE app_id = ?1
                 AND EXISTS (SELECT 1 FROM apps WHERE id = ?1 AND owner = owner())",
                params![app_id],
            )?;
            return Ok(true);
        };
        let exists: bool = conn.query_row(
            "SELECT count(*) > 0 FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![app_id],
            |r| r.get(0),
        )?;
        if exists {
            conn.execute(
                "INSERT INTO app_thumbs(app_id, data, rev) VALUES (?1, ?2, ?3)
                 ON CONFLICT(app_id) DO UPDATE SET data = excluded.data, rev = excluded.rev",
                params![app_id, data, Self::thumb_rev(data)],
            )?;
        }
        Ok(exists)
    }

    /// The picture of the app, if one was taken.
    pub fn app_thumb(&self, app_id: i64) -> Result<Option<String>> {
        let conn = self.db();
        conn.query_row(
            "SELECT data FROM app_thumbs WHERE app_id = ?1
             AND EXISTS (SELECT 1 FROM apps WHERE id = ?1 AND owner = owner())",
            params![app_id],
            |r| r.get(0),
        )
        .optional()
    }

    /// Every picture there is, of the apps still in the library, in one query.
    pub fn app_thumbs(&self) -> Result<Vec<(i64, String)>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT t.app_id, t.data FROM app_thumbs t JOIN apps a ON a.id = t.app_id WHERE a.owner = owner() AND a.deleted_at IS NULL",
        )?;
        let rows = stmt.query_map(params![], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// The fingerprint of every picture there is, so that a client asks only for the ones
    /// it needs (`app_thumb`).
    pub fn app_thumb_revs(&self) -> Result<Vec<(i64, String)>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT t.app_id, t.rev FROM app_thumbs t JOIN apps a ON a.id = t.app_id
             WHERE a.owner = owner() AND a.deleted_at IS NULL AND t.rev IS NOT NULL",
        )?;
        let rows = stmt.query_map(params![], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// One setting of every owner in the file that has it: `(owner, value)`. Reads across
    /// owners, so it is for the server only, like `public_listing`.
    pub fn meta_of_everyone(&self, key: &str) -> Result<Vec<(String, String)>> {
        let conn = self.db();
        let mut stmt = conn.prepare("SELECT owner, value FROM meta WHERE key = ?1")?;
        let rows = stmt.query_map(params![key], |r| Ok((r.get(0)?, r.get(1)?)))?;
        rows.collect()
    }

    /// A short fingerprint of a picture (FNV-1a), kept with it so that clients can tell
    /// whether their copy is current without anyone reading the picture. `app_revs` uses
    /// it for apps too.
    pub(super) fn thumb_rev(data: &str) -> String {
        let mut h: u64 = 0xcbf29ce484222325;
        for b in data.bytes() {
            h = (h ^ b as u64).wrapping_mul(0x100000001b3);
        }
        format!("{h:016x}")
    }

    /// The public apps of every owner in the file, or of one. This reads across owners, so
    /// it is for the server to build its gallery from: it is not part of `Store`, and what
    /// it answers is not fit to show as it is (see `PublicListed`).
    pub fn public_listing(&self, owner: Option<&str>) -> Result<Vec<PublicListed>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT a.owner, a.id, a.title, a.prompt, a.created_at, a.last_used_at, a.category,
                    a.design_system, a.anon_readable, a.prompts_public, t.rev, a.description
             FROM apps a LEFT JOIN app_thumbs t ON t.app_id = a.id
             WHERE a.public = 1 AND a.deleted_at IS NULL AND (?1 IS NULL OR a.owner = ?1)",
        )?;
        let rows = stmt.query_map(params![owner], |r| {
            Ok(PublicListed {
                owner: r.get(0)?,
                id: r.get(1)?,
                title: r.get(2)?,
                prompt: r.get(3)?,
                created_at: r.get(4)?,
                last_used_at: r.get(5)?,
                category: r.get(6)?,
                design_system: r.get(7)?,
                anon_readable: r.get::<_, i64>(8)? != 0,
                prompts_public: r.get::<_, i64>(9)? != 0,
                thumb_rev: r.get(10)?,
                description: r.get(11)?,
            })
        })?;
        rows.collect()
    }

    /// Whether the app is shared. A missing app is private.
    pub fn app_public(&self, app_id: i64) -> Result<bool> {
        let conn = self.db();
        Ok(conn
            .query_row(
                "SELECT public FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                params![app_id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .unwrap_or(0)
            != 0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn apps_are_private_until_shared() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("timer", "Timer", "<p>t</p>", "p", "m", "en")
            .unwrap();
        assert!(!c.app_public(id).unwrap());
        assert!(c.set_app_public(id, true).unwrap());
        assert!(c.app_public(id).unwrap());
        assert!(c.list_apps().unwrap()[0].public);
        assert!(c.set_app_public(id, false).unwrap());
        assert!(!c.app_public(id).unwrap());
        assert!(!c.set_app_public(id + 99, true).unwrap());
        assert!(!c.app_anon_readable(id).unwrap());
        assert!(c.set_app_anon_readable(id, true).unwrap());
        assert!(c.app_anon_readable(id).unwrap());
        assert!(!c.set_app_anon_readable(id + 99, true).unwrap());
        assert!(!c.app_prompts_public(id).unwrap());
        assert!(c.set_app_prompts_public(id, true).unwrap());
        assert!(c.app_prompts_public(id).unwrap());
        assert!(!c.set_app_prompts_public(id + 99, true).unwrap());
        // The description: trimmed, cut to its length, and gone when left empty.
        assert_eq!(c.app_description(id).unwrap(), None);
        assert!(c.set_app_description(id, "  A timer for tea  ").unwrap());
        assert_eq!(
            c.app_description(id).unwrap().as_deref(),
            Some("A timer for tea")
        );
        assert!(c
            .set_app_description(id, &"x".repeat(DESCRIPTION_MAX + 9))
            .unwrap());
        assert_eq!(
            c.app_description(id).unwrap().unwrap().len(),
            DESCRIPTION_MAX
        );
        c.set_app_public(id, true).unwrap();
        let listed = c.public_listing(None).unwrap();
        assert_eq!(
            listed[0].description.as_ref().map(String::len),
            Some(DESCRIPTION_MAX)
        );
        assert!(c.set_app_description(id, " ").unwrap());
        assert_eq!(c.app_description(id).unwrap(), None);
        assert!(!c.set_app_description(id + 99, "x").unwrap());
    }

    #[test]
    fn the_public_listing_reads_across_owners_and_keeps_the_pictures_fingerprint() {
        let base = SqliteStore::in_memory();
        let (ann, bob) = (
            base.for_owner("ann").unwrap(),
            base.for_owner("bob").unwrap(),
        );
        let shared = ann
            .insert_app("a", "Shared", "<p>a</p>", "p", "m", "")
            .unwrap();
        ann.insert_app("b", "Private", "<p>b</p>", "p", "m", "")
            .unwrap();
        let other = bob
            .insert_app("c", "Other", "<p>c</p>", "p", "m", "")
            .unwrap();
        ann.set_app_public(shared, true).unwrap();
        bob.set_app_public(other, true).unwrap();
        ann.set_app_thumb(shared, Some("data:image/png;base64,AA"))
            .unwrap();

        let all = base.public_listing(None).unwrap();
        assert_eq!(all.len(), 2);
        let only_ann = base.public_listing(Some("ann")).unwrap();
        assert_eq!(only_ann.len(), 1);
        assert_eq!(only_ann[0].title, "Shared");
        let rev = only_ann[0].thumb_rev.clone().unwrap();

        ann.set_app_thumb(shared, Some("data:image/png;base64,BB"))
            .unwrap();
        assert_ne!(
            base.public_listing(Some("ann")).unwrap()[0].thumb_rev,
            Some(rev)
        );
        ann.set_app_thumb(shared, None).unwrap();
        assert_eq!(base.public_listing(Some("ann")).unwrap()[0].thumb_rev, None);
    }

    #[test]
    fn fingerprints_and_briefs_are_of_the_owners_own_apps() {
        let base = SqliteStore::in_memory();
        let (ann, bob) = (
            base.for_owner("ann").unwrap(),
            base.for_owner("bob").unwrap(),
        );
        let a = ann
            .insert_app("first", "A", "<p>a</p>", "p", "m", "")
            .unwrap();
        ann.update_app(a, "second", "<p>a2</p>", "p", "m").unwrap();
        let b = bob
            .insert_app("theirs", "B", "<p>b</p>", "p", "m", "")
            .unwrap();
        ann.set_app_thumb(a, Some("data:image/png;base64,AA"))
            .unwrap();
        bob.set_app_thumb(b, Some("data:image/png;base64,BB"))
            .unwrap();

        let revs = ann.app_thumb_revs().unwrap();
        assert_eq!(
            revs,
            [(a, SqliteStore::thumb_rev("data:image/png;base64,AA"))]
        );

        assert!(ann.list_apps().unwrap()[0].prompt.contains(" → "));
        let briefs = ann.app_briefs(10).unwrap();
        assert_eq!((briefs.len(), briefs[0].prompt.as_str()), (1, "first"));
        assert!(ann.app_briefs(0).unwrap().is_empty());

        // Pages of My Apps: search looks in every request, and what comes back is the first.
        let q = |f: fn(&mut crate::model::AppsQuery)| {
            let mut q = crate::model::AppsQuery {
                limit: Some(2),
                ..Default::default()
            };
            f(&mut q);
            ann.apps_page(&q).unwrap()
        };
        let page = q(|_| {});
        assert_eq!(
            (
                page.total,
                page.all,
                page.next,
                page.apps[0].prompt.as_str()
            ),
            (1, 1, None, "first")
        );
        assert_eq!(q(|q| q.q = "SECOND".into()).total, 1);
        assert_eq!(q(|q| q.q = "nothing".into()).total, 0);
        assert_eq!(q(|q| q.category = "other".into()).total, 1);
        assert_eq!(q(|q| q.category = "games".into()).total, 0);
        assert_eq!(q(|q| q.kind = "downloaded".into()).total, 0);
        let copied = ann
            .insert_app("über Uhr", "Ähre", "<p>c</p>", "shared", "", "")
            .unwrap();
        for i in 0..3 {
            ann.insert_app(
                &format!("n{i}"),
                &format!("N{i}"),
                &format!("<p>{i}</p>"),
                "p",
                "m",
                "",
            )
            .unwrap();
        }
        // Unicode in either direction, and the copies last whatever the order.
        assert_eq!(q(|q| q.q = "ÄHRE ÜBER".into()).total, 1);
        let all = ann.apps_page(&crate::model::AppsQuery::default()).unwrap();
        assert_eq!((all.total, all.apps.last().unwrap().id), (5, copied));
        assert!(all.apps.last().unwrap().downloaded);
        let first = q(|q| q.sort = "name".into());
        assert_eq!(
            (first.apps.len(), first.next, first.apps[0].title.as_str()),
            (2, Some(2), "A")
        );

        // Each app's fingerprint follows what the list shows of it, and is the owner's own.
        let rev = |s: &SqliteStore, id: i64| {
            s.app_revs()
                .unwrap()
                .into_iter()
                .find(|r| r.0 == id)
                .map(|r| r.1)
        };
        assert_eq!(ann.app_revs().unwrap().len(), 5);
        assert_eq!(bob.app_revs().unwrap().len(), 1);
        assert_eq!((rev(&bob, a), rev(&ann, b)), (None, None));
        let start = rev(&ann, a).unwrap();
        let other = rev(&ann, copied);
        assert_eq!(start, rev(&ann, a).unwrap());
        ann.set_app_title(a, "Renamed").unwrap();
        let renamed = rev(&ann, a).unwrap();
        assert_ne!(start, renamed);
        ann.touch(a).unwrap();
        let touched = rev(&ann, a).unwrap();
        assert_ne!(renamed, touched);
        ann.update_app(a, "third", "<p>3</p>", "p", "m").unwrap();
        assert_ne!(touched, rev(&ann, a).unwrap());
        assert_eq!(other, rev(&ann, copied)); // the others stay as they were

        // Asking by id gives what the list gives, full requests included, of the owner's own.
        let got = ann.apps_by_ids(&[a, b, copied, a + 9999]).unwrap();
        let listed = ann.list_apps().unwrap();
        assert_eq!(got.len(), 2);
        for app in &got {
            let same = listed.iter().find(|l| l.id == app.id).unwrap();
            assert_eq!(
                serde_json::to_value(app).unwrap(),
                serde_json::to_value(same).unwrap()
            );
        }
        assert!(got
            .iter()
            .find(|g| g.id == a)
            .unwrap()
            .prompt
            .ends_with(" → third"));
        assert!(got.iter().find(|g| g.id == copied).unwrap().downloaded);
        assert!(bob.apps_by_ids(&[a]).unwrap().is_empty());
        assert!(ann.apps_by_ids(&[]).unwrap().is_empty());
        assert_eq!(ann.apps_by_ids(&[a; 500]).unwrap().len(), 1);
        assert!(ann.apps_by_ids(&[a; 501]).is_err());

        // A deleted app is in neither, and comes back with its restoring.
        let gone = ann
            .insert_app("gone", "Gone", "<p>g</p>", "p", "m", "")
            .unwrap();
        assert!(rev(&ann, gone).is_some());
        ann.delete_current(gone).unwrap();
        assert_eq!(rev(&ann, gone), None);
        assert!(ann.apps_by_ids(&[gone]).unwrap().is_empty());

        // Pages of stored files.
        for name in ["b.txt", "A.txt", "c.txt"] {
            let f = crate::files::NewVFile {
                name: name.into(),
                mime: "text/plain".into(),
                description: String::new(),
                tags: Vec::new(),
                source: crate::files::ADDED_BY_USER.into(),
                source_path: None,
                original_modified_at: None,
                folder_id: None,
            };
            ann.vfile_insert(&f, name.as_bytes()).unwrap();
        }
        let files = |sort: &str, desc: bool, offset: usize, words: &str| {
            let q = crate::files::VFileQuery {
                sort: sort.into(),
                desc,
                offset,
                q: words.into(),
                limit: Some(2),
                ..Default::default()
            };
            ann.vfile_page(&q).unwrap()
        };
        let page = files("name", false, 0, "");
        assert_eq!(
            (page.total, page.next, page.files[0].name.as_str()),
            (3, Some(2), "A.txt")
        );
        let rest = files("name", false, 2, "");
        assert_eq!((rest.next, rest.files[0].name.as_str()), (None, "c.txt"));
        assert_eq!(files("name", true, 0, "").files[0].name, "c.txt");
        assert_eq!(files("name", false, 0, "B.TXT").total, 1);
        assert_eq!(
            bob.vfile_page(&crate::files::VFileQuery::default())
                .unwrap()
                .total,
            0
        );

        ann.meta_set("k", "1");
        bob.meta_set("k", "2");
        let mut all = base.meta_of_everyone("k").unwrap();
        all.sort();
        assert_eq!(
            all,
            [
                ("ann".to_string(), "1".to_string()),
                ("bob".to_string(), "2".to_string())
            ]
        );
    }

    #[test]
    fn citations_are_saved_with_the_app() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("rome", "Rome", "<p>r</p>", "p", "m", "en")
            .unwrap();
        assert_eq!(c.app_citations(id).unwrap(), None);
        let list = r#"[{"id":1,"title":"SPQR","claim":"founding"}]"#;
        assert!(c.set_app_citations(id, list).unwrap());
        assert_eq!(c.app_citations(id).unwrap().as_deref(), Some(list));
        assert!(!c.set_app_citations(id + 99, list).unwrap());
        assert_eq!(c.app_citations(id + 99).unwrap(), None);
    }

    #[test]
    fn an_app_keeps_the_design_system_of_its_last_turn() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("tune", "Tune", "<p>t</p>", "p", "m", "en")
            .unwrap();
        assert_eq!(c.list_apps().unwrap()[0].design_system, None);
        assert!(c.set_app_design_system(id, Some("Luminous Docs")).unwrap());
        assert_eq!(
            c.list_apps().unwrap()[0].design_system.as_deref(),
            Some("Luminous Docs")
        );
        assert!(c.set_app_design_system(id, None).unwrap());
        assert_eq!(c.list_apps().unwrap()[0].design_system, None);
        assert!(!c
            .set_app_design_system(id + 99, Some("Luminous Docs"))
            .unwrap());
    }

    #[test]
    fn categories_come_from_the_table() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("tune", "Tune", "<p>t</p>", "p", "m", "en")
            .unwrap();
        let defaults = c.categories().unwrap();
        assert_eq!(defaults[..3], ["games", "stories", "tools"]);
        assert_eq!(defaults.last().map(String::as_str), Some("other"));
        assert!(defaults.contains(&"music".to_string()));
        assert!(c.set_app_category(id, "podcasts").is_err());
        assert!(c.set_app_category(id, "music").unwrap());
        assert_eq!(c.list_apps().unwrap()[0].category.as_deref(), Some("music"));
        // A row added by hand is allowed; "other" stays last whatever its position.
        {
            let conn = c.db();
            conn.execute(
                "INSERT INTO categories(id, position) VALUES ('podcasts', 50)",
                params![],
            )
            .unwrap();
            conn.execute(
                "UPDATE categories SET position = 1 WHERE id = 'other'",
                params![],
            )
            .unwrap();
        }
        assert!(c.set_app_category(id, "podcasts").unwrap());
        let list = c.categories().unwrap();
        assert_eq!(
            (list.len(), list.last().unwrap().as_str()),
            (defaults.len() + 1, "other")
        );
    }

    #[test]
    fn a_completed_app_stays_as_it_is_until_marked_editable() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("tune", "Tune", "<p>1</p>", "p", "m", "en")
            .unwrap();
        c.update_app(id, "louder", "<p>2</p>", "p", "m").unwrap();
        assert!(!c.app_completed(id).unwrap());
        assert!(c.set_app_completed(id, true).unwrap());
        assert!(c.app_completed(id).unwrap());
        assert!(c.list_apps().unwrap()[0].completed);
        let refused = |r: crate::db::Result<_>| {
            assert_eq!(r.err().map(|e| e.to_string()).as_deref(), Some(crate::model::APP_COMPLETED))
        };
        refused(c.update_app(id, "softer", "<p>3</p>", "p", "m").map(|_| ()));
        refused(c.edit_app(id, "edit", "<p>3</p>", None).map(|_| ()));
        refused(c.step_version(id, -1).map(|_| ()));
        let first = c.versions(id).unwrap().unwrap().versions[0].id;
        refused(c.restore_version(id, first).map(|_| ()));
        refused(c.delete_current(id).map(|_| ()));
        assert_eq!(c.get(id).unwrap().unwrap().html, "<p>2</p>");
        // A rename is not a change to what the app is.
        assert!(c.set_app_title(id, "Song").unwrap());
        assert!(c.set_app_completed(id, false).unwrap());
        c.update_app(id, "softer", "<p>3</p>", "p", "m").unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().html, "<p>3</p>");
        assert!(!c.set_app_completed(id + 99, true).unwrap());
    }

    #[test]
    fn opening_a_library_adds_missing_default_categories() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        std::fs::create_dir_all(&dir).unwrap();
        let path = dir.join("library.sqlite");
        let _ = std::fs::remove_file(&path);
        drop(SqliteStore::open(path.clone()).unwrap());
        rusqlite::Connection::open(&path)
            .unwrap()
            .execute("DELETE FROM categories WHERE id = 'music'", [])
            .unwrap();
        let c = SqliteStore::open(path).unwrap();
        assert!(c.categories().unwrap().contains(&"music".to_string()));
        drop(c);
    }
}
