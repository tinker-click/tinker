//! PostgreSQL over the network (TLS with rustls). One short-lived connection
//! per tool call.
//!
//! Queries run as `SELECT row_to_json(t)::text FROM (<sql>) t LIMIT n`, so
//! every column type (numeric, dates, uuid, arrays, json…) comes back in its
//! JSON form without per-type decoding. Parameters are encoded for the types
//! Postgres infers for the placeholders; for anything else the error says to
//! cast in SQL (`$1::text::interval`).

use super::{email::AcceptAny, sql, Connector, Field, Kind, Tool, Values};
use bytes::BytesMut;
use futures_util::future::BoxFuture;
use rustls::{ClientConfig, RootCertStore};
use serde_json::{json, Value};
use std::{error::Error, sync::Arc, time::Duration};
use tokio_postgres::{
    config::SslMode,
    types::{to_sql_checked, IsNull, ToSql, Type},
    Client, Config,
};
use tokio_postgres_rustls::MakeRustlsConnect;

pub struct Postgres;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(15);
const SSL: &[&str] = &["prefer", "require", "disable"];

impl Connector for Postgres {
    fn id(&self) -> &'static str {
        "postgres"
    }

    fn name(&self) -> &'static str {
        "PostgreSQL"
    }

    fn description(&self) -> &'static str {
        "Read and change a PostgreSQL database on this computer or on a server."
    }

    fn guide(&self) -> &'static str {
        "a PostgreSQL database. Call postgres_schema first to learn the tables, then postgres_query (reads) and postgres_execute (INSERT/UPDATE/DELETE/DDL, one statement per call), always with `params` placeholders ($1, $2…) for values; cast when the type is ambiguous ($1::int). Build apps so the widget calls tinker.connector(\"postgres\", \"query\", {sql, params}) itself and keeps the data live; show values with textContent, never innerHTML."
    }

    fn fields(&self) -> Vec<Field> {
        vec![
            Field::new("host", "Server", Kind::Text).required().placeholder("localhost"),
            Field::new("port", "Port", Kind::Number).default("5432"),
            Field::new("database", "Database", Kind::Text).required(),
            Field::new("user", "User", Kind::Text)
                .required()
                .help("For apps that only read, use a user that has read-only rights."),
            Field::new("password", "Password", Kind::Password),
            Field::new("ssl", "Encryption (TLS)", Kind::Select)
                .options(SSL)
                .default("prefer")
                .help("prefer: encrypt when the server supports it. require: refuse unencrypted. disable: never."),
            Field::new("allow_invalid_certs", "Accept untrusted certificates", Kind::Bool)
                .default("false")
                .help("Only for servers with a self-signed certificate that you trust."),
        ]
        .into_iter()
        .chain(crate::privacy::fields())
        .collect()
    }

    fn tools(&self) -> Vec<Tool> {
        sql::tools(
            ["postgres_schema", "postgres_query", "postgres_execute"],
            "Run ONE read-only statement (SELECT, WITH, VALUES, TABLE) and get the rows as objects keyed by column name. Use $1, $2… placeholders with `params`. numeric, dates and uuid come back as strings or numbers in their JSON form; json/jsonb as JSON; bytea as \\x hex strings. The session is read-only.",
            "Run ONE statement that changes data or structure (INSERT, UPDATE, DELETE, CREATE TABLE, …). Returns rows_affected (a statement with RETURNING returns its rows). Use $1, $2… placeholders with `params`. Never delete or drop anything the user did not ask for.",
            json!({}),
        )
    }

    fn test<'a>(&'a self, values: &'a Values) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async move {
            let client = connect(&Cfg::new(values)?, true).await?;
            let row = client
                .query_one("SELECT version()", &[])
                .await
                .map_err(pg_err)?;
            Ok(format!("Connected: {}.", row.get::<_, String>(0)))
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
            match tool {
                "postgres_schema" => {
                    let client = connect(&cfg, true).await?;
                    let rows = fetch(&client, SCHEMA_SQL, &[], 50_000, false).await?;
                    Ok(sql::tables_from_rows(&rows.into_rows()))
                }
                "postgres_query" => {
                    let req = sql::request(args)?;
                    sql::check_read_only(&req.sql, &["select", "with", "values", "table"])?;
                    let client = connect(&cfg, true).await?;
                    let origins = crate::privacy::wants_origins(values);
                    Ok(fetch(&client, &req.sql, &req.params, req.limit, origins)
                        .await?
                        .into_json())
                }
                "postgres_execute" => {
                    let mut req = sql::request(args)?;
                    req.origins = crate::privacy::wants_origins(values);
                    let client = connect(&cfg, false).await?;
                    execute(&client, &req).await
                }
                other => Err(format!("Unknown PostgreSQL tool `{other}`.")),
            }
        })
    }

    fn describe(&self, tool: &str, args: &Value) -> String {
        sql::describe("PostgreSQL", tool, args)
    }
}

const SCHEMA_SQL: &str = "SELECT c.table_schema::text AS schema_name, c.table_name::text AS table_name, \
    CASE t.table_type WHEN 'VIEW' THEN 'VIEW' ELSE 'TABLE' END AS table_type, \
    c.column_name::text AS column_name, c.data_type::text AS data_type, c.is_nullable::text AS is_nullable, \
    EXISTS (SELECT 1 FROM information_schema.table_constraints tc \
        JOIN information_schema.key_column_usage k ON k.constraint_name = tc.constraint_name \
            AND k.table_schema = tc.table_schema AND k.table_name = tc.table_name \
        WHERE tc.constraint_type = 'PRIMARY KEY' AND tc.table_schema = c.table_schema \
            AND tc.table_name = c.table_name AND k.column_name = c.column_name) AS is_pk \
    FROM information_schema.columns c \
    JOIN information_schema.tables t ON t.table_schema = c.table_schema AND t.table_name = c.table_name \
    WHERE c.table_schema NOT IN ('pg_catalog', 'information_schema') \
    ORDER BY c.table_schema, c.table_name, c.ordinal_position";

struct Cfg {
    host: String,
    port: u16,
    database: String,
    user: String,
    password: String,
    ssl: SslMode,
    insecure_certs: bool,
}

impl Cfg {
    fn new(v: &Values) -> Result<Cfg, String> {
        let get = |k: &str| v.get(k).map(|s| s.trim()).unwrap_or("").to_string();
        let port = match get("port").as_str() {
            "" => 5432,
            p => p
                .parse()
                .map_err(|_| "The port must be a number.".to_string())?,
        };
        Ok(Cfg {
            host: get("host"),
            port,
            database: get("database"),
            user: get("user"),
            password: v.get("password").cloned().unwrap_or_default(),
            ssl: match get("ssl").as_str() {
                "require" => SslMode::Require,
                "disable" => SslMode::Disable,
                _ => SslMode::Prefer,
            },
            insecure_certs: get("allow_invalid_certs") == "true",
        })
    }

    fn tls(&self) -> Result<MakeRustlsConnect, String> {
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let builder = ClientConfig::builder_with_provider(provider.clone())
            .with_safe_default_protocol_versions()
            .map_err(|e| e.to_string())?;
        let config = if self.insecure_certs {
            builder
                .dangerous()
                .with_custom_certificate_verifier(Arc::new(AcceptAny(provider)))
                .with_no_client_auth()
        } else {
            let roots = RootCertStore {
                roots: webpki_roots::TLS_SERVER_ROOTS.to_vec(),
            };
            builder.with_root_certificates(roots).with_no_client_auth()
        };
        Ok(MakeRustlsConnect::new(config))
    }
}

fn pg_err(e: tokio_postgres::Error) -> String {
    match e.as_db_error() {
        Some(db) => match db.detail() {
            Some(detail) => format!("{} ({detail})", db.message()),
            None => db.message().to_string(),
        },
        None => match e.source() {
            Some(cause) => format!("{e}: {cause}"),
            None => e.to_string(),
        },
    }
}

async fn connect(cfg: &Cfg, read_only: bool) -> Result<Client, String> {
    let mut config = Config::new();
    config
        .host(&cfg.host)
        .port(cfg.port)
        .dbname(&cfg.database)
        .user(&cfg.user)
        .password(&cfg.password)
        .ssl_mode(cfg.ssl)
        .connect_timeout(CONNECT_TIMEOUT)
        .application_name("TenKts");
    let (client, connection) = config
        .connect(cfg.tls()?)
        .await
        .map_err(|e| format!("Can't connect to {}:{}: {}", cfg.host, cfg.port, pg_err(e)))?;
    tokio::spawn(async move {
        let _ = connection.await;
    });
    let mode = if read_only { "on" } else { "off" };
    client
        .batch_execute(&format!(
            "SET standard_conforming_strings = on; SET statement_timeout = 30000; SET default_transaction_read_only = {mode}"
        ))
        .await
        .map_err(pg_err)?;
    Ok(client)
}

fn refs(args: &[Arg]) -> Vec<&(dyn ToSql + Sync)> {
    args.iter().map(|a| a as &(dyn ToSql + Sync)).collect()
}

/// Run a read: rows come back as objects, at most `limit`.
async fn fetch(
    client: &Client,
    sql_text: &str,
    params: &[Value],
    limit: usize,
    with_origins: bool,
) -> Result<sql::Rows, String> {
    let described = client.prepare(sql_text).await.map_err(pg_err)?;
    let columns: Vec<String> = described
        .columns()
        .iter()
        .map(|c| c.name().to_string())
        .collect();
    let origins = if with_origins {
        Some(origins(client, described.columns()).await)
    } else {
        None
    };
    let wrapped = format!(
        "SELECT row_to_json(t)::text FROM ({sql_text}) AS t LIMIT {}",
        limit + 1
    );
    let stmt = client.prepare(&wrapped).await.map_err(pg_err)?;
    let args: Vec<Arg> = params.iter().cloned().map(Arg).collect();
    if stmt.params().len() != args.len() {
        return Err(format!(
            "The statement has {} placeholders but {} values were given.",
            stmt.params().len(),
            args.len()
        ));
    }
    let rows = client.query(&stmt, &refs(&args)).await.map_err(pg_err)?;
    let mut out = sql::Rows::new(limit);
    out.columns = columns;
    out.origins = origins;
    for row in rows {
        let text: String = row.get(0);
        let object: serde_json::Map<String, Value> =
            serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let values = out
            .columns
            .iter()
            .map(|c| object.get(c).cloned().unwrap_or(Value::Null))
            .collect();
        if !out.push(values) {
            break;
        }
    }
    Ok(out)
}

async fn execute(client: &Client, req: &sql::Request) -> Result<Value, String> {
    let args: Vec<Arg> = req.params.iter().cloned().map(Arg).collect();
    let stmt = client.prepare(&req.sql).await.map_err(pg_err)?;
    if stmt.params().len() != args.len() {
        return Err(format!(
            "The statement has {} placeholders but {} values were given.",
            stmt.params().len(),
            args.len()
        ));
    }
    if stmt.columns().is_empty() {
        let n = client.execute(&stmt, &refs(&args)).await.map_err(pg_err)?;
        return Ok(json!({ "rows_affected": n }));
    }
    // RETURNING: a data-modifying CTE gives the rows as JSON.
    let columns: Vec<String> = stmt
        .columns()
        .iter()
        .map(|c| c.name().to_string())
        .collect();
    let origins = if req.origins {
        Some(origins(client, stmt.columns()).await)
    } else {
        None
    };
    let wrapped = format!("WITH r AS ({}) SELECT row_to_json(r)::text FROM r", req.sql);
    let stmt = client.prepare(&wrapped).await.map_err(pg_err)?;
    let rows = client.query(&stmt, &refs(&args)).await.map_err(pg_err)?;
    let mut out = sql::Rows::new(req.limit);
    out.columns = columns;
    out.origins = origins;
    let total = rows.len();
    for row in rows {
        let text: String = row.get(0);
        let object: serde_json::Map<String, Value> =
            serde_json::from_str(&text).map_err(|e| e.to_string())?;
        let values = out
            .columns
            .iter()
            .map(|c| object.get(c).cloned().unwrap_or(Value::Null))
            .collect();
        if !out.push(values) {
            break;
        }
    }
    let mut json = out.into_json();
    json["rows_affected"] = json!(total);
    Ok(json)
}

/// Where each column of a statement's result comes from, as
/// `schema.table.column`: Postgres names each column's table and position,
/// and the catalog gives their names. `None` for an expression, and for
/// every column when the catalog can't be read.
async fn origins(client: &Client, columns: &[tokio_postgres::Column]) -> Vec<Option<String>> {
    let mut tables: Vec<u32> = columns.iter().filter_map(|c| c.table_oid()).collect();
    tables.sort_unstable();
    tables.dedup();
    let mut names = std::collections::HashMap::new();
    if !tables.is_empty() {
        let found = client
            .query(
                "SELECT a.attrelid, a.attnum, n.nspname::text, c.relname::text, a.attname::text \
                 FROM pg_catalog.pg_attribute a \
                 JOIN pg_catalog.pg_class c ON c.oid = a.attrelid \
                 JOIN pg_catalog.pg_namespace n ON n.oid = c.relnamespace \
                 WHERE a.attrelid = ANY($1) AND a.attnum > 0",
                &[&tables],
            )
            .await;
        for row in found.into_iter().flatten() {
            let key: (u32, i16) = (row.get(0), row.get(1));
            let name = format!(
                "{}.{}.{}",
                row.get::<_, String>(2),
                row.get::<_, String>(3),
                row.get::<_, String>(4)
            );
            names.insert(key, name);
        }
    }
    columns
        .iter()
        .map(|c| names.get(&(c.table_oid()?, c.column_id()?)).cloned())
        .collect()
}

// ------------------------------------------------------------------ parameters

/// One statement parameter, encoded for whatever type Postgres inferred.
#[derive(Debug)]
struct Arg(Value);

type BoxErr = Box<dyn Error + Sync + Send>;

impl Arg {
    fn text(&self) -> String {
        match &self.0 {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        }
    }

    fn int(&self) -> Result<i64, BoxErr> {
        match &self.0 {
            Value::Number(n) => n
                .as_i64()
                .or_else(|| n.as_f64().filter(|f| f.fract() == 0.0).map(|f| f as i64)),
            Value::String(s) => s.trim().parse().ok(),
            Value::Bool(b) => Some(*b as i64),
            _ => None,
        }
        .ok_or_else(|| format!("`{}` is not a whole number.", self.text()).into())
    }

    fn float(&self) -> Result<f64, BoxErr> {
        match &self.0 {
            Value::Number(n) => n.as_f64(),
            Value::String(s) => s.trim().parse().ok(),
            _ => None,
        }
        .ok_or_else(|| format!("`{}` is not a number.", self.text()).into())
    }
}

impl ToSql for Arg {
    fn to_sql(&self, ty: &Type, out: &mut BytesMut) -> Result<IsNull, BoxErr> {
        use chrono::{NaiveDate, NaiveDateTime, NaiveTime, Timelike};
        if self.0.is_null() {
            return Ok(IsNull::Yes);
        }
        let epoch = NaiveDate::from_ymd_opt(2000, 1, 1).unwrap();
        match *ty {
            Type::BOOL => match &self.0 {
                Value::Bool(b) => b.to_sql(ty, out),
                Value::String(s) if matches!(s.as_str(), "true" | "t" | "1") => true.to_sql(ty, out),
                Value::String(s) if matches!(s.as_str(), "false" | "f" | "0") => false.to_sql(ty, out),
                Value::Number(n) if n.as_i64().is_some_and(|i| i == 0 || i == 1) => (n.as_i64() == Some(1)).to_sql(ty, out),
                _ => Err(format!("`{}` is not true or false.", self.text()).into()),
            },
            Type::INT2 => i16::try_from(self.int()?)?.to_sql(ty, out),
            Type::INT4 => i32::try_from(self.int()?)?.to_sql(ty, out),
            Type::INT8 => self.int()?.to_sql(ty, out),
            Type::FLOAT4 => (self.float()? as f32).to_sql(ty, out),
            Type::FLOAT8 => self.float()?.to_sql(ty, out),
            Type::TEXT | Type::VARCHAR | Type::BPCHAR | Type::NAME | Type::UNKNOWN => self.text().to_sql(ty, out),
            Type::JSON | Type::JSONB => {
                if *ty == Type::JSONB {
                    out.extend_from_slice(&[1]);
                }
                let text = match &self.0 {
                    Value::String(s) if serde_json::from_str::<Value>(s).is_ok() => s.clone(),
                    other => other.to_string(),
                };
                out.extend_from_slice(text.as_bytes());
                Ok(IsNull::No)
            }
            Type::NUMERIC => {
                encode_numeric(&self.text(), out)?;
                Ok(IsNull::No)
            }
            Type::UUID => {
                let id = uuid::Uuid::parse_str(self.text().trim())?;
                out.extend_from_slice(id.as_bytes());
                Ok(IsNull::No)
            }
            Type::DATE => {
                let text = self.text();
                let date = NaiveDate::parse_from_str(text.trim().get(..10).unwrap_or(""), "%Y-%m-%d")
                    .map_err(|_| format!("`{text}` is not a date (YYYY-MM-DD)."))?;
                i32::try_from((date - epoch).num_days())?.to_sql(ty, out)
            }
            Type::TIME => {
                let text = self.text();
                let time = NaiveTime::parse_from_str(text.trim(), "%H:%M:%S%.f")
                    .or_else(|_| NaiveTime::parse_from_str(text.trim(), "%H:%M"))
                    .map_err(|_| format!("`{text}` is not a time (HH:MM:SS)."))?;
                (time.num_seconds_from_midnight() as i64 * 1_000_000 + (time.nanosecond() / 1000) as i64).to_sql(ty, out)
            }
            Type::TIMESTAMP | Type::TIMESTAMPTZ => {
                let text = self.text();
                let t = text.trim();
                let stamp: NaiveDateTime = chrono::DateTime::parse_from_rfc3339(t)
                    .map(|d| d.naive_utc())
                    .or_else(|_| NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M:%S%.f"))
                    .or_else(|_| NaiveDateTime::parse_from_str(t, "%Y-%m-%d %H:%M:%S%.f"))
                    .or_else(|_| NaiveDateTime::parse_from_str(t, "%Y-%m-%dT%H:%M"))
                    .or_else(|_| NaiveDate::parse_from_str(t, "%Y-%m-%d").map(|d| d.and_hms_opt(0, 0, 0).unwrap()))
                    .map_err(|_| format!("`{text}` is not a date and time (YYYY-MM-DD HH:MM:SS)."))?;
                let micros = (stamp - epoch.and_hms_opt(0, 0, 0).unwrap()).num_microseconds().ok_or("The date is out of range.")?;
                micros.to_sql(ty, out)
            }
            _ => Err(format!(
                "The placeholder has type {ty}, which can't be filled directly. Pass it as text and cast in SQL, for example $1::text::{ty}."
            )
            .into()),
        }
    }

    fn accepts(_: &Type) -> bool {
        true
    }

    to_sql_checked!();
}

/// Postgres' binary NUMERIC from a decimal string such as "-12.340".
fn encode_numeric(text: &str, out: &mut BytesMut) -> Result<(), BoxErr> {
    let bad = || format!("`{text}` is not a number.");
    let t = text.trim();
    let (negative, t) = match t.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, t.strip_prefix('+').unwrap_or(t)),
    };
    if t.contains(['e', 'E']) {
        let f: f64 = t.parse().map_err(|_| bad())?;
        return encode_numeric(&format!("{}{f:.12}", if negative { "-" } else { "" }), out);
    }
    let (int_part, frac_part) = t.split_once('.').unwrap_or((t, ""));
    let digits_ok = |s: &str| s.bytes().all(|b| b.is_ascii_digit());
    if (int_part.is_empty() && frac_part.is_empty())
        || !digits_ok(int_part)
        || !digits_ok(frac_part)
    {
        return Err(bad().into());
    }
    let dscale = frac_part.len();
    // Groups of four decimal digits, aligned on the decimal point.
    let int_padded = format!("{}{int_part}", "0".repeat((4 - int_part.len() % 4) % 4));
    let frac_padded = format!("{frac_part}{}", "0".repeat((4 - frac_part.len() % 4) % 4));
    let mut groups: Vec<i16> = Vec::new();
    for chunk in int_padded
        .as_bytes()
        .chunks(4)
        .chain(frac_padded.as_bytes().chunks(4))
    {
        groups.push(std::str::from_utf8(chunk)?.parse()?);
    }
    let mut weight = (int_padded.len() / 4) as i16 - 1;
    while groups.first() == Some(&0) {
        groups.remove(0);
        weight -= 1;
    }
    while groups.last() == Some(&0) {
        groups.pop();
    }
    if groups.is_empty() {
        weight = 0;
    }
    let sign: u16 = if negative && !groups.is_empty() {
        0x4000
    } else {
        0
    };
    out.extend_from_slice(&(groups.len() as i16).to_be_bytes());
    out.extend_from_slice(&weight.to_be_bytes());
    out.extend_from_slice(&sign.to_be_bytes());
    out.extend_from_slice(&(dscale as i16).to_be_bytes());
    for g in groups {
        out.extend_from_slice(&g.to_be_bytes());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn numeric(s: &str) -> Vec<i16> {
        let mut out = BytesMut::new();
        encode_numeric(s, &mut out).unwrap();
        out.chunks(2)
            .map(|c| i16::from_be_bytes([c[0], c[1]]))
            .collect()
    }

    #[test]
    fn encodes_numeric_like_postgres() {
        // ndigits, weight, sign, dscale, digits…
        assert_eq!(numeric("0"), vec![0, 0, 0, 0]);
        assert_eq!(numeric("12.34"), vec![2, 0, 0, 2, 12, 3400]);
        assert_eq!(numeric("123456789"), vec![3, 2, 0, 0, 1, 2345, 6789]);
        assert_eq!(numeric("-0.5"), vec![1, -1, 0x4000, 1, 5000]);
        assert_eq!(numeric("0.0001"), vec![1, -1, 0, 4, 1]);
        assert_eq!(numeric("10000"), vec![1, 1, 0, 0, 1]);
        assert!(encode_numeric("abc", &mut BytesMut::new()).is_err());
        assert!(encode_numeric("1.2.3", &mut BytesMut::new()).is_err());
    }

    #[test]
    fn encodes_common_parameter_types() {
        let enc = |v: Value, ty: Type| {
            let mut out = BytesMut::new();
            Arg(v).to_sql(&ty, &mut out).map(|n| (n, out.to_vec()))
        };
        assert_eq!(enc(json!(7), Type::INT4).unwrap().1, 7i32.to_be_bytes());
        assert_eq!(enc(json!("7"), Type::INT8).unwrap().1, 7i64.to_be_bytes());
        assert!(enc(json!("x"), Type::INT4).is_err());
        assert!(matches!(
            enc(Value::Null, Type::TEXT).unwrap().0,
            IsNull::Yes
        ));
        assert_eq!(
            enc(json!("2000-01-02"), Type::DATE).unwrap().1,
            1i32.to_be_bytes()
        );
        assert_eq!(
            enc(json!("2000-01-01 00:00:01"), Type::TIMESTAMP)
                .unwrap()
                .1,
            1_000_000i64.to_be_bytes()
        );
        assert!(enc(json!("x"), Type::INTERVAL)
            .err()
            .unwrap()
            .to_string()
            .contains("cast"));
    }
}
