//! Local SQLite databases. One main file is configured; a few more can be
//! listed so apps may choose between them. Apps never get to name an arbitrary
//! path: `database` has to be one of the configured files.

use super::{sql, Access, Connector, Field, Kind, Tool, Values};
use futures_util::future::BoxFuture;
use rusqlite::{types::Value as Sql, types::ValueRef, Connection, OpenFlags};
use serde_json::{json, Value};
use std::path::PathBuf;
use std::time::Duration;

pub struct Sqlite;

impl Connector for Sqlite {
    fn id(&self) -> &'static str {
        "sqlite"
    }

    fn name(&self) -> &'static str {
        "SQLite"
    }

    fn description(&self) -> &'static str {
        "Read and change local SQLite database files."
    }

    fn guide(&self) -> &'static str {
        "local SQLite database files. Call sqlite_schema first to learn the tables, then sqlite_query (reads) and sqlite_execute (INSERT/UPDATE/DELETE/DDL), always with `params` placeholders (?) for values. When more than one database is configured, pass `database` (a file name). Build apps so the widget calls tinker.connector(\"sqlite\", \"query\", {sql, params}) itself and keeps the data live; show values with textContent, never innerHTML."
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::new("paths", "Database files", Kind::Text)
                .required()
                .placeholder("~/data/app.db; D:\\notes.db")
                .help("Separate files with semicolons. Relative paths start in your home folder. Apps can only open files listed here."),
            Field::new("create", "Create missing files", Kind::Bool)
                .default("false")
                .help("Create the database file if it does not exist yet."),
        ]
        .into_iter()
        .chain(crate::privacy::fields())
        .collect()
    }

    /// Older versions kept one `path` and a separate `more_paths` list.
    fn upgrade(&self, values: &mut Values) {
        let legacy: Vec<String> = ["path", "more_paths"]
            .iter()
            .filter_map(|k| values.remove(*k))
            .collect();
        if values.get("paths").map_or(true, |p| p.trim().is_empty()) {
            let joined = split(&legacy.join(";")).collect::<Vec<_>>().join("; ");
            if !joined.is_empty() {
                values.insert("paths".into(), joined);
            }
        }
    }

    fn tools(&self) -> Vec<Tool> {
        sql::tools(
            ["sqlite_schema", "sqlite_query", "sqlite_execute"],
            "Run ONE read-only statement (SELECT, WITH, VALUES, EXPLAIN, PRAGMA) and get the rows as objects keyed by column name. Use `?` placeholders with `params`. Integers and reals come back as numbers, text as strings, binary as base64 strings.",
            "Run ONE statement that changes data or structure (INSERT, UPDATE, DELETE, CREATE TABLE, …). Returns rows_affected and last_insert_rowid (a statement with RETURNING returns its rows). Use `?` placeholders with `params`. Never delete or drop anything the user did not ask for.",
            json!({ "database": { "type": "string", "description": "Which configured database file, by file name. Default: the first one." } }),
        )
    }

    fn test<'a>(&'a self, values: &'a Values) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let cfg = Cfg::new(values)?;
            tokio::task::spawn_blocking(move || {
                let path = cfg.pick(&Value::Null)?;
                let conn = cfg.open(&path, false)?;
                let tables: i64 = conn
                    .query_row(
                        "SELECT count(*) FROM sqlite_master WHERE type = 'table' AND name NOT LIKE 'sqlite_%'",
                        [],
                        |r| r.get(0),
                    )
                    .map_err(err)?;
                Ok(format!("Opened {} ({tables} tables).", path.display()))
            })
            .await
            .map_err(|e| e.to_string())?
        })
    }

    fn call<'a>(
        &'a self,
        tool: &'a str,
        values: &'a Values,
        args: &'a Value,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let cfg = Cfg::new(values)?;
            let origins = crate::privacy::wants_origins(values);
            let (tool, args) = (tool.to_string(), args.clone());
            tokio::task::spawn_blocking(move || {
                let path = cfg.pick(&args["database"])?;
                let request = || {
                    sql::request(&args).map(|mut r| {
                        r.origins = origins;
                        r
                    })
                };
                match tool.as_str() {
                    "sqlite_schema" => schema(&cfg.open(&path, false)?),
                    "sqlite_query" => {
                        let req = request()?;
                        sql::check_read_only(
                            &req.sql,
                            &["select", "with", "values", "explain", "pragma"],
                        )?;
                        query(&cfg.open(&path, false)?, &req)
                    }
                    "sqlite_execute" => execute(&cfg.open(&path, true)?, &request()?),
                    other => Err(format!("Unknown SQLite tool `{other}`.")),
                }
            })
            .await
            .map_err(|e| e.to_string())?
        })
    }

    fn describe(&self, tool: &str, args: &Value) -> String {
        let which = args["database"].as_str().filter(|d| !d.is_empty());
        let label = which.map_or("SQLite".to_string(), |d| format!("SQLite ({d})"));
        sql::describe(&label, tool, args)
    }

    /// Reads of a database the person made with "Create database" (from a
    /// stored CSV or Excel file) are not confirmed: it lives in TenKts' own
    /// `databases` folder. Reads open the file read-only. No call on a
    /// database made for a turn's attached spreadsheets is confirmed: it is a
    /// throwaway copy. Every other configured file, and every other change,
    /// is still confirmed.
    fn needs_no_approval(
        &self,
        values: &Values,
        _tool: &str,
        access: Access,
        args: &Value,
    ) -> bool {
        Cfg::new(values)
            .and_then(|cfg| cfg.pick(&args["database"]))
            .is_ok_and(|path| {
                is_inside(&attached_dir(), &path)
                    || (access == Access::Read && is_inside(&created_databases_dir(), &path))
            })
    }
}

/// The folders the connector works with, which each app sets once at startup.
#[derive(Clone, Debug, Default)]
pub struct Folders {
    /// Where a relative path (or `~`) in the settings starts: the home folder on the desktop.
    pub home: PathBuf,
    /// Where "Create database" puts the databases it makes (`<data>/databases`); the
    /// databases made for a turn's attached spreadsheets are in its `attached` folder.
    pub created: PathBuf,
}

static FOLDERS: std::sync::RwLock<Option<Folders>> = std::sync::RwLock::new(None);

pub fn set_folders(folders: Folders) {
    *FOLDERS.write().unwrap_or_else(|e| e.into_inner()) = Some(folders);
}

fn folders() -> Folders {
    FOLDERS
        .read()
        .unwrap_or_else(|e| e.into_inner())
        .clone()
        .unwrap_or_else(|| Folders {
            home: std::env::var_os("HOME").map_or_else(|| PathBuf::from("."), PathBuf::from),
            created: PathBuf::new(),
        })
}

/// Where "Create database" puts the databases it makes.
pub fn created_databases_dir() -> PathBuf {
    folders().created
}

/// The databases made for a turn's attached spreadsheets.
pub fn attached_dir() -> PathBuf {
    created_databases_dir().join("attached")
}

/// A path from the settings: `~` and relative paths start in the home folder.
pub fn resolve_path(p: &str) -> PathBuf {
    let p = p.trim();
    let home = folders().home;
    if p == "~" {
        return home;
    }
    if let Some(rest) = p.strip_prefix("~/").or_else(|| p.strip_prefix("~\\")) {
        return home.join(rest);
    }
    let path = PathBuf::from(p);
    if path.is_absolute() {
        path
    } else {
        home.join(path)
    }
}

/// `path` is a file inside `dir`, after resolving `..`, links and junctions
/// (both must exist).
pub fn is_inside(dir: &std::path::Path, path: &std::path::Path) -> bool {
    match (dir.canonicalize(), path.canonicalize()) {
        (Ok(dir), Ok(path)) => path.is_file() && path.starts_with(&dir),
        _ => false,
    }
}

/// The non-empty entries of a semicolon-separated list of files.
pub fn split(list: &str) -> impl Iterator<Item = &str> {
    list.split(';').map(str::trim).filter(|p| !p.is_empty())
}

pub struct Cfg {
    pub paths: Vec<PathBuf>,
    create: bool,
}

impl Cfg {
    pub fn new(v: &Values) -> Result<Cfg, String> {
        let get = |k: &str| v.get(k).map(|s| s.trim()).unwrap_or("").to_string();
        let paths: Vec<PathBuf> = split(&get("paths")).map(resolve_path).collect();
        if paths.is_empty() {
            return Err("No database files are configured.".into());
        }
        Ok(Cfg {
            paths,
            create: get("create") == "true",
        })
    }

    /// The configured file an app asked for (the first one when it named none).
    fn pick(&self, wanted: &Value) -> Result<PathBuf, String> {
        let Some(w) = wanted.as_str().map(str::trim).filter(|w| !w.is_empty()) else {
            return Ok(self.paths[0].clone());
        };
        let by_name = |p: &&PathBuf| {
            p.file_name()
                .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(w))
                || p.to_string_lossy().eq_ignore_ascii_case(w)
        };
        self.paths.iter().find(by_name).cloned().ok_or_else(|| {
            let names: Vec<String> = self
                .paths
                .iter()
                .map(|p| {
                    p.file_name().map_or_else(
                        || p.display().to_string(),
                        |n| n.to_string_lossy().into_owned(),
                    )
                })
                .collect();
            format!(
                "`{w}` is not one of the configured databases: {}.",
                names.join(", ")
            )
        })
    }

    fn open(&self, path: &PathBuf, write: bool) -> Result<Connection, String> {
        let flags = if write {
            let mut f = OpenFlags::SQLITE_OPEN_READ_WRITE;
            if self.create {
                f |= OpenFlags::SQLITE_OPEN_CREATE;
            }
            f
        } else {
            OpenFlags::SQLITE_OPEN_READ_ONLY
        } | OpenFlags::SQLITE_OPEN_NO_MUTEX;
        if self.create && write {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
        } else if !path.exists() {
            return Err(format!(
                "The database file {} does not exist.",
                path.display()
            ));
        }
        let conn = Connection::open_with_flags(path, flags).map_err(err)?;
        conn.busy_timeout(Duration::from_secs(5)).map_err(err)?;
        let _ = conn.execute_batch("PRAGMA foreign_keys = ON");
        Ok(conn)
    }
}

fn err(e: rusqlite::Error) -> String {
    match e {
        rusqlite::Error::SqliteFailure(_, Some(msg)) => msg,
        other => other.to_string(),
    }
}

fn bind(params: &[Value]) -> Result<Vec<Sql>, String> {
    params
        .iter()
        .map(|p| {
            Ok(match p {
                Value::Null => Sql::Null,
                Value::Bool(b) => Sql::Integer(*b as i64),
                Value::Number(n) => match n.as_i64() {
                    Some(i) => Sql::Integer(i),
                    None => Sql::Real(n.as_f64().ok_or("A number parameter is out of range.")?),
                },
                Value::String(s) => Sql::Text(s.clone()),
                other => Sql::Text(other.to_string()),
            })
        })
        .collect()
}

fn cell(v: ValueRef<'_>) -> Value {
    use base64::Engine;
    match v {
        ValueRef::Null => Value::Null,
        ValueRef::Integer(i) => json!(i),
        ValueRef::Real(f) => serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number),
        ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
        ValueRef::Blob(b) => Value::String(base64::engine::general_purpose::STANDARD.encode(b)),
    }
}

fn collect(stmt: &mut rusqlite::Statement<'_>, req: &sql::Request) -> Result<sql::Rows, String> {
    let (params, limit) = (&req.params, req.limit);
    let mut out = sql::Rows::new(limit);
    out.columns = stmt.column_names().into_iter().map(String::from).collect();
    if req.origins {
        out.origins = Some(
            stmt.columns_with_metadata()
                .iter()
                .map(|c| Some(format!("{}.{}", c.table_name()?, c.origin_name()?)))
                .collect(),
        );
    }
    let count = out.columns.len();
    let bound = bind(params)?;
    let mut rows = stmt.query(rusqlite::params_from_iter(bound)).map_err(err)?;
    while let Some(row) = rows.next().map_err(err)? {
        let values = (0..count)
            .map(|i| row.get_ref(i).map(cell))
            .collect::<Result<Vec<_>, _>>()
            .map_err(err)?;
        if !out.push(values) {
            break;
        }
    }
    Ok(out)
}

fn query(conn: &Connection, req: &sql::Request) -> Result<Value, String> {
    let mut stmt = conn.prepare(&req.sql).map_err(err)?;
    if !stmt.readonly() {
        return Err("`query` only runs reads. To change data or structure use `execute`.".into());
    }
    Ok(collect(&mut stmt, req)?.into_json())
}

fn execute(conn: &Connection, req: &sql::Request) -> Result<Value, String> {
    let mut stmt = conn.prepare(&req.sql).map_err(err)?;
    if stmt.column_count() > 0 {
        // INSERT … RETURNING and friends: run it and hand the rows back.
        let rows = collect(&mut stmt, req)?;
        let mut out = rows.into_json();
        out["rows_affected"] = json!(conn.changes());
        out["last_insert_rowid"] = json!(conn.last_insert_rowid());
        return Ok(out);
    }
    let bound = bind(&req.params)?;
    let n = stmt
        .execute(rusqlite::params_from_iter(bound))
        .map_err(err)?;
    Ok(json!({ "rows_affected": n, "last_insert_rowid": conn.last_insert_rowid() }))
}

fn schema(conn: &Connection) -> Result<Value, String> {
    let mut tables = Vec::new();
    let mut list = conn
        .prepare("SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .map_err(err)?;
    let entries: Vec<(String, String)> = list
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(err)?
        .collect::<Result<_, _>>()
        .map_err(err)?;
    for (name, kind) in entries {
        let quoted = name.replace('"', "\"\"");
        let mut info = conn
            .prepare(&format!("PRAGMA table_info(\"{quoted}\")"))
            .map_err(err)?;
        let columns: Vec<Value> = info
            .query_map([], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(1)?,
                    "type": r.get::<_, String>(2)?,
                    "nullable": r.get::<_, i64>(3)? == 0,
                    "primary_key": r.get::<_, i64>(5)? > 0,
                }))
            })
            .map_err(err)?
            .collect::<Result<_, _>>()
            .map_err(err)?;
        tables.push(json!({
            "schema": null,
            "name": name,
            "type": if kind == "view" { "VIEW" } else { "TABLE" },
            "columns": columns,
        }));
    }
    Ok(json!({ "tables": tables }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_really_inside_the_folder_count_as_created() {
        let _root_tmp = tempfile::tempdir().unwrap();
        let root = _root_tmp.path().to_path_buf();
        let dir = root.join("databases");
        let lookalike = root.join("databases-not");
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::create_dir_all(&lookalike).unwrap();
        std::fs::write(dir.join("sales.sqlite"), b"").unwrap();
        std::fs::write(root.join("other.sqlite"), b"").unwrap();
        std::fs::write(lookalike.join("x.sqlite"), b"").unwrap();

        assert!(is_inside(&dir, &dir.join("sales.sqlite")));
        assert!(!is_inside(&dir, &dir.join("../other.sqlite")));
        assert!(!is_inside(&dir, &root.join("other.sqlite")));
        assert!(!is_inside(&dir, &lookalike.join("x.sqlite")));
        assert!(!is_inside(&dir, &dir.join("missing.sqlite")));
        assert!(
            !is_inside(&dir, &dir),
            "the folder itself is not a database"
        );

        // Reads pick a configured file; only the created one needs no approval.
        let mut values = Values::new();
        values.insert(
            "paths".into(),
            format!(
                "{}; {}",
                root.join("other.sqlite").display(),
                dir.join("sales.sqlite").display()
            ),
        );
        let cfg = Cfg::new(&values).unwrap();
        let created = |db: &str| cfg.pick(&json!(db)).is_ok_and(|p| is_inside(&dir, &p));
        assert!(created("sales.sqlite"));
        assert!(!created("other.sqlite"));
        assert!(!created(""), "no name means the first file");
    }

    #[test]
    fn older_settings_become_one_list() {
        let mut v = Values::from([
            ("path".to_string(), "~/a.db".to_string()),
            ("more_paths".to_string(), " ~/b.db;; D:\\c.db ".to_string()),
        ]);
        Sqlite.upgrade(&mut v);
        assert_eq!(v["paths"], "~/a.db; ~/b.db; D:\\c.db");
        assert!(!v.contains_key("path") && !v.contains_key("more_paths"));

        // A list saved since wins over leftovers of the old fields.
        let mut v = Values::from([
            ("paths".to_string(), "~/x.db".to_string()),
            ("path".to_string(), "~/a.db".to_string()),
        ]);
        Sqlite.upgrade(&mut v);
        assert_eq!(v["paths"], "~/x.db");
        assert!(Cfg::new(&Values::new()).is_err());
    }

    fn cfg(dir: &std::path::Path) -> Values {
        Values::from([
            (
                "paths".to_string(),
                format!(
                    "{}; {}",
                    dir.join("a.db").display(),
                    dir.join("b.db").display()
                ),
            ),
            ("create".to_string(), "true".to_string()),
        ])
    }

    #[test]
    fn creates_reads_writes_and_stays_in_the_configured_files() {
        let dir =
            std::env::temp_dir().join(format!("tenkts-sqlite-{}", uuid::Uuid::new_v4().simple()));
        let cfg = Cfg::new(&cfg(&dir)).unwrap();
        let path = cfg.pick(&Value::Null).unwrap();
        let conn = cfg.open(&path, true).unwrap();
        let run = |c: &Connection, s: Value| execute(c, &sql::request(&s).unwrap()).unwrap();
        run(
            &conn,
            json!({ "sql": "CREATE TABLE t (id INTEGER PRIMARY KEY, name TEXT NOT NULL, score REAL)" }),
        );
        let r = run(
            &conn,
            json!({ "sql": "INSERT INTO t (name, score) VALUES (?, ?)", "params": ["Ann", 1.5] }),
        );
        assert_eq!(r["rows_affected"], 1);
        let r = run(
            &conn,
            json!({ "sql": "INSERT INTO t (name) VALUES (?) RETURNING id", "params": ["Bob"] }),
        );
        assert_eq!(r["rows"][0]["id"], 2);

        let ro = cfg.open(&path, false).unwrap();
        let q = |s: Value| query(&ro, &sql::request(&s).unwrap());
        let r = q(json!({ "sql": "SELECT name, score FROM t ORDER BY id" })).unwrap();
        assert_eq!(r["rows"][0], json!({ "name": "Ann", "score": 1.5 }));
        assert_eq!(r["rows"][1]["score"], Value::Null);
        assert_eq!(
            q(json!({ "sql": "SELECT * FROM t", "limit": 1 })).unwrap()["truncated"],
            true
        );
        assert!(q(json!({ "sql": "DELETE FROM t" })).is_err());
        assert!(execute(
            &ro,
            &sql::request(&json!({ "sql": "DELETE FROM t" })).unwrap()
        )
        .is_err());

        let s = schema(&ro).unwrap();
        assert_eq!(s["tables"][0]["name"], "t");
        assert_eq!(s["tables"][0]["columns"][0]["primary_key"], true);
        assert_eq!(s["tables"][0]["columns"][1]["nullable"], false);

        assert!(cfg.pick(&json!("b.db")).is_ok());
        assert!(cfg.pick(&json!("../../etc/passwd")).is_err());
        let _ = std::fs::remove_dir_all(dir);
    }
}
