//! What the database connectors (SQLite, PostgreSQL, SQL Server) share: the
//! three tools, request parsing, the read-only check and the result shape.
//!
//! Every database connector offers the same tools, so a generated app can talk
//! to any of them the same way:
//!
//! - `<id>_schema`: tables and columns;
//! - `<id>_query`: one read-only statement, rows back as objects;
//! - `<id>_execute`: one statement that changes data or structure.

use super::{Access, Tool};
use serde_json::{json, Map, Value};

pub const DEFAULT_ROWS: usize = 1000;
pub const MAX_ROWS: usize = 10_000;
/// Stop collecting rows when their JSON gets this big, so a runaway query
/// can't flood the app or the model.
const MAX_BYTES: usize = 8_000_000;

/// The three tools of one database connector. `extra` is merged into every
/// tool's `properties` (SQLite uses it for the `database` choice).
pub fn tools(
    names: [&'static str; 3],
    query_help: &'static str,
    execute_help: &'static str,
    extra: Value,
) -> Vec<Tool> {
    let with_extra = |mut props: Value| {
        if let (Some(into), Some(from)) = (props.as_object_mut(), extra.as_object()) {
            for (k, v) in from {
                into.insert(k.clone(), v.clone());
            }
        }
        json!({ "type": "object", "properties": props })
    };
    let statement = json!({
        "sql": { "type": "string", "description": "One SQL statement." },
        "params": {
            "type": "array",
            "description": "Values for the placeholders, in order. Numbers, strings, booleans or null. Always pass values here instead of building them into the SQL text."
        }
    });
    let mut query_props = statement.clone();
    query_props["limit"] = json!({
        "type": "integer",
        "description": format!("Most rows to return. Default {DEFAULT_ROWS}, max {MAX_ROWS}.")
    });
    vec![
        Tool {
            name: names[0],
            title: "Read a database",
            description: "List the tables and views of the database with their columns (name, type, nullable, primary key). Use it to learn the structure before writing SQL.",
            schema: with_extra(json!({})),
            access: Access::Read,
        },
        Tool {
            name: names[1],
            title: "Read a database",
            description: query_help,
            schema: with_extra_required(with_extra(query_props)),
            access: Access::Read,
        },
        Tool {
            name: names[2],
            title: "Change a database",
            description: execute_help,
            schema: with_extra_required(with_extra(statement)),
            access: Access::Change,
        },
    ]
}

fn with_extra_required(mut schema: Value) -> Value {
    schema["required"] = json!(["sql"]);
    schema
}

pub struct Request {
    pub sql: String,
    pub params: Vec<Value>,
    pub limit: usize,
    /// Say where each result column comes from (`Rows::origins`): set by the
    /// connector when privacy is on.
    pub origins: bool,
}

/// The `sql`, `params` and `limit` of a query or execute call.
pub fn request(args: &Value) -> Result<Request, String> {
    let sql = args["sql"]
        .as_str()
        .ok_or("Missing string argument `sql`.")?
        .trim()
        .trim_end_matches(|c: char| c == ';' || c.is_whitespace())
        .to_string();
    if sql.is_empty() {
        return Err("`sql` is empty.".into());
    }
    let params = match &args["params"] {
        Value::Null => Vec::new(),
        Value::Array(items) => items.clone(),
        _ => return Err("`params` must be an array.".into()),
    };
    let limit = args["limit"]
        .as_u64()
        .map_or(DEFAULT_ROWS, |n| (n as usize).clamp(1, MAX_ROWS));
    Ok(Request {
        sql,
        params,
        limit,
        origins: false,
    })
}

/// `sql` without its leading whitespace and comments.
fn strip_leading_comments(sql: &str) -> &str {
    let mut s = sql.trim_start();
    loop {
        if let Some(rest) = s.strip_prefix("--") {
            s = rest.split_once('\n').map_or("", |(_, r)| r).trim_start();
        } else if let Some(rest) = s.strip_prefix("/*") {
            s = rest.split_once("*/").map_or("", |(_, r)| r).trim_start();
        } else {
            return s;
        }
    }
}

/// Is `word` one of the whitespace/punctuation separated words of `sql`
/// (ignoring case)? A coarse check: string literals count too.
pub fn has_word(sql: &str, word: &str) -> bool {
    sql.split(|c: char| !(c.is_alphanumeric() || c == '_'))
        .any(|w| w.eq_ignore_ascii_case(word))
}

/// Refuse anything that does not start like a read. `allowed` are the leading
/// keywords that may start a query. Each connector adds its own enforcement
/// on top (read-only connection or transaction).
pub fn check_read_only(sql: &str, allowed: &[&str]) -> Result<(), String> {
    let first = strip_leading_comments(sql)
        .split(|c: char| !c.is_alphabetic())
        .next()
        .unwrap_or("")
        .to_ascii_lowercase();
    if allowed.contains(&first.as_str()) {
        Ok(())
    } else {
        Err(format!(
            "`query` only runs reads ({}). To change data or structure use `execute`.",
            allowed.join(", ").to_uppercase()
        ))
    }
}

/// Rows being collected, up to a row and size limit.
pub struct Rows {
    pub columns: Vec<String>,
    rows: Vec<Value>,
    limit: usize,
    bytes: usize,
    pub truncated: bool,
    /// Where each column comes from (`table.column` or `schema.table.column`;
    /// `None` for an expression), when the database says and privacy asks
    /// for it (`crate::privacy::wants_origins`).
    pub origins: Option<Vec<Option<String>>>,
}

impl Rows {
    pub fn new(limit: usize) -> Self {
        Self {
            columns: Vec::new(),
            rows: Vec::new(),
            limit,
            bytes: 0,
            truncated: false,
            origins: None,
        }
    }

    /// Add one row (values in column order). False once no more fit.
    pub fn push(&mut self, values: Vec<Value>) -> bool {
        if self.rows.len() >= self.limit || self.bytes > MAX_BYTES {
            self.truncated = true;
            return false;
        }
        let mut row = Map::new();
        for (i, v) in values.into_iter().enumerate() {
            let name = self
                .columns
                .get(i)
                .cloned()
                .unwrap_or_else(|| format!("column{}", i + 1));
            let mut key = name.clone();
            let mut n = 2;
            while row.contains_key(&key) {
                key = format!("{name}_{n}");
                n += 1;
            }
            self.bytes += key.len() + v.to_string().len();
            row.insert(key, v);
        }
        self.rows.push(Value::Object(row));
        true
    }

    pub fn into_json(self) -> Value {
        let mut out = json!({
            "columns": self.columns,
            "row_count": self.rows.len(),
            "truncated": self.truncated,
            "rows": self.rows,
        });
        if let Some(origins) = self.origins.filter(|o| o.len() == self.columns.len()) {
            out["origins"] = json!(origins);
        }
        out
    }

    /// The collected rows, for building something else out of them.
    pub fn into_rows(self) -> Vec<Value> {
        self.rows
    }
}

/// `{"tables": [...]}` from rows with the columns `schema_name`, `table_name`,
/// `table_type`, `column_name`, `data_type`, `is_nullable` ("YES"/"NO") and
/// `is_pk`, ordered by table.
pub fn tables_from_rows(rows: &[Value]) -> Value {
    let mut tables: Vec<Value> = Vec::new();
    for r in rows {
        let (schema, name) = (
            r["schema_name"].as_str(),
            r["table_name"].as_str().unwrap_or(""),
        );
        let same = tables
            .last()
            .is_some_and(|t| t["name"] == name && t["schema"].as_str() == schema);
        if !same {
            tables.push(json!({
                "schema": schema,
                "name": name,
                "type": r["table_type"].as_str().unwrap_or("TABLE"),
                "columns": [],
            }));
        }
        let pk = match &r["is_pk"] {
            Value::Bool(b) => *b,
            Value::Number(n) => n.as_i64() == Some(1),
            _ => false,
        };
        tables.last_mut().unwrap()["columns"]
            .as_array_mut()
            .unwrap()
            .push(json!({
                "name": r["column_name"],
                "type": r["data_type"],
                "nullable": r["is_nullable"].as_str() == Some("YES"),
                "primary_key": pk,
            }));
    }
    json!({ "tables": tables })
}

/// Text of the permission dialog: what is about to run.
pub fn describe(label: &str, tool: &str, args: &Value) -> String {
    if tool.ends_with("_schema") {
        return format!("Read the structure of the {label} database.");
    }
    let sql: String = args["sql"]
        .as_str()
        .unwrap_or("")
        .chars()
        .take(1500)
        .collect();
    let more = if args["sql"]
        .as_str()
        .is_some_and(|s| s.chars().count() > 1500)
    {
        "\n…"
    } else {
        ""
    };
    let params = args["params"].as_array().map_or(0, Vec::len);
    let verb = if tool.ends_with("_execute") {
        "Change"
    } else {
        "Read"
    };
    let with = if params > 0 {
        format!(
            "\n\nwith {params} value(s): {}",
            clip_params(&args["params"])
        )
    } else {
        String::new()
    };
    format!("{verb} the {label} database:\n\n{sql}{more}{with}")
}

fn clip_params(params: &Value) -> String {
    let text = params.to_string();
    if text.chars().count() > 300 {
        format!("{}…", text.chars().take(300).collect::<String>())
    } else {
        text
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_are_told_from_writes() {
        let ok = |s: &str| check_read_only(s, &["select", "with"]).is_ok();
        assert!(ok("SELECT 1"));
        assert!(ok(
            "  -- note\n /* x */ with a as (select 1) select * from a"
        ));
        assert!(!ok("delete from t"));
        assert!(!ok("drop table t"));
        assert!(!ok(""));
        assert!(has_word("select * into t2 from t", "INTO"));
        assert!(!has_word("select intonation from t", "into"));
    }

    #[test]
    fn parses_requests() {
        let r = request(&json!({ "sql": " select 1 ; ", "params": [1, "a"], "limit": 5 })).unwrap();
        assert_eq!(
            (r.sql.as_str(), r.params.len(), r.limit),
            ("select 1", 2, 5)
        );
        assert!(request(&json!({})).is_err());
        assert!(request(&json!({ "sql": ";" })).is_err());
        assert!(request(&json!({ "sql": "x", "params": 3 })).is_err());
        assert_eq!(
            request(&json!({ "sql": "x", "limit": 99999999 }))
                .unwrap()
                .limit,
            MAX_ROWS
        );
    }

    #[test]
    fn rows_stop_at_the_limit_and_rename_duplicates() {
        let mut rows = Rows::new(2);
        rows.columns = vec!["a".into(), "a".into()];
        assert!(rows.push(vec![json!(1), json!(2)]));
        assert!(rows.push(vec![json!(3), json!(4)]));
        assert!(!rows.push(vec![json!(5), json!(6)]));
        let out = rows.into_json();
        assert_eq!(out["row_count"], 2);
        assert_eq!(out["truncated"], true);
        assert_eq!(out["rows"][0], json!({ "a": 1, "a_2": 2 }));
    }
}
