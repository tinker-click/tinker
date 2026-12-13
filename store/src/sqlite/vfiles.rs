//! Stored files (`/files`): files kept in the library database.

use super::SqliteStore;
use crate::db::{self, Optional, Result, ToValue};
use crate::model::*;
use crate::params;

impl SqliteStore {
    const VFILE_COLS: &'static str = "id, name, mime, size, sha256, description, tags, source, \
        source_path, original_modified_at, created_at, updated_at, last_opened_at, open_count, folder_id";

    fn vfile_row(r: &db::Row) -> Result<crate::files::VFile> {
        let name: String = r.get(1)?;
        let mime: String = r.get(2)?;
        let tags: String = r.get(6)?;
        Ok(crate::files::VFile {
            id: r.get(0)?,
            kind: crate::files::kind_of(&mime, &name).to_string(),
            name,
            mime,
            size: r.get(3)?,
            sha256: r.get(4)?,
            description: r.get(5)?,
            tags: tags
                .split(',')
                .filter(|t| !t.is_empty())
                .map(str::to_string)
                .collect(),
            source: r.get(7)?,
            source_path: r.get(8)?,
            original_modified_at: r.get(9)?,
            created_at: r.get(10)?,
            updated_at: r.get(11)?,
            last_opened_at: r.get(12)?,
            open_count: r.get(13)?,
            folder_id: r.get(14)?,
        })
    }

    fn vfolder_row(r: &db::Row) -> Result<crate::files::VFolder> {
        Ok(crate::files::VFolder {
            id: r.get(0)?,
            parent_id: r.get(1)?,
            name: r.get(2)?,
            created_at: r.get(3)?,
            updated_at: r.get(4)?,
        })
    }

    /// Store a file. An identical file (same name and content in the same
    /// folder) is not stored twice: the existing row is returned with `false`.
    pub fn vfile_insert(
        &self,
        f: &crate::files::NewVFile,
        data: &[u8],
    ) -> Result<(crate::files::VFile, bool)> {
        let sha = crate::files::sha256_hex(data);
        let conn = self.db();
        let dup = conn
            .query_row(
                &format!(
                    "SELECT {} FROM vfiles WHERE owner = owner() AND sha256 = ?1 AND name = ?2
                     AND coalesce(folder_id, 0) = coalesce(?3, 0) LIMIT 1",
                    Self::VFILE_COLS
                ),
                params![sha, f.name, f.folder_id],
                Self::vfile_row,
            )
            .optional()?;
        if let Some(existing) = dup {
            return Ok((existing, false));
        }
        let tx = conn.begin()?;
        if let Some(folder) = f.folder_id {
            Self::check_vfolder(&tx, folder)?;
        }
        let t = now();
        let id = tx.insert(
            "INSERT INTO vfiles(owner, name, mime, size, sha256, description, tags, source, source_path,
                                original_modified_at, created_at, updated_at, folder_id)
             VALUES (owner(), ?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?10, ?11)",
            params![
                f.name,
                f.mime,
                data.len() as i64,
                sha,
                f.description,
                f.tags.join(","),
                f.source,
                f.source_path,
                f.original_modified_at,
                t,
                f.folder_id
            ],
        )?;
        tx.execute(
            "INSERT INTO vfile_data(file_id, data) VALUES (?1, ?2)",
            params![id, data],
        )?;
        let row = tx.query_row(
            &format!("SELECT {} FROM vfiles WHERE id = ?1", Self::VFILE_COLS),
            [id],
            Self::vfile_row,
        )?;
        tx.commit()?;
        Ok((row, true))
    }

    pub fn vfile_get(&self, id: i64) -> Option<crate::files::VFile> {
        self.db()
            .query_row(
                &format!(
                    "SELECT {} FROM vfiles WHERE id = ?1 AND owner = owner()",
                    Self::VFILE_COLS
                ),
                [id],
                Self::vfile_row,
            )
            .optional()
            .ok()
            .flatten()
    }

    pub fn vfile_data(&self, id: i64) -> Option<Vec<u8>> {
        self.db()
            .query_row(
                "SELECT data FROM vfile_data WHERE file_id = ?1
                 AND EXISTS (SELECT 1 FROM vfiles WHERE id = ?1 AND owner = owner())",
                [id],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten()
    }

    /// Newest first. Every word of `query` must appear in the name, description,
    /// tags or source; `mime` is a type or prefix ("image/"); `tag` is exact.
    pub fn vfile_list(
        &self,
        query: &str,
        mime: &str,
        tag: &str,
        limit: usize,
    ) -> Result<Vec<crate::files::VFile>> {
        let like = |s: &str| {
            s.replace('\\', "\\\\")
                .replace('%', "\\%")
                .replace('_', "\\_")
        };
        let mut sql = format!(
            "SELECT {} FROM vfiles WHERE owner = owner()",
            Self::VFILE_COLS
        );
        let mut args: Vec<String> = Vec::new();
        for w in query.split_whitespace() {
            args.push(format!("%{}%", like(&w.to_lowercase())));
            sql.push_str(&format!(
                " AND lower(name || ' ' || description || ' ' || tags || ' ' || source) LIKE ?{} ESCAPE '\\'",
                args.len()
            ));
        }
        if !mime.is_empty() {
            args.push(format!("{}%", like(&mime.to_lowercase())));
            sql.push_str(&format!(
                " AND lower(mime) LIKE ?{} ESCAPE '\\'",
                args.len()
            ));
        }
        if !tag.is_empty() {
            args.push(format!("%,{},%", like(&tag.to_lowercase())));
            sql.push_str(&format!(
                " AND ',' || tags || ',' LIKE ?{} ESCAPE '\\'",
                args.len()
            ));
        }
        sql.push_str(&format!(" ORDER BY created_at DESC, id DESC LIMIT {limit}"));
        let conn = self.db();
        let args: Vec<db::Value> = args.iter().map(ToValue::to_value).collect();
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt.query_map(args, Self::vfile_row)?;
        rows.collect()
    }

    /// One page of the files in a folder, or of the ones that fit a search, in the order asked for.
    pub fn vfile_page(&self, q: &crate::files::VFileQuery) -> Result<crate::files::VFilePage> {
        let mut filter = String::from("owner = owner()");
        let mut args: Vec<db::Value> = Vec::new();
        if q.q.trim().is_empty() {
            args.push(q.folder.unwrap_or(0).to_value());
            filter.push_str(" AND coalesce(folder_id, 0) = ?1");
        } else {
            for w in q.q.split_whitespace() {
                let w = w
                    .to_lowercase()
                    .replace('\\', "\\\\")
                    .replace('%', "\\%")
                    .replace('_', "\\_");
                args.push(format!("%{w}%").to_value());
                filter.push_str(&format!(
                    " AND unicode_lower(name || ' ' || description || ' ' || tags || ' ' || source) LIKE ?{} ESCAPE '\\'",
                    args.len()
                ));
            }
        }
        let key = match q.sort.as_str() {
            "modified" => "coalesce(original_modified_at, updated_at)",
            "type" => "mime",
            "size" => "size",
            "folder" => "coalesce(folder_id, 0)",
            _ => "name COLLATE NOCASE",
        };
        let dir = if q.desc { "DESC" } else { "ASC" };
        let conn = self.db();
        let total: i64 = conn.query_row(
            &format!("SELECT count(*) FROM vfiles WHERE {filter}"),
            args.clone(),
            |r| r.get(0),
        )?;
        let take = q.take();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM vfiles WHERE {filter} ORDER BY {key} {dir}, name COLLATE NOCASE, id LIMIT {take} OFFSET {}",
            Self::VFILE_COLS,
            q.offset
        ))?;
        let files: Vec<crate::files::VFile> = stmt
            .query_map(args, Self::vfile_row)?
            .collect::<Result<_>>()?;
        let total = total as usize;
        let next = (q.offset + files.len() < total).then_some(q.offset + files.len());
        Ok(crate::files::VFilePage { files, next, total })
    }

    /// Rename a file or change its description and tags.
    pub fn vfile_update(
        &self,
        id: i64,
        name: &str,
        description: &str,
        tags: &[String],
    ) -> Result<bool> {
        Ok(self.db().execute(
            "UPDATE vfiles SET name = ?2, description = ?3, tags = ?4, updated_at = ?5 WHERE id = ?1 AND owner = owner()",
            params![id, name, description, tags.join(","), now()],
        )? > 0)
    }

    pub fn vfile_opened(&self, id: i64) {
        let _ = self.db().execute(
            "UPDATE vfiles SET open_count = open_count + 1, last_opened_at = ?2 WHERE id = ?1 AND owner = owner()",
            params![id, now()],
        );
    }

    pub fn vfile_delete(&self, id: i64) -> Result<bool> {
        Ok(self
            .db()
            .execute("DELETE FROM vfiles WHERE id = ?1 AND owner = owner()", [id])?
            > 0)
    }

    /// Every file in one folder (`None`: the root), by name.
    pub fn vfile_folder(&self, folder: Option<i64>) -> Result<Vec<crate::files::VFile>> {
        let conn = self.db();
        let mut stmt = conn.prepare(&format!(
            "SELECT {} FROM vfiles WHERE owner = owner() AND coalesce(folder_id, 0) = coalesce(?1, 0)
             ORDER BY name COLLATE NOCASE, id",
            Self::VFILE_COLS
        ))?;
        let rows = stmt.query_map(params![folder], Self::vfile_row)?;
        rows.collect()
    }

    /// Put a file in another folder (`None`: the root).
    pub fn vfile_move(&self, id: i64, folder: Option<i64>) -> Result<bool> {
        let conn = self.db();
        if let Some(folder) = folder {
            Self::check_vfolder(&conn, folder)?;
        }
        Ok(conn.execute(
            "UPDATE vfiles SET folder_id = ?2, updated_at = ?3 WHERE id = ?1 AND owner = owner()",
            params![id, folder, now()],
        )? > 0)
    }

    /// Every folder of stored files, by name.
    pub fn vfolders(&self) -> Result<Vec<crate::files::VFolder>> {
        let conn = self.db();
        let mut stmt = conn.prepare(
            "SELECT id, parent_id, name, created_at, updated_at FROM vfolders
             WHERE owner = owner() ORDER BY name COLLATE NOCASE, id",
        )?;
        let rows = stmt.query_map(params![], Self::vfolder_row)?;
        rows.collect()
    }

    /// The folder called `name` in `parent` (`None`: the root), made when it is
    /// not there yet. The flag is true when it was made.
    pub fn vfolder_create(
        &self,
        parent: Option<i64>,
        name: &str,
    ) -> Result<(crate::files::VFolder, bool)> {
        crate::files::check_name(name).map_err(db::msg)?;
        let conn = self.db();
        let tx = conn.begin()?;
        if let Some(parent) = parent {
            Self::check_vfolder(&tx, parent)?;
        }
        let find = |tx: &db::Db| {
            tx.query_row(
                "SELECT id, parent_id, name, created_at, updated_at FROM vfolders
                 WHERE owner = owner() AND coalesce(parent_id, 0) = coalesce(?1, 0) AND name = ?2",
                params![parent, name],
                Self::vfolder_row,
            )
            .optional()
        };
        if let Some(existing) = find(&tx)? {
            return Ok((existing, false));
        }
        let t = now();
        tx.execute(
            "INSERT INTO vfolders(owner, parent_id, name, created_at, updated_at) VALUES (owner(), ?1, ?2, ?3, ?3)",
            params![parent, name, t],
        )?;
        let made = find(&tx)?.ok_or(db::Error::NoRows)?;
        tx.commit()?;
        Ok((made, true))
    }

    /// Rename a folder. Fails when its parent already has one of that name.
    pub fn vfolder_rename(&self, id: i64, name: &str) -> Result<bool> {
        crate::files::check_name(name).map_err(db::msg)?;
        let conn = self.db();
        let taken: i64 = conn.query_row(
            "SELECT count(*) FROM vfolders o JOIN vfolders f ON f.id = ?1
             WHERE o.owner = owner() AND o.id <> f.id
             AND coalesce(o.parent_id, 0) = coalesce(f.parent_id, 0) AND o.name = ?2",
            params![id, name],
            |r| r.get(0),
        )?;
        if taken > 0 {
            return Err(db::msg(format!(
                "There is already a folder called {name} there."
            )));
        }
        Ok(conn.execute(
            "UPDATE vfolders SET name = ?2, updated_at = ?3 WHERE id = ?1 AND owner = owner()",
            params![id, name, now()],
        )? > 0)
    }

    /// Put a folder, with everything in it, in another folder (`None`: the
    /// root). A folder cannot go into itself or one of its own subfolders, nor
    /// where there is already a folder of its name.
    pub fn vfolder_move(&self, id: i64, parent: Option<i64>) -> Result<bool> {
        let conn = self.db();
        if let Some(parent) = parent {
            Self::check_vfolder(&conn, parent)?;
            let inside: i64 = conn.query_row(
                "WITH RECURSIVE up(id) AS (
                     SELECT ?1 UNION SELECT v.parent_id FROM vfolders v JOIN up ON v.id = up.id
                     WHERE v.parent_id IS NOT NULL)
                 SELECT count(*) FROM up WHERE id = ?2",
                params![parent, id],
                |r| r.get(0),
            )?;
            if inside > 0 {
                return Err(db::msg(
                    "A folder cannot be moved into itself or one of its subfolders.",
                ));
            }
        }
        let taken: i64 = conn.query_row(
            "SELECT count(*) FROM vfolders o JOIN vfolders f ON f.id = ?1
             WHERE o.owner = owner() AND o.id <> f.id
             AND coalesce(o.parent_id, 0) = coalesce(?2, 0) AND o.name = f.name",
            params![id, parent],
            |r| r.get(0),
        )?;
        if taken > 0 {
            return Err(db::msg("There is already a folder of that name there."));
        }
        Ok(conn.execute(
            "UPDATE vfolders SET parent_id = ?2, updated_at = ?3 WHERE id = ?1 AND owner = owner()",
            params![id, parent, now()],
        )? > 0)
    }

    /// Delete a folder with its subfolders and every file in them.
    pub fn vfolder_delete(&self, id: i64) -> Result<bool> {
        Ok(self.db().execute(
            "DELETE FROM vfolders WHERE id = ?1 AND owner = owner()",
            [id],
        )? > 0)
    }

    /// `Err` unless `id` is one of this owner's folders.
    fn check_vfolder(conn: &db::Db, id: i64) -> Result<()> {
        let n: i64 = conn.query_row(
            "SELECT count(*) FROM vfolders WHERE id = ?1 AND owner = owner()",
            [id],
            |r| r.get(0),
        )?;
        if n == 0 {
            return Err(db::msg("That folder no longer exists."));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stores_virtual_files() {
        let c = SqliteStore::in_memory();
        let new = |name: &str, tags: &[&str]| crate::files::NewVFile {
            name: name.into(),
            mime: crate::files::guess_mime(name),
            description: "Tax return".into(),
            tags: tags.iter().map(|t| t.to_string()).collect(),
            source: "generated".into(),
            source_path: None,
            original_modified_at: None,
            folder_id: None,
        };
        let (a, fresh) = c
            .vfile_insert(&new("tax/2024.pdf", &["tax", "2024"]), b"%PDF-1")
            .unwrap();
        assert!(fresh);
        assert_eq!((a.size, a.kind), (6, "document".to_string()));
        let (dup, fresh) = c
            .vfile_insert(&new("tax/2024.pdf", &[]), b"%PDF-1")
            .unwrap();
        assert!(!fresh && dup.id == a.id);
        let (b, _) = c
            .vfile_insert(&new("cat.png", &["pets"]), &[1, 2, 3])
            .unwrap();
        assert_eq!(c.vfile_data(b.id).unwrap(), vec![1, 2, 3]);
        assert_eq!(c.vfile_list("tax return", "", "", 10).unwrap().len(), 2);
        assert_eq!(c.vfile_list("", "image/", "", 10).unwrap()[0].id, b.id);
        assert_eq!(c.vfile_list("", "", "2024", 10).unwrap()[0].id, a.id);
        assert!(c.vfile_list("100%", "", "", 10).unwrap().is_empty());
        c.vfile_opened(a.id);
        assert_eq!(c.vfile_get(a.id).unwrap().open_count, 1);
        assert!(c.vfile_delete(a.id).unwrap());
        assert!(c.vfile_data(a.id).is_none());
    }

    #[test]
    fn keeps_files_in_folders() {
        let c = SqliteStore::in_memory();
        let new = |name: &str, folder: Option<i64>| crate::files::NewVFile {
            name: name.into(),
            folder_id: folder,
            mime: crate::files::guess_mime(name),
            description: String::new(),
            tags: vec![],
            source: "generated".into(),
            source_path: None,
            original_modified_at: None,
        };
        let (root, _) = c.vfile_insert(&new("a.txt", None), b"a").unwrap();
        let (docs, made) = c.vfolder_create(None, "Docs").unwrap();
        assert!(made);
        // the same name again is the same folder, whatever the case
        let (again, made) = c.vfolder_create(None, "docs").unwrap();
        assert!(!made && again.id == docs.id);
        let (tax, _) = c.vfolder_create(Some(docs.id), "Tax").unwrap();
        assert!(c.vfolder_create(None, "a/b").is_err());
        // the same file in another folder is another file
        let (inner, fresh) = c.vfile_insert(&new("a.txt", Some(tax.id)), b"a").unwrap();
        assert!(fresh && inner.id != root.id && inner.folder_id == Some(tax.id));
        assert_eq!(c.vfile_folder(None).unwrap().len(), 1);
        assert_eq!(c.vfile_folder(Some(tax.id)).unwrap()[0].id, inner.id);

        assert!(c.vfile_move(root.id, Some(docs.id)).unwrap());
        assert!(c.vfile_folder(None).unwrap().is_empty());
        assert!(c.vfile_move(root.id, Some(999)).is_err());

        // no folder goes into itself or below itself
        assert!(c.vfolder_move(docs.id, Some(tax.id)).is_err());
        assert!(c.vfolder_move(docs.id, Some(docs.id)).is_err());
        assert!(c.vfolder_move(tax.id, None).unwrap());
        assert!(c.vfolder_rename(tax.id, "docs").is_err());
        assert!(c.vfolder_rename(tax.id, "Taxes").unwrap());
        assert!(c.vfolder_move(tax.id, Some(docs.id)).unwrap());

        // deleting a folder deletes what is in it
        assert!(c.vfolder_delete(docs.id).unwrap());
        assert!(c.vfolders().unwrap().is_empty());
        assert!(c.vfile_get(root.id).is_none() && c.vfile_get(inner.id).is_none());
        assert!(c.vfile_data(inner.id).is_none());
    }
}
