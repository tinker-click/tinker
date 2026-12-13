//! Microsoft SQL Server (and Azure SQL) over TDS. One short-lived connection
//! per tool call. Placeholders are `@P1`, `@P2`, …
//!
//! Several connections can be set up, each to its own server and database with
//! its own sign-in. The form's own fields are the main connection; the others
//! are a JSON list in `connections` (no passwords) whose passwords are sealed
//! together in `connection_passwords`, by each connection's `id`. A tool call
//! picks one with `connection` (its name); without it, the main one is used.

use super::{sql, Connector, Field, Kind, Tool, Values};
use base64::Engine;
use futures_util::{future::BoxFuture, TryStreamExt};
use serde_json::{json, Map, Value};
use std::time::Duration;
use tiberius::{
    AuthMethod, Client, ColumnData, Config, EncryptionLevel, FromSql, Query, QueryItem,
};
use tokio::net::TcpStream;
use tokio_util::compat::{Compat, TokioAsyncWriteCompatExt};

pub struct SqlServer;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const AUTH: &[&str] = &["sql", "windows"];
const ENCRYPTION: &[&str] = &["on", "required", "off"];

type Conn = Client<Compat<TcpStream>>;

impl Connector for SqlServer {
    fn id(&self) -> &'static str {
        "sqlserver"
    }

    fn name(&self) -> &'static str {
        "SQL Server"
    }

    fn description(&self) -> &'static str {
        "Read and change a Microsoft SQL Server or Azure SQL database."
    }

    fn guide(&self) -> &'static str {
        "Microsoft SQL Server databases (T-SQL). Call sqlserver_schema first to learn the tables, then sqlserver_query (reads) and sqlserver_execute (INSERT/UPDATE/DELETE/DDL, one statement per call), always with `params` placeholders (@P1, @P2…) for values. Use TOP or OFFSET/FETCH to page. When more than one connection is set up, pass `connection` (its name) to every call; without it the first one is used. Build apps so the widget calls tinker.connector(\"sqlserver\", \"query\", {sql, params, connection}) itself and keeps the data live; show values with textContent, never innerHTML."
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::new("host", "Server", Kind::Text).required().placeholder("localhost"),
            Field::new("port", "Port", Kind::Number).default("1433"),
            Field::new("database", "Database", Kind::Text).required(),
            Field::new("name", "Connection name", Kind::Text)
                .placeholder("The database name")
                .help("How apps and the assistant choose this connection when there are several."),
            Field::new("auth", "Sign in with", Kind::Select)
                .options(AUTH)
                .default("sql")
                .help("sql: a SQL Server login. windows: your Windows account (Windows only)."),
            Field::new("user", "User", Kind::Text)
                .help("For a SQL login. For apps that only read, use a login with read-only rights."),
            Field::new("password", "Password", Kind::Password),
            Field::new("encryption", "Encryption (TLS)", Kind::Select)
                .options(ENCRYPTION)
                .default("on")
                .help("on: encrypt the sign-in and data when the server supports it. required: refuse otherwise. off: unencrypted."),
            Field::new("trust_certificate", "Trust the server certificate", Kind::Bool)
                .default("false")
                .help("Needed for servers with a self-signed certificate, such as a local SQL Server."),
            Field::new(CONNECTIONS, "Other connections", Kind::Text)
                .placeholder("[]")
                .help("More databases, each with its own server and sign-in, as a JSON list: [{\"id\": \"sales\", \"name\": \"Sales\", \"host\": \"…\", \"port\": 1433, \"database\": \"…\", \"auth\": \"sql\", \"user\": \"…\", \"encryption\": \"on\", \"trust_certificate\": false, \"privacy\": \"off\"}]. Each has its own privacy (off, pseudonymize or private, with privacy_protect and privacy_allow). No passwords here."),
            Field::new(PASSWORDS, "Passwords of the other connections", Kind::Password)
                .help("A JSON object of passwords by connection id: {\"sales\": \"…\"}. Only the ones given change; null removes one."),
        ]
        .into_iter()
        .chain(crate::privacy::fields())
        .collect()
    }

    fn validate(&self, values: &Values) -> Result<(), String> {
        let all = connections(values)?;
        for (i, c) in all.iter().enumerate() {
            let get = |k: &str| c.values.get(k).map_or("", |s| s.trim());
            let problem = if i > 0 && (get("host").is_empty() || get("database").is_empty()) {
                Some("fill in the server and the database")
            } else if !get("port").is_empty() && get("port").parse::<u16>().is_err() {
                Some("the port must be a number")
            } else if !get("auth").is_empty() && !AUTH.contains(&get("auth")) {
                Some("sign in with sql or windows")
            } else if !get("encryption").is_empty() && !ENCRYPTION.contains(&get("encryption")) {
                Some("encryption is on, required or off")
            } else if get("auth") != "windows" && get("user").is_empty() {
                Some("fill in the user, or sign in with windows")
            } else {
                None
            };
            if let Some(p) = problem {
                return Err(if i == 0 {
                    format!("{}{}.", p[..1].to_uppercase(), &p[1..])
                } else {
                    format!("Connection {}: {p}.", c.name)
                });
            }
            if all[..i]
                .iter()
                .any(|o| o.name.eq_ignore_ascii_case(&c.name))
            {
                return Err(format!(
                    "Two connections are called {}. Give each its own name.",
                    c.name
                ));
            }
        }
        Ok(())
    }

    fn merge_secret(
        &self,
        key: &str,
        stored: Option<&str>,
        unreadable: bool,
        input: &str,
    ) -> Result<String, String> {
        if key != PASSWORDS {
            return Ok(input.to_string());
        }
        let mut given: Map<String, Value> = serde_json::from_str(input).map_err(|_| {
            "The passwords of the other connections must be a JSON object, such as {\"sales\": \"…\"}."
                .to_string()
        })?;
        // The other connections' passwords are one sealed value. When this computer can't
        // open it, a change would lose every password in it: only on an explicit reset.
        let reset = given.remove(RESET) == Some(Value::Bool(true));
        if unreadable && !reset {
            return Err(UNREADABLE.into());
        }
        let mut kept = if reset { Map::new() } else { passwords(stored) };
        for (id, pw) in given {
            match pw {
                Value::Null => {
                    kept.remove(&id);
                }
                Value::String(s) if s.is_empty() => {} // blank keeps it
                Value::String(s) => {
                    kept.insert(id, Value::String(s));
                }
                // The connection became the main one: its password moves along (see `settle`).
                Value::Object(o) if o.get("to_main") == Some(&Value::Bool(true)) => {
                    // None stored: the main connection is then without one, not with the old one's.
                    let pw = kept
                        .remove(&id)
                        .unwrap_or_else(|| Value::String(String::new()));
                    kept.insert(TO_MAIN.into(), pw);
                }
                _ => return Err("Each password must be text.".into()),
            }
        }
        Ok(Value::Object(kept).to_string())
    }

    fn settle(&self, values: &mut Values) -> Vec<&'static str> {
        let mut kept = passwords(values.get(PASSWORDS).map(String::as_str));
        let Some(Value::String(pw)) = kept.remove(TO_MAIN) else {
            return Vec::new();
        };
        values.insert("password".into(), pw);
        values.insert(PASSWORDS.into(), Value::Object(kept).to_string());
        vec!["password", PASSWORDS]
    }

    fn parts(&self, values: &Values) -> Vec<(String, Values)> {
        connections(values).map_or_else(
            |_| vec![(String::new(), values.clone())],
            |all| all.into_iter().map(|c| (c.name, c.values)).collect(),
        )
    }

    fn part_values(&self, values: &Values, args: &Value) -> Values {
        pick(values, &args["connection"]).map_or_else(|_| values.clone(), |c| c.values)
    }

    fn prompt_note(&self, values: &Values) -> Option<String> {
        let all = connections(values).ok()?;
        if all.len() < 2 {
            return None;
        }
        let list: Vec<String> = all
            .iter()
            .map(|c| {
                let db = c.values.get("database").map_or("", |s| s.trim());
                format!("\"{}\" (database {db})", c.name)
            })
            .collect();
        Some(format!(
            "Connections (pass one as `connection`; the first is the default): {}.",
            list.join(", ")
        ))
    }

    fn tools(&self) -> Vec<Tool> {
        sql::tools(
            ["sqlserver_schema", "sqlserver_query", "sqlserver_execute"],
            "Run ONE read-only T-SQL statement (SELECT, WITH, VALUES) and get the rows as objects keyed by column name. Use @P1, @P2… placeholders with `params`. Integers, floats and decimals come back as numbers, text/dates/guids as strings, binary as base64 strings. SELECT … INTO is refused.",
            "Run ONE T-SQL statement that changes data or structure (INSERT, UPDATE, DELETE, CREATE TABLE, …). Returns rows_affected; add an OUTPUT clause to get rows back. Use @P1, @P2… placeholders with `params`. Never delete or drop anything the user did not ask for.",
            json!({ "connection": { "type": "string", "description": "Which configured connection, by name. Default: the first one." } }),
        )
    }

    fn test_connection<'a>(
        &'a self,
        values: &'a Values,
        name: &'a str,
    ) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move { test_one(&pick(values, &json!(name))?.values).await })
    }

    fn test<'a>(&'a self, values: &'a Values) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let all = connections(values)?;
            let results =
                futures_util::future::join_all(all.iter().map(|c| test_one(&c.values))).await;
            if all.len() == 1 {
                return results.into_iter().next().unwrap();
            }
            let failed = results.iter().any(Result::is_err);
            let text = all
                .iter()
                .zip(results)
                .map(|(c, r)| format!("{}: {}", c.name, r.unwrap_or_else(|e| e)))
                .collect::<Vec<_>>()
                .join("\n");
            if failed {
                Err(text)
            } else {
                Ok(text)
            }
        })
    }

    fn call<'a>(
        &'a self,
        tool: &'a str,
        values: &'a Values,
        args: &'a Value,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let part = pick(values, &args["connection"])?.values;
            let cfg = Cfg::new(&part)?;
            match tool {
                "sqlserver_schema" => {
                    let mut client = connect(&cfg).await?;
                    let rows = run(&mut client, SCHEMA_SQL, &[], 50_000).await?;
                    Ok(sql::tables_from_rows(&rows.into_rows()))
                }
                "sqlserver_query" => {
                    let req = sql::request(args)?;
                    sql::check_read_only(&req.sql, &["select", "with", "values"])?;
                    only_reads(&req.sql)?;
                    let mut client = connect(&cfg).await?;
                    let origins = if crate::privacy::wants_origins(&part) {
                        origins(&mut client, &req.sql, &req.params).await
                    } else {
                        None
                    };
                    let mut rows =
                        run(&mut client, &read_batch(&req.sql), &req.params, req.limit).await?;
                    rows.origins = origins;
                    Ok(rows.into_json())
                }
                "sqlserver_execute" => {
                    let req = sql::request(args)?;
                    let mut client = connect(&cfg).await?;
                    if sql::has_word(&req.sql, "output") {
                        let origins = if crate::privacy::wants_origins(&part) {
                            origins(&mut client, &req.sql, &req.params).await
                        } else {
                            None
                        };
                        let mut rows = run(&mut client, &req.sql, &req.params, req.limit).await?;
                        rows.origins = origins;
                        let mut out = rows.into_json();
                        out["rows_affected"] = out["row_count"].clone();
                        return Ok(out);
                    }
                    let mut query = Query::new(req.sql.as_str());
                    bind(&mut query, &req.params)?;
                    let done = query.execute(&mut client).await.map_err(err)?;
                    Ok(json!({ "rows_affected": done.total() }))
                }
                other => Err(format!("Unknown SQL Server tool `{other}`.")),
            }
        })
    }

    fn describe(&self, tool: &str, args: &Value) -> String {
        let which = args["connection"]
            .as_str()
            .map(str::trim)
            .filter(|c| !c.is_empty());
        let label = which.map_or("SQL Server".to_string(), |c| format!("SQL Server ({c})"));
        sql::describe(&label, tool, args)
    }
}

const CONNECTIONS: &str = "connections";
const PASSWORDS: &str = "connection_passwords";
/// In the passwords the form sends: start again from none (the stored ones can't be opened here).
const RESET: &str = "__reset";
const UNREADABLE: &str = "The passwords of the other connections were saved on another computer and can't be opened on this one. Enter them again here (the ones not entered are then forgotten), or set a vault password in /security on each computer so that all of them can open what the others save.";
/// Where `merge_secret` parks a password on its way to the main connection.
const TO_MAIN: &str = "\u{0}to_main";

/// One connection: its name, and its settings under the form's own keys.
struct Connection {
    name: String,
    values: Values,
}

/// The stored passwords of the other connections, by id.
fn passwords(stored: Option<&str>) -> Map<String, Value> {
    stored
        .and_then(|s| serde_json::from_str::<Map<String, Value>>(s).ok())
        .unwrap_or_default()
}

/// Every connection, the main one (the form's own fields) first. A connection
/// is called by its `name`, or else by its database.
fn connections(values: &Values) -> Result<Vec<Connection>, String> {
    let name_of = |v: &Values| {
        let get = |k: &str| v.get(k).map_or("", |s| s.trim()).to_string();
        Some(get("name"))
            .filter(|n| !n.is_empty())
            .unwrap_or_else(|| get("database"))
    };
    let mut out = vec![Connection {
        name: name_of(values),
        values: values.clone(),
    }];
    let list = values.get(CONNECTIONS).map_or("", |s| s.trim());
    if list.is_empty() {
        return Ok(out);
    }
    let bad = || "Other connections must be a JSON list of connections.".to_string();
    let items: Vec<Value> = serde_json::from_str(list).map_err(|_| bad())?;
    let secrets = passwords(values.get(PASSWORDS).map(String::as_str));
    for item in items {
        let mut v = Values::new();
        for (k, val) in item.as_object().ok_or_else(bad)? {
            let text = match val {
                Value::String(s) => s.clone(),
                Value::Null => continue,
                other => other.to_string(),
            };
            v.insert(k.clone(), text);
        }
        v.remove("password"); // passwords are sealed, never in this list
        let name = name_of(&v);
        let id = v.get("id").map_or("", |s| s.trim()).to_string();
        let key = if id.is_empty() { name.clone() } else { id };
        if let Some(pw) = secrets.get(&key).and_then(Value::as_str) {
            v.insert("password".into(), pw.to_string());
        }
        out.push(Connection { name, values: v });
    }
    Ok(out)
}

/// The connection a call asks for by name (in any case), or the main one.
fn pick(values: &Values, which: &Value) -> Result<Connection, String> {
    let mut all = connections(values)?;
    let Some(wanted) = which.as_str().map(str::trim).filter(|w| !w.is_empty()) else {
        return Ok(all.remove(0));
    };
    match all.iter().position(|c| c.name.eq_ignore_ascii_case(wanted)) {
        Some(i) => Ok(all.remove(i)),
        None => Err(format!(
            "There is no SQL Server connection called {wanted}. The connections are: {}.",
            all.iter()
                .map(|c| c.name.as_str())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

async fn test_one(values: &Values) -> Result<String, String> {
    let mut client = connect(&Cfg::new(values)?).await?;
    let rows = run(&mut client, "SELECT @@VERSION AS v", &[], 1)
        .await?
        .into_rows();
    let version = rows[0]["v"]
        .as_str()
        .unwrap_or("")
        .lines()
        .next()
        .unwrap_or("")
        .to_string();
    Ok(format!("Connected: {version}."))
}

const SCHEMA_SQL: &str = "SELECT c.TABLE_SCHEMA AS schema_name, c.TABLE_NAME AS table_name, \
    CASE t.TABLE_TYPE WHEN 'VIEW' THEN 'VIEW' ELSE 'TABLE' END AS table_type, \
    c.COLUMN_NAME AS column_name, c.DATA_TYPE AS data_type, c.IS_NULLABLE AS is_nullable, \
    CASE WHEN EXISTS (SELECT 1 FROM INFORMATION_SCHEMA.TABLE_CONSTRAINTS tc \
        JOIN INFORMATION_SCHEMA.KEY_COLUMN_USAGE k ON k.CONSTRAINT_NAME = tc.CONSTRAINT_NAME \
            AND k.TABLE_SCHEMA = tc.TABLE_SCHEMA AND k.TABLE_NAME = tc.TABLE_NAME \
        WHERE tc.CONSTRAINT_TYPE = 'PRIMARY KEY' AND tc.TABLE_SCHEMA = c.TABLE_SCHEMA \
            AND tc.TABLE_NAME = c.TABLE_NAME AND k.COLUMN_NAME = c.COLUMN_NAME) THEN 1 ELSE 0 END AS is_pk \
    FROM INFORMATION_SCHEMA.COLUMNS c \
    JOIN INFORMATION_SCHEMA.TABLES t ON t.TABLE_SCHEMA = c.TABLE_SCHEMA AND t.TABLE_NAME = c.TABLE_NAME \
    ORDER BY c.TABLE_SCHEMA, c.TABLE_NAME, c.ORDINAL_POSITION";

struct Cfg {
    config: Config,
}

impl Cfg {
    fn new(v: &Values) -> Result<Cfg, String> {
        let get = |k: &str| v.get(k).map(|s| s.trim()).unwrap_or("").to_string();
        let port: u16 = match get("port").as_str() {
            "" => 1433,
            p => p
                .parse()
                .map_err(|_| "The port must be a number.".to_string())?,
        };
        let mut config = Config::new();
        config.host(get("host"));
        config.port(port);
        config.database(get("database"));
        config.application_name("TenKts");
        config.authentication(if get("auth") == "windows" {
            integrated()?
        } else {
            AuthMethod::sql_server(get("user"), v.get("password").cloned().unwrap_or_default())
        });
        config.encryption(match get("encryption").as_str() {
            "required" => EncryptionLevel::Required,
            "off" => EncryptionLevel::Off,
            _ => EncryptionLevel::On,
        });
        if get("trust_certificate") == "true" {
            config.trust_cert();
        }
        Ok(Cfg { config })
    }
}

#[cfg(windows)]
fn integrated() -> Result<AuthMethod, String> {
    Ok(AuthMethod::Integrated)
}

#[cfg(not(windows))]
fn integrated() -> Result<AuthMethod, String> {
    Err("Signing in with your Windows account only works on Windows. Use a SQL login.".into())
}

fn err(e: tiberius::error::Error) -> String {
    e.to_string()
}

async fn connect(cfg: &Cfg) -> Result<Conn, String> {
    let addr = cfg.config.get_addr();
    let fail = |e: String| format!("Can't connect to {addr}: {e}");
    let tcp = tokio::time::timeout(CONNECT_TIMEOUT, TcpStream::connect(&addr))
        .await
        .map_err(|_| fail("timed out".into()))?
        .map_err(|e| fail(e.to_string()))?;
    let _ = tcp.set_nodelay(true);
    tokio::time::timeout(
        CONNECT_TIMEOUT,
        Client::connect(cfg.config.clone(), tcp.compat_write()),
    )
    .await
    .map_err(|_| fail("timed out".into()))?
    .map_err(|e| fail(err(e)))
}

fn bind<'a>(query: &mut Query<'a>, params: &[Value]) -> Result<(), String> {
    for p in params {
        match p {
            Value::Null => query.bind(Option::<&str>::None),
            Value::Bool(b) => query.bind(*b),
            Value::Number(n) => match n.as_i64() {
                Some(i) => query.bind(i),
                None => query.bind(n.as_f64().ok_or("A number parameter is out of range.")?),
            },
            Value::String(s) => query.bind(s.clone()),
            other => query.bind(other.to_string()),
        }
    }
    Ok(())
}

/// Run a statement and collect its first result set, at most `limit` rows.
/// Words that start or steer a statement other than a read. T-SQL needs no `;`
/// between statements (`SELECT 1 DROP TABLE t` is two), so a read is refused
/// if any of these appears outside strings, comments and quoted names. All are
/// reserved words, so none can be a plain column or table name.
const NOT_IN_A_READ: &[&str] = &[
    "insert",
    "update",
    "delete",
    "merge",
    "drop",
    "create",
    "alter",
    "truncate",
    "exec",
    "execute",
    "grant",
    "revoke",
    "deny",
    "backup",
    "restore",
    "dbcc",
    "shutdown",
    "kill",
    "begin",
    "commit",
    "rollback",
    "save",
    "set",
    "declare",
    "use",
    "bulk",
    "waitfor",
    "into",
    "reconfigure",
    "openrowset",
    "opendatasource",
    "openquery",
    "openxml",
    "writetext",
    "updatetext",
    "checkpoint",
    "if",
    "while",
    "goto",
    "return",
    "go",
];

/// Refuse a `query` that does more than read: a second statement after a `;`, or
/// any word of `NOT_IN_A_READ` in the code itself (strings, comments and
/// `[quoted]` or `"quoted"` names are skipped). `read_batch` then runs it in a
/// transaction that is always rolled back, so a write that got past this is undone.
fn only_reads(sql: &str) -> Result<(), String> {
    let refuse = |what: &str| {
        Err(format!(
            "`query` runs one read-only statement ({what}). To change data or structure use `execute`."
        ))
    };
    let s: Vec<char> = sql.chars().collect();
    let mut i = 0;
    // Everything up to `close`, where a doubled `close` stands for one; false if unterminated.
    let skip_quoted = |i: &mut usize, close: char| -> bool {
        *i += 1;
        while *i < s.len() {
            if s[*i] == close {
                if s.get(*i + 1) == Some(&close) {
                    *i += 2;
                    continue;
                }
                *i += 1;
                return true;
            }
            *i += 1;
        }
        false
    };
    while i < s.len() {
        let c = s[i];
        if c == '-' && s.get(i + 1) == Some(&'-') {
            while i < s.len() && s[i] != '\n' {
                i += 1;
            }
        } else if c == '/' && s.get(i + 1) == Some(&'*') {
            // Comments nest in T-SQL.
            let mut depth = 0;
            loop {
                if i + 1 >= s.len() {
                    return refuse("a comment is not closed");
                }
                if s[i] == '/' && s[i + 1] == '*' {
                    depth += 1;
                    i += 2;
                } else if s[i] == '*' && s[i + 1] == '/' {
                    depth -= 1;
                    i += 2;
                    if depth == 0 {
                        break;
                    }
                } else {
                    i += 1;
                }
            }
        } else if c == '\'' || c == '"' || c == '[' {
            let close = if c == '[' { ']' } else { c };
            if !skip_quoted(&mut i, close) {
                return refuse("a quote is not closed");
            }
        } else if c == ';' {
            if s[i + 1..].iter().any(|c| !c.is_whitespace()) {
                return refuse("no `;` between statements");
            }
            i += 1;
        } else if c.is_alphabetic() || c == '_' || c == '@' || c == '#' {
            let start = i;
            while i < s.len() && (s[i].is_alphanumeric() || matches!(s[i], '_' | '@' | '#' | '$')) {
                i += 1;
            }
            let word: String = s[start..i].iter().collect::<String>().to_lowercase();
            if NOT_IN_A_READ.contains(&word.as_str()) {
                return refuse(&format!("no {}", word.to_uppercase()));
            }
        } else {
            i += 1;
        }
    }
    Ok(())
}

/// A read, in a transaction that is always rolled back: whatever it might change
/// is undone by the server (and if the connection drops first, the server rolls
/// the open transaction back itself).
/// Where each column of a statement's first result comes from, as
/// `schema.table.column`, as SQL Server describes it without running it
/// (`sys.dm_exec_describe_first_result_set` with browse information). `None`
/// for an expression; `None` altogether when it can't be described.
async fn origins(
    client: &mut Conn,
    sql_text: &str,
    params: &[Value],
) -> Option<Vec<Option<String>>> {
    let declared: Vec<String> = params
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let ty = match p {
                Value::Bool(_) => "bit",
                Value::Number(n) if n.is_i64() => "bigint",
                Value::Number(_) => "float",
                _ => "nvarchar(max)",
            };
            format!("@P{} {ty}", i + 1)
        })
        .collect();
    let mut query = Query::new(
        "SELECT source_schema, source_table, source_column \
         FROM sys.dm_exec_describe_first_result_set(@P1, @P2, 1) \
         WHERE is_hidden = 0 ORDER BY column_ordinal",
    );
    query.bind(sql_text.to_string());
    query.bind((!declared.is_empty()).then(|| declared.join(", ")));
    let rows = query
        .query(client)
        .await
        .ok()?
        .into_first_result()
        .await
        .ok()?;
    Some(
        rows.iter()
            .map(|r| {
                let part = |i: usize| r.get::<&str, _>(i).map(str::to_string);
                Some(format!("{}.{}.{}", part(0)?, part(1)?, part(2)?))
            })
            .collect(),
    )
}

fn read_batch(sql: &str) -> String {
    // The `;`s matter: a WITH must follow a statement that ended with one.
    format!(
        "SET XACT_ABORT ON;\nBEGIN TRANSACTION;\n{}\n;IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION;",
        sql.trim().trim_end_matches(';')
    )
}

async fn run(
    client: &mut Conn,
    sql_text: &str,
    params: &[Value],
    limit: usize,
) -> Result<sql::Rows, String> {
    let mut query = Query::new(sql_text);
    bind(&mut query, params)?;
    let mut stream = query.query(client).await.map_err(err)?;
    let mut out = sql::Rows::new(limit);
    while let Some(item) = stream.try_next().await.map_err(err)? {
        match item {
            QueryItem::Metadata(meta) => {
                if meta.result_index() > 0 {
                    break; // only the first result set
                }
                out.columns = meta
                    .columns()
                    .iter()
                    .map(|c| c.name().to_string())
                    .collect();
            }
            QueryItem::Row(row) => {
                if out.columns.is_empty() {
                    out.columns = row.columns().iter().map(|c| c.name().to_string()).collect();
                }
                let values = row.into_iter().map(cell).collect();
                if !out.push(values) {
                    break;
                }
            }
        }
    }
    Ok(out)
}

fn number(f: f64) -> Value {
    serde_json::Number::from_f64(f).map_or(Value::Null, Value::Number)
}

/// A column value as JSON. Dates and times become ISO-8601 strings.
fn cell(data: ColumnData<'static>) -> Value {
    use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
    let text = |v: Option<String>| v.map_or(Value::Null, Value::String);
    match &data {
        ColumnData::U8(v) => json!(v),
        ColumnData::I16(v) => json!(v),
        ColumnData::I32(v) => json!(v),
        ColumnData::I64(v) => json!(v),
        ColumnData::F32(v) => v.map_or(Value::Null, |f| number(f as f64)),
        ColumnData::F64(v) => v.map_or(Value::Null, number),
        ColumnData::Bit(v) => json!(v),
        ColumnData::String(v) => json!(v.as_deref()),
        ColumnData::Guid(v) => text(v.map(|g| g.to_string().to_uppercase())),
        ColumnData::Binary(v) => text(
            v.as_deref()
                .map(|b| base64::engine::general_purpose::STANDARD.encode(b)),
        ),
        ColumnData::Numeric(v) => v.map_or(Value::Null, |n| {
            let shown = n.to_string();
            match shown.parse::<f64>() {
                // Keep exact digits as a string when a double would lose them.
                Ok(f) if shown.trim_start_matches('-').replace('.', "").len() <= 15 => number(f),
                _ => Value::String(shown),
            }
        }),
        ColumnData::Xml(v) => text(v.as_ref().map(|x| x.to_string())),
        ColumnData::DateTime(_) | ColumnData::SmallDateTime(_) | ColumnData::DateTime2(_) => text(
            NaiveDateTime::from_sql(&data)
                .ok()
                .flatten()
                .map(|d| d.format("%Y-%m-%dT%H:%M:%S%.f").to_string()),
        ),
        ColumnData::Date(_) => text(
            NaiveDate::from_sql(&data)
                .ok()
                .flatten()
                .map(|d| d.to_string()),
        ),
        ColumnData::Time(_) => text(
            NaiveTime::from_sql(&data)
                .ok()
                .flatten()
                .map(|t| t.format("%H:%M:%S%.f").to_string()),
        ),
        ColumnData::DateTimeOffset(_) => text(
            DateTime::<Utc>::from_sql(&data)
                .ok()
                .flatten()
                .map(|d| d.format("%Y-%m-%dT%H:%M:%S%.fZ").to_string()),
        ),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_pass() {
        for ok in [
            "SELECT * FROM dbo.Orders WHERE id = @P1",
            "WITH x AS (SELECT 1 AS a) SELECT a FROM x;",
            "SELECT name FROM t ORDER BY name OFFSET 10 ROWS FETCH NEXT 10 ROWS ONLY",
            "SELECT 'drop table t; delete' AS note, [update] FROM [set] -- delete\n",
            "SELECT \"insert\" FROM t /* drop /* nested */ table */",
            "VALUES (1), (2)",
        ] {
            assert!(only_reads(ok).is_ok(), "{ok}");
        }
    }

    #[test]
    fn a_second_statement_or_a_write_is_refused() {
        for no in [
            "SELECT 1 DROP TABLE t",
            "WITH x AS (SELECT 1 a) DELETE FROM dbo.Orders",
            "SELECT 1; SELECT 2",
            "SELECT * INTO copy FROM t",
            "SELECT 1 COMMIT",
            "SELECT 1 EXEC xp_cmdshell 'dir'",
            "SELECT * FROM OPENROWSET('SQLNCLI', 'x', 'y')",
            "SELECT 'unterminated",
            "SELECT 1 /* open",
            "SELECT [x FROM t",
        ] {
            assert!(only_reads(no).is_err(), "{no}");
        }
    }

    fn main_values() -> Values {
        [
            ("host", "db1"),
            ("database", "Orders"),
            ("user", "reader"),
            ("password", "pw1"),
        ]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
    }

    #[test]
    fn connections_are_picked_by_name_with_their_own_sign_in() {
        let mut v = main_values();
        assert_eq!(connections(&v).unwrap().len(), 1);
        assert_eq!(pick(&v, &Value::Null).unwrap().name, "Orders");
        assert!(SqlServer.prompt_note(&v).is_none());

        v.insert(
            CONNECTIONS.into(),
            r#"[{"id": "s1", "name": "Sales", "host": "db2", "port": 1444, "database": "Sales", "user": "seller", "trust_certificate": true},
                {"host": "db3", "database": "Hr", "auth": "windows"}]"#
                .into(),
        );
        v.insert(PASSWORDS.into(), r#"{"s1": "pw2"}"#.into());
        let all = connections(&v).unwrap();
        let names: Vec<&str> = all.iter().map(|c| c.name.as_str()).collect();
        assert_eq!(names, ["Orders", "Sales", "Hr"]);
        assert!(SqlServer.validate(&v).is_ok());

        let sales = pick(&v, &json!("sales")).unwrap();
        assert_eq!(sales.values["host"], "db2");
        assert_eq!(sales.values["port"], "1444");
        assert_eq!(sales.values["user"], "seller");
        assert_eq!(sales.values["password"], "pw2");
        assert_eq!(sales.values["trust_certificate"], "true");
        assert!(Cfg::new(&sales.values).is_ok());
        assert_eq!(pick(&v, &json!("")).unwrap().values["password"], "pw1");
        assert!(pick(&v, &json!("nope"))
            .err()
            .unwrap()
            .contains("Orders, Sales, Hr"));

        let note = SqlServer.prompt_note(&v).unwrap();
        assert!(note.contains("\"Sales\" (database Sales)") && !note.contains("pw"));
        let asked = SqlServer.describe(
            "sqlserver_query",
            &json!({"sql": "SELECT 1", "connection": "Sales"}),
        );
        assert!(asked.contains("SQL Server (Sales)"), "{asked}");
    }

    #[test]
    fn each_connection_has_its_own_privacy() {
        use crate::privacy::{any_part_on, connection_notes, mask::Mode, policy, wants_origins};
        let mut v = main_values();
        v.insert("privacy".into(), "off".into());
        v.insert(
            CONNECTIONS.into(),
            r#"[{"id": "s1", "name": "Sales", "host": "db2", "database": "Sales", "user": "u", "privacy": "pseudonymize", "privacy_protect": "notes"},
                {"id": "h1", "name": "HR", "host": "db3", "database": "Hr", "user": "u", "privacy": "private"}]"#
                .into(),
        );
        let parts = SqlServer.parts(&v);
        assert_eq!(parts.len(), 3);
        assert!(any_part_on(&parts));
        // A call uses the privacy of the connection it names; none is the main one.
        let of = |args: Value| policy(&SqlServer.part_values(&v, &args));
        assert_eq!(of(json!({})).mode, Mode::Off);
        assert_eq!(of(json!({"connection": "sales"})).mode, Mode::Pseudonymize);
        assert_eq!(of(json!({"connection": "sales"})).protect, ["notes"]);
        assert_eq!(of(json!({"connection": "HR"})).mode, Mode::Private);
        assert!(!wants_origins(&SqlServer.part_values(&v, &json!({}))));
        assert!(wants_origins(
            &SqlServer.part_values(&v, &json!({"connection": "HR"}))
        ));

        let notes = connection_notes(&parts);
        assert_eq!(notes.len(), 3, "{notes:?}");
        assert!(notes[0].starts_with("For the connections \"Sales\": Privacy is on (pseudonymize)"));
        assert!(notes[1].starts_with("For the connections \"HR\": Privacy is on (private)"));
        assert!(notes[2].contains("off for the connections \"Orders\""));
        // All off: nothing to say, and privacy is not on.
        let mut off = main_values();
        off.insert(
            CONNECTIONS.into(),
            r#"[{"host": "x", "database": "y", "user": "u"}]"#.into(),
        );
        assert!(connection_notes(&SqlServer.parts(&off)).is_empty());
        assert!(!any_part_on(&SqlServer.parts(&off)));
    }

    #[test]
    fn bad_connections_are_refused() {
        let with = |list: &str| {
            let mut v = main_values();
            v.insert(CONNECTIONS.into(), list.into());
            SqlServer.validate(&v)
        };
        assert!(with("not json").is_err());
        assert!(with(r#"[{"host": "x"}]"#).unwrap_err().contains("database"));
        assert!(with(r#"[{"host": "x", "database": "y"}]"#)
            .unwrap_err()
            .contains("user"));
        assert!(
            with(r#"[{"host": "x", "database": "orders", "user": "u"}]"#)
                .unwrap_err()
                .contains("Two connections")
        );
        assert!(with(r#"[{"host": "x", "database": "y", "user": "u", "port": "abc"}]"#).is_err());
        assert!(with(r#"[{"host": "x", "database": "y", "user": "u"}]"#).is_ok());
        let mut v = main_values();
        v.remove("user");
        assert_eq!(
            SqlServer.validate(&v).unwrap_err(),
            "Fill in the user, or sign in with windows."
        );
    }

    #[test]
    fn passwords_of_other_connections_merge() {
        let m = |stored: Option<&str>, input: &str| {
            let out = SqlServer
                .merge_secret(PASSWORDS, stored, false, input)
                .unwrap();
            serde_json::from_str::<Value>(&out).unwrap()
        };
        assert_eq!(m(None, r#"{"a": "1"}"#), json!({"a": "1"}));
        let stored = r#"{"a": "1", "b": "2"}"#;
        assert_eq!(
            m(Some(stored), r#"{"b": "3", "c": "4"}"#),
            json!({"a": "1", "b": "3", "c": "4"})
        );
        assert_eq!(
            m(Some(stored), r#"{"a": null, "b": ""}"#),
            json!({"b": "2"})
        );
        assert!(SqlServer
            .merge_secret(PASSWORDS, None, false, "hunter2")
            .is_err());

        // A connection that becomes the main one takes its password along.
        let mut v = main_values();
        v.insert(
            PASSWORDS.into(),
            SqlServer
                .merge_secret(
                    PASSWORDS,
                    Some(stored),
                    false,
                    r#"{"b": {"to_main": true}}"#,
                )
                .unwrap(),
        );
        assert_eq!(SqlServer.settle(&mut v), ["password", PASSWORDS]);
        assert_eq!(v["password"], "2");
        assert_eq!(
            serde_json::from_str::<Value>(&v[PASSWORDS]).unwrap(),
            json!({"a": "1"})
        );
        assert!(SqlServer.settle(&mut v).is_empty());
        // One without a stored password leaves the main one without the old password.
        v.insert(
            PASSWORDS.into(),
            SqlServer
                .merge_secret(
                    PASSWORDS,
                    Some(stored),
                    false,
                    r#"{"zz": {"to_main": true}}"#,
                )
                .unwrap(),
        );
        SqlServer.settle(&mut v);
        assert_eq!(v["password"], "");
        assert_eq!(
            SqlServer
                .merge_secret("password", None, false, "hunter2")
                .unwrap(),
            "hunter2"
        );

        // Sealed on another computer: a change is refused, as it would lose every password in
        // it, unless the form asks to start again; the main password is a value of its own.
        let err = SqlServer
            .merge_secret(PASSWORDS, None, true, r#"{"a": "new"}"#)
            .unwrap_err();
        assert!(
            err.contains("another computer") && err.contains("/security"),
            "{err}"
        );
        let reset = SqlServer
            .merge_secret(PASSWORDS, None, true, r#"{"__reset": true, "a": "new"}"#)
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&reset).unwrap(),
            json!({"a": "new"})
        );
        // A reset also drops what is stored where it can be read.
        let reset = SqlServer
            .merge_secret(
                PASSWORDS,
                Some(stored),
                false,
                r#"{"__reset": true, "c": "3"}"#,
            )
            .unwrap();
        assert_eq!(
            serde_json::from_str::<Value>(&reset).unwrap(),
            json!({"c": "3"})
        );
        assert_eq!(
            SqlServer
                .merge_secret("password", None, true, "hunter2")
                .unwrap(),
            "hunter2"
        );
    }

    #[test]
    fn a_read_runs_in_a_transaction_that_is_rolled_back() {
        let batch = read_batch("WITH x AS (SELECT 1 a) SELECT a FROM x;");
        assert!(batch.starts_with("SET XACT_ABORT ON;\nBEGIN TRANSACTION;\nWITH x"));
        assert!(batch.ends_with(";IF @@TRANCOUNT > 0 ROLLBACK TRANSACTION;"));
    }
}
