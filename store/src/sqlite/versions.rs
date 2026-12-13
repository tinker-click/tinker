//! App versions: recording, listing, comparing and restoring them.

use super::SqliteStore;
use crate::db::{Db, Optional, Result};
use crate::model::*;
use crate::params;

impl SqliteStore {
    /// The row id of version number `version` of an app.
    pub fn version_row(&self, app_id: i64, version: i64) -> Option<i64> {
        self.db()
            .query_row(
                "SELECT id FROM app_versions WHERE app_id = ?1 AND version = ?2 AND deleted_at IS NULL
                 AND EXISTS (SELECT 1 FROM apps WHERE id = ?1 AND owner = owner())",
                [app_id, version],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Snapshot the app as it now stands in `apps` as its newest version.
    /// Nothing is added when neither the HTML nor the title changed.
    pub(super) fn record_version(
        conn: &Db,
        app_id: i64,
        kind: &str,
        request: &str,
        provider: &str,
        model: &str,
        restored_from: Option<i64>,
    ) -> Result<()> {
        let (prompt, title, html): (String, String, String) = conn.query_row(
            "SELECT prompt, title, html FROM apps WHERE id = ?1 AND owner = owner()",
            [app_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let prev: Option<(i64, String, String)> = conn
            .query_row(
                "SELECT version, title, html FROM app_versions
                 WHERE app_id = ?1 AND deleted_at IS NULL
                 ORDER BY version DESC LIMIT 1",
                [app_id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .optional()?;
        if matches!(&prev, Some((_, t, h)) if *t == title && *h == html) {
            return Ok(());
        }
        // Numbers are never reused, even those of deleted versions.
        let next_version: i64 = conn.query_row(
            "SELECT coalesce(max(version), 0) + 1 FROM app_versions WHERE app_id = ?1",
            [app_id],
            |r| r.get(0),
        )?;
        let (added, removed) = crate::diff::stats(prev.as_ref().map_or("", |p| &p.2), &html);
        conn.execute(
            "INSERT INTO app_versions(app_id, version, kind, request, prompt, title, html, html_bytes,
                 sha256, lines_added, lines_removed, provider, model, restored_from, created_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15)",
            params![
                app_id,
                next_version,
                kind,
                request,
                prompt,
                title,
                html,
                html.len() as i64,
                crate::files::sha256_hex(html.as_bytes()),
                added,
                removed,
                provider,
                model,
                restored_from,
                now(),
            ],
        )?;
        Ok(())
    }

    /// All versions of an app, newest first.
    pub fn versions(&self, app_id: i64) -> Result<Option<VersionList>> {
        let marked: Option<i64> = self
            .meta_get(&format!("rev.{app_id}"))
            .and_then(|v| v.parse().ok());
        let conn = self.db();
        let Some((title, prompt)) = conn
            .query_row(
                "SELECT title, prompt FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                [app_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let mut stmt = conn.prepare(
            "SELECT id, version, kind, request, title, html_bytes, lines_added, lines_removed,
                    coalesce(provider, ''), coalesce(model, ''), restored_from, created_at
             FROM app_versions WHERE app_id = ?1 AND deleted_at IS NULL ORDER BY version DESC",
        )?;
        let mut versions: Vec<VersionSummary> = stmt
            .query_map([app_id], |r| {
                Ok(VersionSummary {
                    id: r.get(0)?,
                    version: r.get(1)?,
                    kind: r.get(2)?,
                    request: r.get(3)?,
                    title: r.get(4)?,
                    html_bytes: r.get(5)?,
                    lines_added: r.get(6)?,
                    lines_removed: r.get(7)?,
                    provider: r.get(8)?,
                    model: r.get(9)?,
                    restored_from: r.get(10)?,
                    created_at: r.get(11)?,
                    current: false,
                })
            })?
            .collect::<Result<_>>()?;
        // The newest version holding what the app now is: not the newest one
        // after an undo.
        let shown: Option<i64> = conn.query_row(
            "SELECT max(v.version) FROM app_versions v JOIN apps a ON a.id = v.app_id
             WHERE v.app_id = ?1 AND v.deleted_at IS NULL AND v.title = a.title AND v.html = a.html",
            [app_id],
            |r| r.get(0),
        )?;
        let shown = marked
            .filter(|m| versions.iter().any(|v| v.version == *m))
            .filter(|m| conn
                .query_row(
                    "SELECT 1 FROM app_versions v JOIN apps a ON a.id = v.app_id
                     WHERE v.app_id = ?1 AND v.version = ?2 AND v.title = a.title AND v.html = a.html",
                    [app_id, *m],
                    |_| Ok(()),
                )
                .optional()
                .ok()
                .flatten()
                .is_some())
            .or(shown);
        let at = versions
            .iter()
            .position(|v| Some(v.version) == shown)
            .unwrap_or(0);
        if let Some(v) = versions.get_mut(at) {
            v.current = true;
        }
        Ok(Some(VersionList {
            app_id,
            title,
            prompt,
            versions,
        }))
    }

    /// What a version changed compared with the one before it.
    pub fn version_diff(&self, app_id: i64, version_id: i64) -> Result<Option<VersionDiff>> {
        let conn = self.db();
        let Some((version, html)) = conn
            .query_row(
                "SELECT version, html FROM app_versions WHERE id = ?1 AND app_id = ?2 AND deleted_at IS NULL
                 AND EXISTS (SELECT 1 FROM apps WHERE id = ?2 AND owner = owner())",
                [version_id, app_id],
                |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let prev: Option<(i64, String)> = conn
            .query_row(
                "SELECT version, html FROM app_versions WHERE app_id = ?1 AND version < ?2 AND deleted_at IS NULL
                 ORDER BY version DESC LIMIT 1",
                [app_id, version],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;
        let lines = crate::diff::unified(prev.as_ref().map_or("", |p| &p.1), &html);
        Ok(Some(VersionDiff {
            version,
            against: prev.map(|p| p.0),
            lines,
        }))
    }

    /// Make an older version the current app again. Nothing is lost: the
    /// restored state is saved as a new, newest version.
    pub fn restore_version(&self, app_id: i64, version_id: i64) -> Result<Option<i64>> {
        let conn = self.db();
        Self::ensure_editable(&conn, app_id)?;
        let Some((version, title, prompt, html, request, provider, model)) = conn
            .query_row(
                "SELECT version, title, prompt, html, request, coalesce(provider, ''), coalesce(model, '')
                 FROM app_versions WHERE id = ?1 AND app_id = ?2 AND deleted_at IS NULL
                   AND EXISTS (SELECT 1 FROM apps WHERE id = ?2 AND owner = owner())",
                [version_id, app_id],
                |r| {
                    Ok((
                        r.get::<_, i64>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, String>(3)?,
                        r.get::<_, String>(4)?,
                        r.get::<_, String>(5)?,
                        r.get::<_, String>(6)?,
                    ))
                },
            )
            .optional()?
        else {
            return Ok(None);
        };
        let tx = conn.begin()?;
        tx.execute(
            "UPDATE apps SET title = ?2, prompt = ?3, prompt_norm = ?4, html = ?5, updated_at = ?6, last_used_at = ?6
             WHERE id = ?1 AND owner = owner()",
            params![app_id, title, prompt, normalize(&prompt), html, now()],
        )?;
        Self::record_version(
            &tx,
            app_id,
            "restored",
            &request,
            &provider,
            &model,
            Some(version),
        )?;
        tx.commit()?;
        Ok(Some(version))
    }

    /// `/app-undo` and `/app-redo`: show the version `delta` places away from
    /// the one on screen (-1 older, 1 newer). No version is added. Gives the
    /// number of the version now shown, or `None` when there is none that way.
    pub fn step_version(&self, app_id: i64, delta: i64) -> Result<Option<i64>> {
        // Where the last step ended, which tells apart versions with the same content.
        let key = format!("rev.{app_id}");
        let marked: Option<i64> = self.meta_get(&key).and_then(|v| v.parse().ok());
        let conn = self.db();
        Self::ensure_editable(&conn, app_id)?;
        let Some((title, html)) = conn
            .query_row(
                "SELECT title, html FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                [app_id],
                |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)),
            )
            .optional()?
        else {
            return Ok(None);
        };
        let rows: Vec<(i64, i64, String, String)> = {
            let mut stmt = conn.prepare(
                "SELECT id, version, title, html FROM app_versions
                 WHERE app_id = ?1 AND deleted_at IS NULL ORDER BY version",
            )?;
            stmt.query_map([app_id], |r| {
                Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?))
            })?
            .collect::<Result<_>>()?
        };
        let same = |r: &(i64, i64, String, String)| r.2 == title && r.3 == html;
        // Past the end when the app matches no version: undo then reaches the newest.
        let at = rows
            .iter()
            .position(|r| Some(r.1) == marked && same(r))
            .or_else(|| rows.iter().rposition(same))
            .unwrap_or(rows.len()) as i64;
        let to = at + delta;
        if to < 0 || to >= rows.len() as i64 {
            return Ok(None);
        }
        let (id, version, ..) = rows[to as usize];
        let tx = conn.begin()?;
        Self::make_current(&tx, app_id, id)?;
        tx.commit()?;
        drop(conn);
        self.meta_set(&key, &version.to_string());
        Ok(Some(version))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_versions_and_restores_one() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("timer", "Timer", "a\nb\nc", "p", "m", "")
            .unwrap();
        c.update_app(id, "add a stopwatch", "a\nb\nc\nd", "p", "m2")
            .unwrap();
        // Same HTML again: no new version.
        c.update_app(id, "no change", "a\nb\nc\nd", "p", "m2")
            .unwrap();

        let list = c.versions(id).unwrap().unwrap();
        assert_eq!(list.versions.len(), 2);
        let (v2, v1) = (&list.versions[0], &list.versions[1]);
        assert!(v2.current && !v1.current);
        assert_eq!(
            (v1.kind.as_str(), v1.request.as_str()),
            ("created", "timer")
        );
        assert_eq!((v2.kind.as_str(), v2.model.as_str()), ("refined", "m2"));
        assert_eq!((v2.lines_added, v2.lines_removed), (1, 0));

        let diff = c.version_diff(id, v2.id).unwrap().unwrap();
        assert_eq!(diff.against, Some(1));
        assert_eq!(diff.lines.iter().filter(|l| l.tag == '+').count(), 1);

        // Going back keeps the history and makes the old state current.
        assert_eq!(c.restore_version(id, v1.id).unwrap(), Some(1));
        assert_eq!(c.get(id).unwrap().unwrap().html, "a\nb\nc");
        let list = c.versions(id).unwrap().unwrap();
        assert_eq!(list.versions.len(), 3);
        assert_eq!(list.versions[0].kind, "restored");
        assert_eq!(list.versions[0].restored_from, Some(1));
        assert_eq!(list.prompt, "timer");

        // Undo and redo move between versions without adding any.
        assert_eq!(c.step_version(id, -1).unwrap(), Some(2));
        assert_eq!(c.step_version(id, -1).unwrap(), Some(1));
        assert_eq!(c.step_version(id, -1).unwrap(), None);
        assert_eq!(c.step_version(id, 1).unwrap(), Some(2));
        assert_eq!(c.step_version(id, 1).unwrap(), Some(3));
        assert_eq!(c.step_version(id, 1).unwrap(), None);
        assert_eq!(c.versions(id).unwrap().unwrap().versions.len(), 3);

        // Only the current app is searchable; deleting it removes its history.
        assert_eq!(c.rank("timer", 0.5, 5).unwrap().len(), 1);
        c.delete_app(id).unwrap();
        assert!(c.versions(id).unwrap().is_none());
    }
}
