//! Deleting apps and versions, the deleted list, restoring and purging.

use super::SqliteStore;
use crate::db::{Db, Optional, Result};
use crate::model::*;
use crate::params;

impl SqliteStore {
    /// `/app-delete`: delete the app's current version. When an older version
    /// is left it becomes the current app; otherwise the whole app is marked
    /// deleted. Nothing is removed (see `restore_deleted` and `purge`).
    pub fn delete_current(&self, app_id: i64) -> Result<Option<DeleteOutcome>> {
        let conn = self.db();
        let Some(title): Option<String> = conn
            .query_row(
                "SELECT title FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NULL",
                [app_id],
                |r| r.get(0),
            )
            .optional()?
        else {
            return Ok(None);
        };
        // Deleting the newest version would put an older one in its place.
        Self::ensure_editable(&conn, app_id)?;
        let live = |conn: &Db| -> Result<Option<(i64, i64)>> {
            conn.query_row(
                "SELECT id, version FROM app_versions WHERE app_id = ?1 AND deleted_at IS NULL
                 ORDER BY version DESC LIMIT 1",
                [app_id],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
        };
        let t = now();
        let tx = conn.begin()?;
        let version_id = live(&tx)?.map(|(id, _)| id);
        if let Some(id) = version_id {
            tx.execute(
                "UPDATE app_versions SET deleted_at = ?2 WHERE id = ?1",
                params![id, t],
            )?;
        }
        let promoted = match live(&tx)? {
            Some((id, version)) => {
                Self::make_current(&tx, app_id, id)?;
                Some(version)
            }
            None => {
                tx.execute(
                    "UPDATE apps SET deleted_at = ?2 WHERE id = ?1",
                    params![app_id, t],
                )?;
                None
            }
        };
        tx.commit()?;
        Ok(Some(DeleteOutcome {
            app_id,
            version_id,
            title,
            promoted,
        }))
    }

    /// Copy a version's content into `apps` (without recording a new version).
    pub(super) fn make_current(conn: &Db, app_id: i64, version_id: i64) -> Result<()> {
        let (title, prompt, html): (String, String, String) = conn.query_row(
            "SELECT title, prompt, html FROM app_versions WHERE id = ?1",
            [version_id],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        conn.execute(
            "UPDATE apps SET title = ?2, prompt = ?3, prompt_norm = ?4, html = ?5, updated_at = ?6 WHERE id = ?1",
            params![app_id, title, prompt, normalize(&prompt), html, now()],
        )?;
        Ok(())
    }

    /// Undo a deletion. `version_id` is the deleted version; `None` restores a
    /// deleted app's newest version. A restored version becomes the current
    /// app when it is newer than the one that is current now, otherwise it
    /// only returns to the history. Returns the app's title.
    pub fn restore_deleted(&self, app_id: i64, version_id: Option<i64>) -> Result<Option<String>> {
        let conn = self.db();
        let tx = conn.begin()?;
        let app_deleted: Option<bool> = tx
            .query_row(
                "SELECT deleted_at IS NOT NULL FROM apps WHERE id = ?1 AND owner = owner()",
                [app_id],
                |r| r.get(0),
            )
            .optional()?;
        let Some(app_deleted) = app_deleted else {
            return Ok(None);
        };
        let version: Option<(i64, i64)> = match version_id {
            Some(id) => tx
                .query_row(
                    "SELECT id, version FROM app_versions WHERE id = ?1 AND app_id = ?2 AND deleted_at IS NOT NULL",
                    [id, app_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?,
            None if app_deleted => tx
                .query_row(
                    "SELECT id, version FROM app_versions WHERE app_id = ?1 ORDER BY version DESC LIMIT 1",
                    [app_id],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .optional()?,
            None => return Ok(None),
        };
        if version_id.is_some() && version.is_none() {
            return Ok(None);
        }
        let newest_live: i64 = tx.query_row(
            "SELECT coalesce(max(version), 0) FROM app_versions WHERE app_id = ?1 AND deleted_at IS NULL",
            [app_id],
            |r| r.get(0),
        )?;
        if app_deleted {
            tx.execute("UPDATE apps SET deleted_at = NULL WHERE id = ?1", [app_id])?;
        }
        if let Some((id, number)) = version {
            tx.execute(
                "UPDATE app_versions SET deleted_at = NULL WHERE id = ?1",
                [id],
            )?;
            if number > newest_live {
                Self::make_current(&tx, app_id, id)?;
            }
        }
        let title = tx.query_row("SELECT title FROM apps WHERE id = ?1", [app_id], |r| {
            r.get(0)
        })?;
        tx.commit()?;
        Ok(Some(title))
    }

    /// Deleted apps, and deleted versions of apps that still exist, newest first.
    pub fn deleted_items(&self) -> Result<Vec<DeletedItem>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT id, NULL, NULL, title, prompt, deleted_at,
                    (SELECT count(*) FROM app_versions v WHERE v.app_id = apps.id)
             FROM apps WHERE owner = owner() AND deleted_at IS NOT NULL
             UNION ALL
             SELECT v.app_id, v.id, v.version, v.title, v.prompt, v.deleted_at, 0
             FROM app_versions v JOIN apps a ON a.id = v.app_id
             WHERE a.owner = owner() AND v.deleted_at IS NOT NULL AND a.deleted_at IS NULL
             ORDER BY 6 DESC",
        )?;
        let rows = stmt.query_map(params![], |r| {
            Ok(DeletedItem {
                app_id: r.get(0)?,
                version_id: r.get(1)?,
                version: r.get(2)?,
                title: r.get(3)?,
                prompt: r.get(4)?,
                deleted_at: r.get(5)?,
                versions: r.get(6)?,
            })
        })?;
        rows.collect()
    }

    /// Remove deleted things for good: one deleted version, or one deleted app
    /// with all its versions. Only rows already marked deleted can be purged.
    pub fn purge(&self, app_id: i64, version_id: Option<i64>) -> Result<bool> {
        let conn = self.db();
        let n = match version_id {
            Some(v) => conn.execute(
                "DELETE FROM app_versions WHERE id = ?1 AND app_id = ?2 AND deleted_at IS NOT NULL
                 AND EXISTS (SELECT 1 FROM apps WHERE id = ?2 AND owner = owner())",
                [v, app_id],
            )?,
            None => conn.execute(
                "DELETE FROM apps WHERE id = ?1 AND owner = owner() AND deleted_at IS NOT NULL",
                [app_id],
            )?,
        };
        Ok(n > 0)
    }

    /// Purge everything that is deleted. Returns how many apps and versions went.
    pub fn purge_all(&self) -> Result<usize> {
        let conn = self.db();
        let tx = conn.begin()?;
        let apps = tx.execute(
            "DELETE FROM apps WHERE owner = owner() AND deleted_at IS NOT NULL",
            params![],
        )?;
        let versions = tx.execute(
            "DELETE FROM app_versions WHERE deleted_at IS NOT NULL
             AND app_id IN (SELECT id FROM apps WHERE owner = owner())",
            params![],
        )?;
        tx.commit()?;
        Ok(apps + versions)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn deletes_and_restores_apps_and_versions() {
        let c = SqliteStore::in_memory();
        let id = c
            .insert_app("timer", "Timer", "<p>1</p>", "p", "m", "")
            .unwrap();
        c.update_app(id, "bigger", "<p>2</p>", "p", "m").unwrap();
        c.update_app(id, "red", "<p>3</p>", "p", "m").unwrap();

        // Deleting the current version promotes the one before it.
        let out = c.delete_current(id).unwrap().unwrap();
        assert_eq!(out.promoted, Some(2));
        assert_eq!(c.get(id).unwrap().unwrap().html, "<p>2</p>");
        assert_eq!(c.versions(id).unwrap().unwrap().versions.len(), 2);
        assert_eq!(c.deleted_items().unwrap().len(), 1);
        // A new refinement continues from v2 and does not reuse number 3.
        c.update_app(id, "blue", "<p>4</p>", "p", "m").unwrap();
        assert_eq!(c.versions(id).unwrap().unwrap().versions[0].version, 4);
        // Undo: v3 is older than the current v4, so it only returns to the history.
        c.restore_deleted(id, out.version_id).unwrap().unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().html, "<p>4</p>");
        assert_eq!(c.versions(id).unwrap().unwrap().versions.len(), 4);

        // Delete everything: the app disappears from the library, then comes back.
        let other = c
            .insert_app("clock", "Clock", "<p>c</p>", "p", "m", "")
            .unwrap();
        let out = c.delete_current(other).unwrap().unwrap();
        assert_eq!(out.promoted, None);
        assert!(c.get(other).unwrap().is_none());
        assert!(c.list_apps().unwrap().iter().all(|a| a.id != other));
        assert!(c.rank("clock", 0.5, 5).unwrap().is_empty());
        assert!(c.delete_current(other).unwrap().is_none());
        let item = c
            .deleted_items()
            .unwrap()
            .into_iter()
            .find(|d| d.app_id == other)
            .unwrap();
        assert_eq!((item.version_id, item.versions), (None, 1));
        c.restore_deleted(other, None).unwrap().unwrap();
        assert_eq!(c.get(other).unwrap().unwrap().html, "<p>c</p>");

        // Undo right after a delete makes the deleted version current again.
        let out = c.delete_current(id).unwrap().unwrap();
        assert_eq!(out.promoted, Some(3));
        c.restore_deleted(id, out.version_id).unwrap().unwrap();
        assert_eq!(c.get(id).unwrap().unwrap().html, "<p>4</p>");

        // Purging only touches deleted rows.
        assert!(!c.purge(other, None).unwrap());
        c.delete_current(other).unwrap();
        assert!(c.purge(other, None).unwrap());
        assert!(c.deleted_items().unwrap().iter().all(|d| d.app_id != other));
        c.delete_current(id).unwrap();
        assert_eq!(c.purge_all().unwrap(), 1);
        assert!(c.deleted_items().unwrap().is_empty());
    }
}
