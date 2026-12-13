//! Prompts and apps: logging requests, saving, updating and editing apps, their windows, the list.

use super::SqliteStore;
use crate::db::{Db, Optional, Result};
use crate::model::*;
use crate::params;
use crate::screen::{Window, Windows};

impl SqliteStore {
    pub fn log_prompt(&self, text: &str) -> Result<i64> {
        self.db().insert(
            "INSERT INTO prompts(owner, text, created_at) VALUES (owner(), ?1, ?2)",
            params![text, now()],
        )
    }

    pub fn link_prompt(&self, prompt_id: i64, app_id: i64, from_cache: bool) -> Result<()> {
        self.db().execute(
            "UPDATE prompts SET app_id = ?2, from_cache = ?3 WHERE id = ?1 AND owner = owner()
             AND EXISTS (SELECT 1 FROM apps WHERE id = ?2 AND owner = owner())",
            params![prompt_id, app_id, from_cache],
        )?;
        Ok(())
    }

    pub fn insert_app(
        &self,
        prompt: &str,
        title: &str,
        html: &str,
        provider: &str,
        model: &str,
        language: &str,
    ) -> Result<i64> {
        let conn = self.db();
        let t = now();
        // The interface language the app was created in; "" (unknown) is stored as NULL.
        let language = (!language.is_empty()).then(|| language.to_string());
        let id = conn.insert(
            "INSERT INTO apps(owner, prompt, prompt_norm, title, html, provider, model, created_at, updated_at, last_used_at, use_count, language)
             VALUES (owner(), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?7, ?7, 1, ?8)",
            params![prompt, normalize(prompt), title, html, provider, model, t, language],
        )?;
        Self::record_version(&conn, id, "created", prompt, provider, model, None)?;
        Ok(id)
    }

    /// Give an app a new request (what the library matches on) and title.
    pub fn set_prompt(&self, id: i64, prompt: &str, title: &str) -> Result<()> {
        self.db().execute(
            "UPDATE apps SET prompt = ?2, prompt_norm = ?3, title = ?4, updated_at = ?5, last_used_at = ?5 WHERE id = ?1 AND owner = owner()",
            params![id, prompt, normalize(prompt), title, now()],
        )?;
        Ok(())
    }

    /// Rename an app. `false` when there is no such app.
    pub fn set_app_title(&self, id: i64, title: &str) -> Result<bool> {
        let n = self.db().execute(
            "UPDATE apps SET title = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![id, title],
        )?;
        Ok(n > 0)
    }

    /// Mark the app completed (`true`: frozen, see `ensure_editable`) or editable
    /// again. `false` when there is no such app.
    pub fn set_app_completed(&self, id: i64, completed: bool) -> Result<bool> {
        let n = self.db().execute(
            "UPDATE apps SET completed = ?2 WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            params![id, completed as i64],
        )?;
        Ok(n > 0)
    }

    /// Whether the app is marked completed (`false` when there is no such app).
    pub fn app_completed(&self, id: i64) -> Result<bool> {
        Ok(self
            .db()
            .query_row(
                "SELECT completed FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                params![id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|c| c != 0))
    }

    /// An error when the app is marked completed: what would change what it is
    /// (a refinement, an edit, another version) waits until it is unlocked (App > Edit).
    pub(super) fn ensure_editable(conn: &Db, id: i64) -> Result<()> {
        let completed = conn
            .query_row(
                "SELECT completed FROM apps WHERE id = ?1 AND owner = owner()",
                params![id],
                |r| r.get::<_, i64>(0),
            )
            .optional()?
            .is_some_and(|c| c != 0);
        if completed {
            return Err(crate::db::msg(APP_COMPLETED));
        }
        Ok(())
    }

    /// Replace an app with its refined version, appending the refinement
    /// request to its prompt chain ("tic tac toe → bigger board"). The previous
    /// state stays behind as an older version.
    pub fn update_app(
        &self,
        id: i64,
        refinement: &str,
        html: &str,
        provider: &str,
        model: &str,
    ) -> Result<()> {
        let conn = self.db();
        Self::ensure_editable(&conn, id)?;
        let old: String = conn.query_row(
            "SELECT prompt FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            [id],
            |r| r.get(0),
        )?;
        let prompt = format!("{old} → {}", refinement.trim());
        conn.execute(
            "UPDATE apps SET prompt = ?2, prompt_norm = ?3, html = ?4, updated_at = ?5, last_used_at = ?5 WHERE id = ?1 AND owner = owner()",
            params![id, prompt, normalize(&prompt), html, now()],
        )?;
        Self::record_version(
            &conn,
            id,
            "refined",
            refinement.trim(),
            provider,
            model,
            None,
        )
    }

    /// Save edited HTML (and optionally a new title) as the app's newest
    /// version, appending `request` to its prompt chain like a refinement.
    /// `None` when the app does not exist, `Some(false)` when the HTML and
    /// title are what it already has (nothing is saved), else `Some(true)`.
    pub fn edit_app(
        &self,
        id: i64,
        request: &str,
        html: &str,
        title: Option<&str>,
    ) -> Result<Option<bool>> {
        let conn = self.db();
        let Some((old, old_title, old_html)): Option<(String, String, String)> = conn
            .query_row(
                "SELECT prompt, title, html FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        Self::ensure_editable(&conn, id)?;
        // Nothing to save: leave the app and its history exactly as they are.
        if old_html == html && title.map_or(true, |t| t == old_title) {
            return Ok(Some(false));
        }
        let request = request.trim();
        let prompt = format!("{old} → {request}");
        let tx = conn.begin()?;
        tx.execute(
            "UPDATE apps SET prompt = ?2, prompt_norm = ?3, html = ?4, title = coalesce(?5, title),
                 updated_at = ?6, last_used_at = ?6 WHERE id = ?1",
            params![id, prompt, normalize(&prompt), html, title, now()],
        )?;
        Self::record_version(&tx, id, "edited", request, "editor", "", None)?;
        tx.commit()?;
        Ok(Some(true))
    }

    /// Every app that matches `query` (all when empty) with its size and
    /// version count, most recently changed first.
    pub fn app_infos(&self, query: &str, limit: usize) -> Result<Vec<serde_json::Value>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT a.id, a.title, a.prompt, length(CAST(a.html AS BLOB)), a.use_count,
                    a.created_at, a.updated_at, a.last_used_at,
                    (SELECT count(*) FROM app_versions v WHERE v.app_id = a.id AND v.deleted_at IS NULL)
             FROM apps a
             WHERE a.owner = owner() AND a.deleted_at IS NULL AND (?1 = '' OR instr(lower(a.title || ' ' || a.prompt), lower(?1)) > 0)
             ORDER BY a.updated_at DESC LIMIT ?2",
        )?;
        let rows = stmt.query_map(params![query.trim(), limit as i64], |r| {
            Ok(serde_json::json!({
                "id": r.get::<_, i64>(0)?,
                "title": r.get::<_, String>(1)?,
                "prompt": r.get::<_, String>(2)?,
                "html_bytes": r.get::<_, i64>(3)?,
                "use_count": r.get::<_, i64>(4)?,
                "created_at": r.get::<_, i64>(5)?,
                "updated_at": r.get::<_, i64>(6)?,
                "last_used_at": r.get::<_, i64>(7)?,
                "versions": r.get::<_, i64>(8)?,
            }))
        })?;
        rows.collect()
    }

    /// An app's title, prompt chain and HTML: the current ones, or those of
    /// version number `version`. Also returns the version number it is.
    pub fn app_source(
        &self,
        id: i64,
        version: Option<i64>,
    ) -> Result<Option<(String, String, String, i64)>> {
        let conn = self.db();
        match version {
            None => conn
                .query_row(
                    "SELECT a.title, a.prompt, a.html, coalesce((SELECT max(version) FROM app_versions WHERE app_id = a.id AND deleted_at IS NULL), 0)
                     FROM apps a WHERE a.id = ?1 AND a.owner = owner() AND a.deleted_at IS NULL",
                    [id],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional(),
            Some(v) => conn
                .query_row(
                    "SELECT title, prompt, html, version FROM app_versions
                     WHERE app_id = ?1 AND version = ?2 AND deleted_at IS NULL
                       AND EXISTS (SELECT 1 FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL)",
                    [id, v],
                    |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
                )
                .optional(),
        }
    }

    pub fn touch(&self, id: i64) -> Result<()> {
        self.db().execute(
            "UPDATE apps SET last_used_at = ?2, use_count = use_count + 1 WHERE id = ?1 AND owner = owner()",
            params![id, now()],
        )?;
        Ok(())
    }

    pub fn get(&self, id: i64) -> Result<Option<CachedApp>> {
        let conn = self.db();
        let Some((title, html)) = conn
            .query_row(
                "SELECT title, html FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                params![id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let windows = Self::load_windows(&conn, id)?;
        Ok(Some(CachedApp {
            id,
            title,
            html,
            windows,
        }))
    }

    fn load_windows(conn: &Db, app_id: i64) -> Result<Windows> {
        let mut stmt =
            conn.prepare("SELECT title, html FROM app_windows WHERE app_id = ?1 ORDER BY idx")?;
        let extra: Vec<Window> = stmt
            .query_map([app_id], |r| {
                Ok(Window {
                    title: r.get(0)?,
                    html: r.get(1)?,
                    shell: false,
                })
            })?
            .collect::<Result<_>>()?;
        let layout: Option<String> =
            conn.query_row("SELECT layout FROM apps WHERE id = ?1", [app_id], |r| {
                r.get(0)
            })?;
        let saved = layout
            .map(|l| crate::screen::parse_layout(&l))
            .unwrap_or_default();
        Ok(Windows::from_saved(extra, saved))
    }

    /// Title and request chain of a saved app.
    pub fn meta(&self, id: i64) -> Result<Option<(String, String)>> {
        self.db()
            .query_row(
                "SELECT title, prompt FROM apps WHERE id = ?1 AND owner = owner()",
                [id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
    }

    /// Every saved app (without its HTML), most recently used first.
    pub fn list_apps(&self) -> Result<Vec<AppSummary>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT id, title, prompt, use_count, created_at, last_used_at, language, public, provider = 'shared', category, design_system, completed FROM apps
             WHERE owner = owner() AND deleted_at IS NULL ORDER BY last_used_at DESC",
        )?;
        let rows = stmt.query_map(params![], |r| {
            Ok(AppSummary {
                id: r.get(0)?,
                title: r.get(1)?,
                prompt: r.get(2)?,
                use_count: r.get(3)?,
                created_at: r.get(4)?,
                last_used_at: r.get(5)?,
                language: r.get(6)?,
                public: r.get::<_, i64>(7)? != 0,
                downloaded: r.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
                category: r.get(9)?,
                design_system: r.get(10)?,
                completed: r.get::<_, i64>(11)? != 0,
            })
        })?;
        rows.collect()
    }

    /// The most recently used `limit` apps, each with only the first request of its chain:
    /// for what shows a list of apps but does not search or show their whole history.
    pub fn app_briefs(&self, limit: usize) -> Result<Vec<AppSummary>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT id, title, substr(prompt, 1, instr(prompt || ' → ', ' → ') - 1), use_count, created_at, last_used_at,
                    language, public, provider = 'shared', category, design_system, completed FROM apps
             WHERE owner = owner() AND deleted_at IS NULL ORDER BY last_used_at DESC LIMIT ?1",
        )?;
        let rows = stmt.query_map(params![limit as i64], Self::brief_row)?;
        rows.collect()
    }

    fn brief_row(r: &crate::db::Row) -> Result<AppSummary> {
        Ok(AppSummary {
            id: r.get(0)?,
            title: r.get(1)?,
            prompt: r.get(2)?,
            use_count: r.get(3)?,
            created_at: r.get(4)?,
            last_used_at: r.get(5)?,
            language: r.get(6)?,
            public: r.get::<_, i64>(7)? != 0,
            downloaded: r.get::<_, Option<i64>>(8)?.unwrap_or(0) != 0,
            category: r.get(9)?,
            design_system: r.get(10)?,
            completed: r.get::<_, i64>(11)? != 0,
        })
    }

    /// One page of My Apps: the ones made here first, then the ones copied, each with
    /// only its first request, though a search looks in all of them.
    pub fn apps_page(&self, q: &AppsQuery) -> Result<AppsPage> {
        use crate::db::ToValue;
        let owned = "owner = owner() AND deleted_at IS NULL";
        let mut filter = String::from(owned);
        let mut args: Vec<crate::db::Value> = Vec::new();
        for w in q.q.split_whitespace() {
            let w = w
                .to_lowercase()
                .replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_");
            args.push(format!("%{w}%").to_value());
            filter.push_str(&format!(
                " AND unicode_lower(title || ' ' || prompt) LIKE ?{} ESCAPE '\\'",
                args.len()
            ));
        }
        match q.category.as_str() {
            "" => {}
            "other" => filter.push_str(
                " AND (category IS NULL OR category = 'other' OR category NOT IN (SELECT id FROM categories))",
            ),
            c => {
                args.push(c.to_string().to_value());
                filter.push_str(&format!(" AND category = ?{}", args.len()));
            }
        }
        const COPIED: &str = "coalesce(provider = 'shared', 0)";
        match q.kind.as_str() {
            "mine" => filter.push_str(&format!(" AND {COPIED} = 0")),
            "downloaded" => filter.push_str(&format!(" AND {COPIED} = 1")),
            _ => {}
        }
        let order = match q.sort.as_str() {
            "used" => "use_count DESC, last_used_at DESC",
            "newest" => "created_at DESC",
            "name" => "title COLLATE NOCASE",
            _ => "last_used_at DESC",
        };
        let conn = self.db();
        let count = |filter: &str, args: Vec<crate::db::Value>| -> Result<usize> {
            conn.query_row(
                &format!("SELECT count(*) FROM apps WHERE {filter}"),
                args,
                |r| r.get::<_, i64>(0),
            )
            .map(|n| n as usize)
        };
        let all = count(owned, Vec::new())?;
        let total = count(&filter, args.clone())?;
        let mut stmt = conn.prepare(&format!(
            "SELECT id, title, substr(prompt, 1, instr(prompt || ' → ', ' → ') - 1), use_count, created_at, last_used_at,
                    language, public, provider = 'shared', category, design_system, completed FROM apps
             WHERE {filter} ORDER BY {COPIED}, {order}, id DESC LIMIT {} OFFSET {}",
            q.take(),
            q.offset
        ))?;
        let apps: Vec<AppSummary> = stmt
            .query_map(args, Self::brief_row)?
            .collect::<Result<_>>()?;
        let next = (q.offset + apps.len() < total).then_some(q.offset + apps.len());
        Ok(AppsPage {
            apps,
            next,
            total,
            all,
        })
    }

    /// A fingerprint of every app, changing when what `list_apps` answers for it does, so
    /// that a copy of the list asks only for the apps that changed (`apps_by_ids`).
    pub fn app_revs(&self) -> Result<Vec<(i64, String)>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT id, title || '|' || length(prompt) || '|' || updated_at || '|' || use_count || '|' || last_used_at || '|' || public
                    || '|' || coalesce(category, '') || '|' || coalesce(design_system, '') || '|' || coalesce(provider, '')
                    || '|' || coalesce(language, '') || '|' || completed
             FROM apps WHERE owner = owner() AND deleted_at IS NULL ORDER BY id",
        )?;
        let rows = stmt.query_map(params![], |r| {
            Ok((r.get(0)?, Self::thumb_rev(&r.get::<_, String>(1)?)))
        })?;
        rows.collect()
    }

    /// The apps with these ids, as `list_apps` gives them; ones that are not this owner's,
    /// or are deleted, are left out. Too many ids is an error rather than a shorter answer,
    /// which would read as those apps being gone: a client sends them in chunks.
    pub fn apps_by_ids(&self, ids: &[i64]) -> Result<Vec<AppSummary>> {
        use crate::db::ToValue;
        const MOST: usize = 500;
        if ids.len() > MOST {
            return Err(crate::db::msg(format!(
                "at most {MOST} apps can be asked for at once"
            )));
        }
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let marks: Vec<String> = (1..=ids.len()).map(|i| format!("?{i}")).collect();
        let args: Vec<crate::db::Value> = ids.iter().map(|id| id.to_value()).collect();
        let conn = self.db();
        let mut stmt = conn.prepare(&format!(
            "SELECT id, title, prompt, use_count, created_at, last_used_at, language, public, provider = 'shared', category, design_system, completed FROM apps
             WHERE owner = owner() AND deleted_at IS NULL AND id IN ({}) ORDER BY last_used_at DESC",
            marks.join(",")
        ))?;
        let rows = stmt.query_map(args, Self::brief_row)?;
        rows.collect()
    }

    /// Save the extra windows of the app as they are now (none: all closed).
    /// They are not part of the app's history: no version is recorded, the
    /// app's "changed" date stays, and restoring a version leaves them alone.
    pub fn set_windows(&self, app_id: i64, windows: &Windows) -> Result<()> {
        let conn = self.db();
        let exists: bool = conn.query_row(
            "SELECT count(*) > 0 FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
            [app_id],
            |r| r.get(0),
        )?;
        if !exists || Self::load_windows(&conn, app_id)? == *windows {
            return Ok(());
        }
        let tx = conn.begin()?;
        tx.execute("DELETE FROM app_windows WHERE app_id = ?1", [app_id])?;
        for (i, w) in windows.extra.iter().enumerate() {
            tx.execute(
                "INSERT INTO app_windows(app_id, idx, title, html) VALUES (?1, ?2, ?3, ?4)",
                params![app_id, i as i64 + 1, w.title, w.html],
            )?;
        }
        tx.execute(
            "UPDATE apps SET layout = ?2 WHERE id = ?1 AND owner = owner()",
            params![app_id, windows.layout_json()],
        )?;
        tx.commit()
    }

    /// Remove one app. Its prompts stay in the history (unlinked).
    pub fn delete_app(&self, id: i64) -> Result<bool> {
        let n = self
            .db()
            .execute("DELETE FROM apps WHERE id = ?1 AND owner = owner()", [id])?;
        Ok(n > 0)
    }

    pub fn count_apps(&self) -> Result<i64> {
        self.db().query_row(
            "SELECT COUNT(*) FROM apps WHERE owner = owner() AND deleted_at IS NULL",
            params![],
            |r| r.get(0),
        )
    }

    pub fn clear_apps(&self) -> Result<()> {
        // A trigger takes each app out of the search index; rebuilding it would read everyone's.
        self.db()
            .execute_batch("DELETE FROM apps WHERE owner = owner();")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn records_the_language_an_app_was_created_in() {
        let c = SqliteStore::in_memory();
        c.insert_app("une horloge", "Horloge", "<p>h</p>", "p", "m", "fr-ca")
            .unwrap();
        c.insert_app("a clock", "Clock", "<p>c</p>", "p", "m", "")
            .unwrap();
        let apps = c.list_apps().unwrap();
        let lang = |t: &str| apps.iter().find(|a| a.title == t).unwrap().language.clone();
        assert_eq!(lang("Horloge").as_deref(), Some("fr-ca"));
        assert_eq!(lang("Clock"), None); // unknown
        assert_eq!(
            c.rank("une horloge", 0.5, 5).unwrap()[0]
                .app
                .language
                .as_deref(),
            Some("fr-ca")
        );
    }

    #[test]
    fn saves_the_extra_windows_without_tracking_them() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("editor", "Editor", "<p>left</p>", "p", "m", "")
            .unwrap();
        let win = |n: &str| Window {
            title: n.into(),
            html: format!("<p>{n}</p>"),
            shell: false,
        };
        let mut screen = Windows::default();
        screen.set(1, win("preview"), None, 3).unwrap();
        screen.set(2, win("console"), None, 3).unwrap();
        screen.resize(&[], &[50.0, 30.0, 20.0]).unwrap();
        c.set_windows(id, &screen).unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().windows, screen);
        assert_eq!(screen.describe(), "right[50% 0, 30% 1, 20% 2]");

        // Changing them records nothing: only the app itself has a history.
        screen.close(1).unwrap();
        screen.set(2, win("notes"), None, 3).unwrap();
        c.set_windows(id, &screen).unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().windows, screen);
        assert_eq!(c.versions(id).unwrap().unwrap().versions.len(), 1);

        // Refining or restoring the app leaves the windows as they are.
        c.update_app(id, "dark", "<p>dark</p>", "p", "m").unwrap();
        assert_eq!(c.versions(id).unwrap().unwrap().versions.len(), 2);
        let v1 = c.version_row(id, 1).unwrap();
        c.restore_version(id, v1).unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().windows, screen);

        // Closing them all is saved too, and deleting the app takes them along.
        c.set_windows(id, &Windows::default()).unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().windows, Windows::default());
        c.set_windows(id, &screen).unwrap();
        assert!(c.delete_app(id).unwrap());
        let left: i64 = c
            .db()
            .query_row("SELECT count(*) FROM app_windows", params![], |r| r.get(0))
            .unwrap();
        assert_eq!(left, 0);
    }

    #[test]
    fn cleans_leaked_markup_from_titles() {
        let raw = "Tic Tac Toe</parameter>
<parameter=html>
<!DOCTYPE html><html>…";
        assert_eq!(clean_title(raw, "", "x"), "Tic Tac Toe");
        assert_eq!(
            clean_title("", "<html><head><TITLE>Timer</TITLE>", "x"),
            "Timer"
        );
        assert_eq!(
            clean_title("  ", "<div></div>", "a clock → bigger"),
            "a clock"
        );
        assert_eq!(clean_title("\"Converter\"", "", ""), "Converter");
    }
}
