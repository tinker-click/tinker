//! Turn a CSV or Excel file into a SQLite database ("Create database" in /files).
//!
//! Every sheet (or the CSV file) becomes a table. The first non-empty row
//! names the columns; a column whose values are all whole numbers is INTEGER,
//! all numbers REAL, anything else TEXT. Empty cells are NULL.

use rusqlite::{types::Value as Sql, Connection};
use serde::Serialize;
use std::path::Path;

/// The file types `create` reads.
pub fn is_tabular(name: &str) -> bool {
    matches!(extension(name).as_str(), "csv" | "xls" | "xlsx" | "xlsm")
}

/// One table written to the database.
#[derive(Serialize)]
pub struct TableInfo {
    pub name: String,
    pub columns: usize,
    pub rows: usize,
}

/// A sheet as read: its name and rows of cells (the header row first).
/// CSV cells are all text (`typed` false) until `write` knows which columns
/// are numbers; Excel cells come with their types.
struct Sheet {
    name: String,
    rows: Vec<Vec<Sql>>,
    typed: bool,
}

/// Write the data of `name` (`bytes`) to a new SQLite file at `path`,
/// replacing any file already there.
pub fn create(name: &str, bytes: &[u8], path: &Path) -> Result<Vec<TableInfo>, String> {
    build(read(name, bytes)?, path)
}

/// What `create_combined` made: each table with the file it came from, and
/// the files that could not be read.
pub type Combined = (Vec<(String, TableInfo)>, Vec<String>);

/// Write the data of several CSV and Excel files (name, bytes) to one new
/// SQLite file at `path`. A workbook with a single sheet, like a CSV file,
/// gives a table named after the file. Returns each table with the file it
/// came from, and the files that could not be read ("name: why").
pub fn create_combined(files: &[(String, Vec<u8>)], path: &Path) -> Result<Combined, String> {
    let mut sheets = Vec::new();
    let mut from = Vec::new();
    let mut failed = Vec::new();
    for (name, bytes) in files {
        match read(name, bytes) {
            Ok(mut read) => {
                read.retain(|s| !s.rows.is_empty());
                if read.is_empty() {
                    failed.push(format!("{name}: The file has no data."));
                    continue;
                }
                if read.len() == 1 {
                    read[0].name = stem(name).to_string();
                }
                from.extend(read.iter().map(|_| name.clone()));
                sheets.extend(read);
            }
            Err(e) => failed.push(format!("{name}: {e}")),
        }
    }
    if sheets.is_empty() {
        return Err(failed.join("; "));
    }
    let tables = build(sheets, path)?;
    Ok((from.into_iter().zip(tables).collect(), failed))
}

/// The sheets of `name` (a CSV file has one).
fn read(name: &str, bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    match extension(name).as_str() {
        "csv" => Ok(vec![read_csv(stem(name), bytes)?]),
        "xls" | "xlsx" | "xlsm" => read_excel(bytes),
        _ => Err("Only CSV and Excel files can become a database.".into()),
    }
}

/// Write the non-empty `sheets` to a new SQLite file at `path`, replacing any
/// file already there.
fn build(sheets: Vec<Sheet>, path: &Path) -> Result<Vec<TableInfo>, String> {
    let sheets: Vec<Sheet> = sheets.into_iter().filter(|s| !s.rows.is_empty()).collect();
    if sheets.is_empty() {
        return Err("The file has no data.".into());
    }
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    }
    // Build next to the target and move it in place, so a failure leaves any
    // earlier database as it was.
    let tmp = path.with_extension("sqlite.tmp");
    let _ = std::fs::remove_file(&tmp);
    let written = write(&tmp, sheets);
    match written {
        Ok(tables) => {
            std::fs::rename(&tmp, path).map_err(|e| {
                let _ = std::fs::remove_file(&tmp);
                format!("Could not save {}: {e}", path.display())
            })?;
            Ok(tables)
        }
        Err(e) => {
            let _ = std::fs::remove_file(&tmp);
            Err(e)
        }
    }
}

fn stem(name: &str) -> &str {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    Path::new(base)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(base)
}

fn write(path: &Path, sheets: Vec<Sheet>) -> Result<Vec<TableInfo>, String> {
    let mut conn = Connection::open(path).map_err(|e| e.to_string())?;
    let tx = conn.transaction().map_err(|e| e.to_string())?;
    let mut taken = Vec::<String>::new();
    let mut tables = Vec::new();
    for sheet in sheets {
        // A cell as a number, if it is one.
        let number = |v: &Sql| match v {
            Sql::Integer(_) | Sql::Real(_) => Some(v.clone()),
            Sql::Text(t) if !sheet.typed => csv_number(t),
            _ => None,
        };
        let mut rows = sheet.rows.into_iter();
        let header = rows.next().unwrap_or_default();
        let data: Vec<Vec<Sql>> = rows.collect();
        let width = data
            .iter()
            .map(Vec::len)
            .chain([header.len()])
            .max()
            .unwrap_or(0);
        let columns = column_names(&header, width);
        let table = unique(&sheet.name, "table", &mut taken);
        let types: Vec<&str> = (0..width).map(|i| column_type(&data, i, number)).collect();
        let defs: Vec<String> = columns
            .iter()
            .zip(&types)
            .map(|(c, t)| format!("{} {t}", quote(c)))
            .collect();
        tx.execute_batch(&format!(
            "CREATE TABLE {} ({})",
            quote(&table),
            defs.join(", ")
        ))
        .map_err(|e| e.to_string())?;
        let marks = vec!["?"; width].join(", ");
        let mut insert = tx
            .prepare(&format!("INSERT INTO {} VALUES ({marks})", quote(&table)))
            .map_err(|e| e.to_string())?;
        for mut row in data.iter().cloned() {
            row.resize(width, Sql::Null);
            // Numbers in number columns; text columns keep what the file says ("12e45" stays an ID).
            for (v, t) in row.iter_mut().zip(&types) {
                if *t != "TEXT" {
                    if let Some(n) = number(v) {
                        *v = n;
                    }
                }
            }
            insert
                .execute(rusqlite::params_from_iter(row))
                .map_err(|e| e.to_string())?;
        }
        tables.push(TableInfo {
            name: table,
            columns: width,
            rows: data.len(),
        });
    }
    tx.commit().map_err(|e| e.to_string())?;
    Ok(tables)
}

/// INTEGER when every value is a whole number, REAL when every value is a
/// number, TEXT otherwise (or when the column is empty).
fn column_type(rows: &[Vec<Sql>], i: usize, number: impl Fn(&Sql) -> Option<Sql>) -> &'static str {
    let mut kind = None;
    for v in rows.iter().filter_map(|r| r.get(i)) {
        if *v == Sql::Null {
            continue;
        }
        kind = match (number(v), kind) {
            (Some(Sql::Integer(_)), None | Some("INTEGER")) => Some("INTEGER"),
            (Some(_), _) => Some("REAL"),
            (None, _) => return "TEXT",
        };
    }
    kind.unwrap_or("TEXT")
}

/// Names from the header row: blank ones become `column_N`, repeats get `_2`, `_3`, ….
fn column_names(header: &[Sql], width: usize) -> Vec<String> {
    let mut taken = Vec::new();
    (0..width)
        .map(|i| {
            let name = match header.get(i) {
                Some(Sql::Text(s)) => s.trim().to_string(),
                Some(Sql::Integer(n)) => n.to_string(),
                Some(Sql::Real(f)) => f.to_string(),
                _ => String::new(),
            };
            unique(&name, &format!("column_{}", i + 1), &mut taken)
        })
        .collect()
}

/// `name` (or `fallback` when blank), made distinct from `taken` ignoring case.
fn unique(name: &str, fallback: &str, taken: &mut Vec<String>) -> String {
    let base = match name.trim() {
        "" => fallback.to_string(),
        n => n.to_string(),
    };
    let mut candidate = base.clone();
    let mut n = 2;
    while taken.iter().any(|t| t.eq_ignore_ascii_case(&candidate)) {
        candidate = format!("{base}_{n}");
        n += 1;
    }
    taken.push(candidate.clone());
    candidate
}

fn quote(ident: &str) -> String {
    format!("\"{}\"", ident.replace('"', "\"\""))
}

fn read_csv(name: &str, bytes: &[u8]) -> Result<Sheet, String> {
    let bytes = bytes.strip_prefix(b"\xEF\xBB\xBF").unwrap_or(bytes);
    // Excel saves CSV in the system code page; read what isn't UTF-8 as Latin-1.
    let text = match std::str::from_utf8(bytes) {
        Ok(t) => t.to_string(),
        Err(_) => bytes.iter().map(|&b| b as char).collect(),
    };
    let first = text.lines().next().unwrap_or("");
    let delimiter = b",;\t|"
        .iter()
        .copied()
        .max_by_key(|d| first.bytes().filter(|b| b == d).count())
        .unwrap_or(b',');
    let mut reader = csv::ReaderBuilder::new()
        .has_headers(false)
        .flexible(true)
        .delimiter(delimiter)
        .from_reader(text.as_bytes());
    let mut rows = Vec::new();
    for record in reader.records() {
        let record = record.map_err(|e| format!("The CSV file could not be read: {e}"))?;
        let row: Vec<Sql> = record
            .iter()
            .map(|f| match f.trim() {
                "" => Sql::Null,
                _ => Sql::Text(f.to_string()),
            })
            .collect();
        if row.iter().any(|v| *v != Sql::Null) {
            rows.push(row);
        }
    }
    Ok(Sheet {
        name: name.to_string(),
        rows,
        typed: false,
    })
}

/// A CSV field as a number when it reads as one; codes with leading zeros
/// ("007") are not numbers.
fn csv_number(s: &str) -> Option<Sql> {
    let t = s.trim();
    let digits = t.trim_start_matches(['-', '+']);
    let leading_zero = digits.len() > 1 && digits.starts_with('0') && !digits.starts_with("0.");
    let numeric = t
        .bytes()
        .all(|b| b.is_ascii_digit() || b"+-.eE".contains(&b))
        && t.bytes().any(|b| b.is_ascii_digit());
    if numeric && !leading_zero {
        if let Ok(n) = t.parse::<i64>() {
            return Some(Sql::Integer(n));
        }
        if let Ok(f) = t.parse::<f64>() {
            return Some(Sql::Real(f));
        }
    }
    None
}

fn read_excel(bytes: &[u8]) -> Result<Vec<Sheet>, String> {
    use calamine::{open_workbook_auto_from_rs, Reader};
    let mut book = open_workbook_auto_from_rs(std::io::Cursor::new(bytes.to_vec()))
        .map_err(|e| format!("The Excel file could not be read: {e}"))?;
    let mut sheets = Vec::new();
    for name in book.sheet_names() {
        let range = book
            .worksheet_range(&name)
            .map_err(|e| format!("Sheet {name} could not be read: {e}"))?;
        let rows = range
            .rows()
            .map(|r| r.iter().map(excel_value).collect::<Vec<_>>())
            .filter(|r| r.iter().any(|v| *v != Sql::Null))
            .collect();
        sheets.push(Sheet {
            name,
            rows,
            typed: true,
        });
    }
    Ok(sheets)
}

fn excel_value(cell: &calamine::Data) -> Sql {
    use calamine::Data;
    match cell {
        Data::Int(n) => Sql::Integer(*n),
        Data::Float(f) if f.fract() == 0.0 && f.abs() < 9e15 => Sql::Integer(*f as i64),
        Data::Float(f) => Sql::Real(*f),
        Data::String(s) if s.trim().is_empty() => Sql::Null,
        Data::String(s) => Sql::Text(s.clone()),
        Data::Bool(b) => Sql::Integer(*b as i64),
        Data::DateTime(d) => match d.as_datetime() {
            Some(t) if d.is_datetime() && t.time() == chrono::NaiveTime::MIN => {
                Sql::Text(t.format("%Y-%m-%d").to_string())
            }
            Some(t) if d.is_datetime() => Sql::Text(t.format("%Y-%m-%d %H:%M:%S").to_string()),
            _ => Sql::Real(d.as_f64()),
        },
        Data::DateTimeIso(s) | Data::DurationIso(s) => Sql::Text(s.clone()),
        Data::Error(_) | Data::Empty => Sql::Null,
    }
}

/// The lowercased extension of a file name (after the last `/` or `\`), or "".
fn extension(name: &str) -> String {
    let base = name.rsplit(['/', '\\']).next().unwrap_or(name);
    match base.rsplit_once('.') {
        Some((stem, ext)) if !stem.is_empty() => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

// ---- a turn's attached spreadsheets ----

/// How long a turn's database is kept (later turns of the conversation may still query it).
pub const ATTACHED_DAYS: u64 = 7;

/// What `attach` made.
pub struct Attached {
    /// The database's file name, `attached-1a2b3c4d.sqlite`; empty when nothing could be put in it.
    pub name: String,
    /// What the model needs to know about it, to add to the turn's context.
    pub note: String,
}

/// Put the data of `files` (name, bytes), attached to a turn, in one new SQLite database
/// `attached-<id>.sqlite` in `dir` (older ones there are deleted first), and say what the model
/// needs to know about it. `missing` are the files that could not be fetched ("name: why").
pub fn attach(files: &[(String, Vec<u8>)], missing: Vec<String>, dir: &Path) -> Attached {
    prune(dir);
    let names: Vec<String> = files.iter().map(|(n, _)| n.clone()).collect();
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let id = format!("{:x}", nanos ^ u128::from(std::process::id()));
    let name = format!("attached-{}.sqlite", &id[id.len().saturating_sub(8)..]);
    let path = dir.join(&name);
    let built = if files.is_empty() {
        Err(String::new())
    } else {
        create_combined(files, &path)
    };
    let (tables, mut failed) = match built {
        Ok(done) => done,
        Err(e) => {
            let _ = std::fs::remove_file(&path);
            let mut why = missing;
            if !e.is_empty() {
                why.push(e);
            }
            return Attached {
                name: String::new(),
                note: format!(
                    "\n\n(The user attached these spreadsheets, stored with their files, but they could not be put in a database: {}. {})",
                    names.join(", "),
                    why.join("; ")
                ),
            };
        }
    };
    failed.extend(missing);
    let mut note = format!(
        "\n\n(The user attached spreadsheets. Their data is in the SQLite database `{name}`: call sqlite_schema and sqlite_query with `database: \"{name}\"`. These calls need no approval. The files are also stored with the user's files.)"
    );
    for (file, t) in &tables {
        note.push_str(&format!(
            "\n- {file} → table \"{}\" ({} columns, {} rows)",
            t.name, t.columns, t.rows
        ));
    }
    if !failed.is_empty() {
        note.push_str(&format!("\nNot in the database: {}", failed.join("; ")));
    }
    Attached { name, note }
}

/// Delete the turn databases in `dir` older than `ATTACHED_DAYS`.
pub fn prune(dir: &Path) {
    let max_age = std::time::Duration::from_secs(ATTACHED_DAYS * 86_400);
    for entry in std::fs::read_dir(dir).into_iter().flatten().flatten() {
        let old = entry
            .metadata()
            .and_then(|m| m.modified())
            .ok()
            .and_then(|t| t.elapsed().ok())
            .is_some_and(|age| age > max_age);
        if old {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

// ---- the model's SQLite tools (reads only), for hosts without the desktop's connector ----

pub const SCHEMA_TOOL: &str = "sqlite_schema";
pub const QUERY_TOOL: &str = "sqlite_query";
const DEFAULT_ROWS: usize = 1000;
const MAX_ROWS: usize = 10_000;
/// Stop collecting rows when their JSON gets this big, so a runaway query can't flood the model.
const MAX_BYTES: usize = 8_000_000;

/// A tool for the model: name, description and the JSON schema of its arguments.
pub struct SqliteTool {
    pub name: &'static str,
    pub description: &'static str,
    pub schema: String,
}

/// Whether `name` is one of the tools `run_tool` handles.
pub fn is_tool(name: &str) -> bool {
    name == SCHEMA_TOOL || name == QUERY_TOOL
}

/// The two tools, with the `database` argument.
pub fn tools() -> Vec<SqliteTool> {
    use serde_json::json;
    let database = json!({"type": "string", "description": "Which database file, by file name. Default: the newest attached one."});
    vec![
        SqliteTool {
            name: SCHEMA_TOOL,
            description: "List the tables and views of the database with their columns (name, type, nullable, primary key). Use it to learn the structure before writing SQL.",
            schema: json!({"type": "object", "properties": {"database": database}}).to_string(),
        },
        SqliteTool {
            name: QUERY_TOOL,
            description: "Run ONE read-only statement (SELECT, WITH, VALUES, EXPLAIN, PRAGMA) and get the rows as objects keyed by column name. Use `?` placeholders with `params`. Integers and reals come back as numbers, text as strings, binary as base64 strings.",
            schema: json!({"type": "object", "required": ["sql"], "properties": {
                "sql": {"type": "string", "description": "One SQL statement."},
                "params": {"type": "array", "description": "Values for the placeholders, in order. Numbers, strings, booleans or null. Always pass values here instead of building them into the SQL text."},
                "limit": {"type": "integer", "description": format!("Most rows to return. Default {DEFAULT_ROWS}, max {MAX_ROWS}.")},
                "database": database,
            }}).to_string(),
        },
    ]
}

/// The note for the system prompt about the databases `names` (file names).
pub fn note(names: &[String]) -> String {
    format!(
        "- SQLite (local database files, read only: spreadsheets the user attached, and databases made from CSV and Excel files). Call sqlite_schema first to learn the tables, then sqlite_query, always with `params` placeholders (?) for values; pass `database` (a file name): {}. These calls need no approval.\n",
        names.join(", ")
    )
}

/// Run `sqlite_schema` or `sqlite_query` (`input` is the JSON arguments) on one of `databases`
/// (the first when the model names none). The answer is JSON text; an error is SQLite's own message.
pub fn run_tool(
    databases: &[std::path::PathBuf],
    name: &str,
    input: &str,
) -> Result<String, String> {
    use rusqlite::OpenFlags;
    let args: serde_json::Value =
        serde_json::from_str(input).unwrap_or_else(|_| serde_json::json!({}));
    let wanted = args["database"].as_str().unwrap_or("").trim();
    let file = if wanted.is_empty() {
        databases.first().ok_or("There are no databases.")?
    } else {
        databases
            .iter()
            .find(|p| {
                p.file_name()
                    .is_some_and(|n| n.to_string_lossy().eq_ignore_ascii_case(wanted))
            })
            .ok_or_else(|| {
                let all: Vec<String> = databases
                    .iter()
                    .filter_map(|p| p.file_name().map(|n| n.to_string_lossy().into_owned()))
                    .collect();
                format!(
                    "`{wanted}` is not one of the databases: {}.",
                    all.join(", ")
                )
            })?
    };
    let conn =
        Connection::open_with_flags(file, OpenFlags::SQLITE_OPEN_READ_ONLY).map_err(sql_err)?;
    let out = match name {
        SCHEMA_TOOL => schema(&conn)?,
        QUERY_TOOL => query(&conn, &args)?,
        other => return Err(format!("Unknown tool {other}.")),
    };
    let mut text = out.to_string();
    if text.len() > 100_000 {
        let mut cut = 100_000;
        while !text.is_char_boundary(cut) {
            cut -= 1;
        }
        text.truncate(cut);
        text.push_str("\n…[truncated]");
    }
    Ok(text)
}

fn sql_err(e: rusqlite::Error) -> String {
    match e {
        rusqlite::Error::SqliteFailure(_, Some(msg)) => msg,
        other => other.to_string(),
    }
}

fn schema(conn: &Connection) -> Result<serde_json::Value, String> {
    use serde_json::json;
    let mut list = conn
        .prepare("SELECT name, type FROM sqlite_master WHERE type IN ('table', 'view') AND name NOT LIKE 'sqlite_%' ORDER BY type, name")
        .map_err(sql_err)?;
    let entries: Vec<(String, String)> = list
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?)))
        .map_err(sql_err)?
        .collect::<Result<_, _>>()
        .map_err(sql_err)?;
    let mut tables = Vec::new();
    for (name, kind) in entries {
        let mut info = conn
            .prepare(&format!("PRAGMA table_info({})", quote(&name)))
            .map_err(sql_err)?;
        let columns: Vec<serde_json::Value> = info
            .query_map([], |r| {
                Ok(json!({
                    "name": r.get::<_, String>(1)?,
                    "type": r.get::<_, String>(2)?,
                    "nullable": r.get::<_, i64>(3)? == 0,
                    "primary_key": r.get::<_, i64>(5)? > 0,
                }))
            })
            .map_err(sql_err)?
            .collect::<Result<_, _>>()
            .map_err(sql_err)?;
        tables.push(json!({
            "schema": null,
            "name": name,
            "type": if kind == "view" { "VIEW" } else { "TABLE" },
            "columns": columns,
        }));
    }
    Ok(json!({ "tables": tables }))
}

fn query(conn: &Connection, args: &serde_json::Value) -> Result<serde_json::Value, String> {
    use rusqlite::types::ValueRef;
    use serde_json::{json, Value};
    let sql = args["sql"]
        .as_str()
        .ok_or("Missing string argument `sql`.")?
        .trim()
        .trim_end_matches(|c: char| c == ';' || c.is_whitespace());
    if sql.is_empty() {
        return Err("`sql` is empty.".into());
    }
    let params: Vec<Sql> = match &args["params"] {
        Value::Null => vec![],
        Value::Array(a) => a
            .iter()
            .map(|p| match p {
                Value::Null => Ok(Sql::Null),
                Value::Bool(b) => Ok(Sql::Integer(*b as i64)),
                Value::Number(n) => match n.as_i64() {
                    Some(i) => Ok(Sql::Integer(i)),
                    None => n
                        .as_f64()
                        .map(Sql::Real)
                        .ok_or("A number parameter is out of range."),
                },
                Value::String(s) => Ok(Sql::Text(s.clone())),
                other => Ok(Sql::Text(other.to_string())),
            })
            .collect::<Result<_, &str>>()?,
        _ => return Err("`params` must be an array.".into()),
    };
    let limit = args["limit"]
        .as_u64()
        .map_or(DEFAULT_ROWS, |n| (n as usize).clamp(1, MAX_ROWS));
    let mut stmt = conn.prepare(sql).map_err(sql_err)?;
    if !stmt.readonly() {
        return Err("`sqlite_query` only runs reads. These databases are read only.".into());
    }
    let columns: Vec<String> = stmt.column_names().into_iter().map(String::from).collect();
    let mut rows_out = Vec::new();
    let mut truncated = false;
    let mut bytes = 0;
    let mut rows = stmt
        .query(rusqlite::params_from_iter(params))
        .map_err(sql_err)?;
    while let Some(row) = rows.next().map_err(sql_err)? {
        if rows_out.len() >= limit || bytes > MAX_BYTES {
            truncated = true;
            break;
        }
        let mut object = serde_json::Map::new();
        for (i, column) in columns.iter().enumerate() {
            let mut key = column.clone();
            let mut n = 2;
            while object.contains_key(&key) {
                key = format!("{column}_{n}");
                n += 1;
            }
            let value = match row.get_ref(i).map_err(sql_err)? {
                ValueRef::Null => Value::Null,
                ValueRef::Integer(i) => json!(i),
                ValueRef::Real(f) => {
                    serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)
                }
                ValueRef::Text(t) => Value::String(String::from_utf8_lossy(t).into_owned()),
                ValueRef::Blob(b) => {
                    use base64::Engine;
                    Value::String(base64::engine::general_purpose::STANDARD.encode(b))
                }
            };
            bytes += key.len() + value.to_string().len();
            object.insert(key, value);
        }
        rows_out.push(Value::Object(object));
    }
    Ok(
        json!({ "columns": columns, "row_count": rows_out.len(), "truncated": truncated, "rows": rows_out }),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn csv_becomes_a_typed_table() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let path = dir.join("Sales.sqlite");
        let csv = "Region;Units;Price;Code;\nNorth;3;1.5;007;x\nSouth;4;2;010;\n\n";
        let tables = create("reports/Sales.csv", csv.as_bytes(), &path).unwrap();
        assert_eq!(tables.len(), 1);
        assert_eq!(
            (tables[0].name.as_str(), tables[0].columns, tables[0].rows),
            ("Sales", 5, 2)
        );
        let conn = Connection::open(&path).unwrap();
        let sql: String = conn
            .query_row(
                "SELECT sql FROM sqlite_master WHERE name = 'Sales'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(
            sql,
            r#"CREATE TABLE "Sales" ("Region" TEXT, "Units" INTEGER, "Price" REAL, "Code" TEXT, "column_5" TEXT)"#
        );
        let total: f64 = conn
            .query_row(r#"SELECT sum("Units" * "Price") FROM "Sales""#, [], |r| {
                r.get(0)
            })
            .unwrap();
        assert_eq!(total, 12.5);
        drop(conn);
    }

    #[test]
    fn ids_that_look_like_numbers_stay_as_written() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let path = dir.join("organizations.sqlite");
        let csv = "Index,Organization Id,Name,Website,Country,Description,Founded,Industry,Number of employees
            1,FAB0d41d5b5d22c,Ferrell LLC,https://price.net/,Papua New Guinea,Horizontal empowering knowledgebase,1990,Plastics,3498
            2,12e45,\"Smith, Jones and Co\",https://x.org/,Chile,Quoted name,2001,Retail,12
";
        let tables = create("organizations.csv", csv.as_bytes(), &path).unwrap();
        assert_eq!((tables[0].columns, tables[0].rows), (9, 2));
        let conn = Connection::open(&path).unwrap();
        let (id, name, founded): (String, String, i64) = conn
            .query_row(
                r#"SELECT "Organization Id", "Name", "Founded" FROM "organizations" WHERE "Index" = 2"#,
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
            )
            .unwrap();
        assert_eq!(
            (id.as_str(), name.as_str(), founded),
            ("12e45", "Smith, Jones and Co", 2001)
        );
        drop(conn);
    }

    #[test]
    fn several_files_make_one_database() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let path = dir.join("attached-x.sqlite");
        let files = vec![
            ("Sales.csv".to_string(), b"Region,Units\nNorth,3\n".to_vec()),
            ("sales.CSV".to_string(), b"Region,Units\nSouth,4\n".to_vec()),
            ("empty.csv".to_string(), b"\n\n".to_vec()),
            ("notes.txt".to_string(), b"x".to_vec()),
        ];
        let (tables, failed) = create_combined(&files, &path).unwrap();
        let names: Vec<(&str, &str)> = tables
            .iter()
            .map(|(f, t)| (f.as_str(), t.name.as_str()))
            .collect();
        assert_eq!(names, [("Sales.csv", "Sales"), ("sales.CSV", "sales_2")]);
        assert_eq!(failed.len(), 2);
        assert!(failed[0].starts_with("empty.csv: "));
        assert!(failed[1].starts_with("notes.txt: "));
        let conn = Connection::open(&path).unwrap();
        let units: i64 = conn
            .query_row(r#"SELECT "Units" FROM "sales_2""#, [], |r| r.get(0))
            .unwrap();
        assert_eq!(units, 4);
        drop(conn);
        assert!(create_combined(&files[2..], &dir.join("none.sqlite")).is_err());
    }

    #[test]
    fn repeated_and_blank_names_are_made_distinct() {
        let header = [Sql::Text("a".into()), Sql::Null, Sql::Text("A".into())];
        assert_eq!(
            column_names(&header, 4),
            ["a", "column_2", "A_2", "column_4"]
        );
    }

    #[test]
    fn attached_spreadsheets_are_read_back_by_the_tools() {
        let _dir_tmp = tempfile::tempdir().unwrap();
        let dir = _dir_tmp.path().to_path_buf();
        let files = vec![(
            "Sales.csv".to_string(),
            b"Region,Units\nNorth,3\nSouth,4\n".to_vec(),
        )];
        let a = attach(&files, vec!["gone.csv: It no longer exists.".into()], &dir);
        assert!(a.name.starts_with("attached-") && a.name.ends_with(".sqlite"));
        assert!(a.note.contains("table \"Sales\" (2 columns, 2 rows)"));
        assert!(a.note.contains("Not in the database: gone.csv"));
        let dbs = vec![dir.join(&a.name)];
        let schema = run_tool(&dbs, SCHEMA_TOOL, "{}").unwrap();
        assert!(schema.contains("\"Units\""));
        let out = run_tool(
            &dbs,
            QUERY_TOOL,
            r#"{"sql":"SELECT sum(Units) AS n FROM Sales WHERE Region = ?","params":["South"]}"#,
        )
        .unwrap();
        assert!(out.contains("\"n\":4"), "{out}");
        assert!(run_tool(&dbs, QUERY_TOOL, r#"{"sql":"DELETE FROM Sales"}"#).is_err());
        assert!(run_tool(
            &dbs,
            QUERY_TOOL,
            r#"{"sql":"SELECT 1","database":"other.sqlite"}"#
        )
        .is_err());
        let none = attach(&[], vec![], &dir);
        assert!(none.name.is_empty() && none.note.contains("could not be put"));
    }
}
