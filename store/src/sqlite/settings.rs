//! Small settings kept in the library: allowed hosts, shared folders, and meta values.

use super::SqliteStore;
use crate::db::{Optional, Result};
use crate::model::*;
use crate::params;

impl SqliteStore {
    pub fn allowed_hosts(&self) -> Vec<String> {
        let conn = self.db();
        conn.prepare("SELECT host FROM allowed_hosts WHERE owner = owner() ORDER BY host")
            .and_then(|mut s| s.query_map(params![], |r| r.get(0))?.collect())
            .unwrap_or_default()
    }

    pub fn allow_host(&self, host: &str) {
        let _ = self.db().execute(
            "INSERT INTO allowed_hosts(owner, host, created_at) VALUES (owner(), ?1, ?2) ON CONFLICT DO NOTHING",
            params![host, now()],
        );
    }

    pub fn remove_host(&self, host: &str) {
        let _ = self.db().execute(
            "DELETE FROM allowed_hosts WHERE owner = owner() AND host = ?1",
            [host],
        );
    }

    pub fn folders(&self) -> Vec<crate::files::Folder> {
        let conn = self.db();
        conn.prepare("SELECT name, path FROM folders WHERE owner = owner() ORDER BY name")
            .and_then(|mut s| {
                s.query_map(params![], |r| {
                    Ok(crate::files::Folder {
                        name: r.get(0)?,
                        path: r.get(1)?,
                    })
                })?
                .collect()
            })
            .unwrap_or_default()
    }

    pub fn add_folder(&self, name: &str, path: &str) -> Result<()> {
        self.db().execute(
            "INSERT INTO folders(owner, name, path, created_at) VALUES (owner(), ?1, ?2, ?3)
             ON CONFLICT(owner, name) DO UPDATE SET path = excluded.path",
            params![name, path, now()],
        )?;
        Ok(())
    }

    pub fn remove_folder(&self, name: &str) -> Result<()> {
        self.db().execute(
            "DELETE FROM folders WHERE owner = owner() AND name = ?1",
            [name],
        )?;
        Ok(())
    }

    pub fn meta_get(&self, key: &str) -> Option<String> {
        self.db()
            .query_row(
                "SELECT value FROM meta WHERE owner = owner() AND key = ?1",
                [key],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn meta_set(&self, key: &str, value: &str) {
        let _ = self.db().execute(
            "INSERT INTO meta(owner, key, value) VALUES (owner(), ?1, ?2)
             ON CONFLICT(owner, key) DO UPDATE SET value = excluded.value",
            params![key, value],
        );
    }

    pub fn meta_delete(&self, key: &str) {
        let _ = self
            .db()
            .execute("DELETE FROM meta WHERE owner = owner() AND key = ?1", [key]);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_shared_folders() {
        let c = SqliteStore::in_memory();
        for f in c.folders() {
            c.remove_folder(&f.name).unwrap();
        }
        c.add_folder("scans", "C:/scans").unwrap();
        c.add_folder("Scans", "D:/scans").unwrap(); // same name: replaces the path
        assert_eq!(c.folders().len(), 1);
        assert_eq!(c.folders()[0].path, "D:/scans");
        // Emptying the list sticks: running init again must not re-seed it.
        c.remove_folder("scans").unwrap();
        c.seed_folders().unwrap();
        assert!(c.folders().is_empty());
    }
}
