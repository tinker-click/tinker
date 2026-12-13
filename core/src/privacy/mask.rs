//! What the model gets back from a database tool when privacy is on. The
//! apps on screen are not affected: their own `tinker.connector` calls never
//! come through here.

use super::classify::{self, Category, Treatment};
use super::tokens::Tokens;
use crate::connectors::sql::has_word;
use serde_json::{json, Map, Value};
use std::collections::HashSet;

/// The smallest group an aggregate may show in private mode.
pub const MIN_GROUP: i64 = 5;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Mode {
    Off,
    Pseudonymize,
    Private,
}

impl Mode {
    pub fn parse(s: &str) -> Mode {
        match s.trim() {
            "pseudonymize" => Mode::Pseudonymize,
            "private" => Mode::Private,
            _ => Mode::Off,
        }
    }
}

/// A connector's privacy settings.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Policy {
    pub mode: Mode,
    /// Columns always protected, `column` or `table.column`, lower case.
    pub protect: Vec<String>,
    /// Columns never protected.
    pub allow: Vec<String>,
}

impl Policy {
    fn judge(&self, table: Option<&str>, column: &str) -> Option<Category> {
        if classify::listed(&self.allow, table, column) {
            return None;
        }
        let by_name = classify::by_name(table, column);
        if classify::listed(&self.protect, table, column) {
            return Some(by_name.unwrap_or(Category::Value));
        }
        by_name
    }
}

/// The tables of a database and what each column holds.
#[derive(Debug, Default)]
pub struct Schema {
    tables: Vec<Table>,
}

#[derive(Debug)]
struct Table {
    /// Lower case, without its schema.
    name: String,
    columns: Vec<(String, Option<Category>)>,
}

impl Schema {
    /// From a `<id>_schema` result (`{"tables": [{name, columns: [{name}]}]}`).
    pub fn from_result(result: &Value, policy: &Policy) -> Schema {
        let tables = result["tables"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| {
                let name = t["name"].as_str().unwrap_or("").to_lowercase();
                let qualified = match t["schema"].as_str() {
                    Some(s) if !s.is_empty() => format!("{s}.{name}"),
                    _ => name.clone(),
                };
                let columns = t["columns"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .filter_map(|c| c["name"].as_str())
                    .map(|c| (c.to_lowercase(), policy.judge(Some(&qualified), c)))
                    .collect();
                Table { name, columns }
            })
            .collect();
        Schema { tables }
    }

    /// The tables a statement names (all of them when it names none it knows).
    fn named_in(&self, sql: &str) -> Vec<&Table> {
        let named: Vec<&Table> = self
            .tables
            .iter()
            .filter(|t| !t.name.is_empty() && has_word(sql, &t.name))
            .collect();
        if named.is_empty() {
            self.tables.iter().collect()
        } else {
            named
        }
    }
}

/// Note what the model will see in each column of a schema result.
pub fn annotate_schema(result: &mut Value, schema: &Schema, mode: Mode) {
    let Some(tables) = result["tables"].as_array_mut() else {
        return;
    };
    for (t, info) in tables.iter_mut().zip(&schema.tables) {
        let Some(cols) = t["columns"].as_array_mut() else {
            continue;
        };
        for (c, (_, category)) in cols.iter_mut().zip(&info.columns) {
            if let Some(cat) = category {
                c["privacy"] = json!(match mode {
                    Mode::Private => "personal data",
                    _ => cat.label(),
                });
            }
        }
    }
    result["privacy"] = json!(match mode {
        Mode::Private => "Private mode: query results come back as a summary of each column, never as rows. Aggregates (GROUP BY) without personal columns and with COUNT(*) AS n come back as rows, leaving out groups with n < 5.",
        _ => "Columns marked `privacy` come back as placeholders like [name-1a2b3c4d] (or generalized, or withheld). A placeholder stands for one real value: pass it in `params` to match it exactly.",
    });
}

/// The column names of a result: its `columns`, else the keys of its first row.
fn column_names(result: &Value) -> Vec<String> {
    if let Some(cols) = result["columns"].as_array() {
        return cols
            .iter()
            .filter_map(|c| c.as_str().map(String::from))
            .collect();
    }
    result["rows"]
        .as_array()
        .and_then(|r| r.first())
        .and_then(Value::as_object)
        .map(|o| o.keys().cloned().collect())
        .unwrap_or_default()
}

fn text_of(v: &Value) -> Option<&str> {
    v.as_str()
}

/// Where each column of a result comes from, as (table, column), when the
/// connector said (`origins`: `table.column` or `schema.table.column`, null
/// for an expression). Empty when it did not.
fn origins_of(result: &Value, columns: usize) -> Vec<Option<(String, String)>> {
    let Some(list) = result["origins"].as_array().filter(|o| o.len() == columns) else {
        return Vec::new();
    };
    list.iter()
        .map(|o| {
            let (table, column) = o.as_str()?.rsplit_once('.')?;
            Some((table.to_lowercase(), column.to_lowercase()))
        })
        .collect()
}

/// What each column of a result holds. When the database said where a column
/// comes from (`origins`), it is judged as that table's column, whatever it
/// was renamed to, and by its values. Otherwise the `columns` of a result are
/// named as the statement output them, so a column is judged by the tables
/// the statement names, by its own name, and by its values; an output column
/// that is no column of those tables (an alias or an expression) in a
/// statement that reads a protected column is protected too.
fn judge_result(
    columns: &[String],
    origins: &[Option<(String, String)>],
    rows: &[Value],
    sql: &str,
    schema: &Schema,
    policy: &Policy,
) -> Vec<Option<Category>> {
    let tables = schema.named_in(sql);
    let reads_protected = tables.iter().any(|t| {
        t.columns
            .iter()
            .any(|(c, cat)| cat.is_some() && has_word(sql, c))
    });
    columns
        .iter()
        .enumerate()
        .map(|(i, col)| {
            let texts = || rows.iter().filter_map(|r| text_of(&r[col.as_str()]));
            if let Some(Some((table, column))) = origins.get(i) {
                if classify::listed(&policy.allow, Some(table), column)
                    || classify::listed(&policy.allow, Some(table), col)
                {
                    return None;
                }
                return policy
                    .judge(Some(table), column)
                    .or_else(|| policy.judge(Some(table), col))
                    .or_else(|| classify::by_values(texts()));
            }
            let lower = col.to_lowercase();
            let in_tables: Vec<&Option<Category>> = tables
                .iter()
                .flat_map(|t| {
                    t.columns
                        .iter()
                        .filter(|(c, _)| *c == lower)
                        .map(|(_, k)| k)
                })
                .collect();
            let allowed = tables
                .iter()
                .any(|t| classify::listed(&policy.allow, Some(&t.name), col))
                || classify::listed(&policy.allow, None, col);
            if allowed {
                return None;
            }
            if let Some(cat) = in_tables.iter().find_map(|k| **k) {
                return Some(cat);
            }
            if let Some(cat) = policy.judge(None, col) {
                return Some(cat);
            }
            if let Some(cat) = classify::by_values(texts()) {
                return Some(cat);
            }
            let has_text = rows.iter().any(|r| r[col.as_str()].is_string());
            if in_tables.is_empty() && reads_protected && has_text {
                return Some(Category::Value);
            }
            None
        })
        .collect()
}

fn generalize(category: Category, v: &Value, tokens: &mut Tokens) -> Value {
    let text = match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => return Value::String(tokens.token(category, v)),
    };
    match category {
        Category::Birth if text.len() >= 4 && text[..4].chars().all(|c| c.is_ascii_digit()) => {
            Value::String(text[..4].to_string())
        }
        Category::Postal => {
            let head: String = text.chars().take(3).collect();
            Value::String(format!("{head}*"))
        }
        _ => Value::String(tokens.token(category, v)),
    }
}

/// Replace the protected values of a query or execute result, in place.
pub fn pseudonymize(
    result: &mut Value,
    sql: &str,
    schema: &Schema,
    policy: &Policy,
    tokens: &mut Tokens,
) {
    let columns = column_names(result);
    let origins = origins_of(result, columns.len());
    let Some(rows) = result["rows"].as_array_mut() else {
        return;
    };
    let judged = judge_result(&columns, &origins, rows, sql, schema, policy);
    let protected: Vec<(&String, Category)> = columns
        .iter()
        .zip(judged)
        .filter_map(|(c, k)| k.map(|k| (c, k)))
        .collect();
    if protected.is_empty() {
        return;
    }
    for row in rows.iter_mut() {
        let Some(obj) = row.as_object_mut() else {
            continue;
        };
        for (col, cat) in &protected {
            let Some(v) = obj.get_mut(col.as_str()) else {
                continue;
            };
            if v.is_null() {
                continue;
            }
            *v = match cat.treatment() {
                Treatment::Token => Value::String(tokens.token(*cat, v)),
                Treatment::Generalize => generalize(*cat, v, tokens),
                Treatment::Withhold => Value::String("[withheld]".into()),
            };
        }
    }
    result["privacy"] = json!(protected
        .iter()
        .map(|(c, k)| (c.to_string(), json!(k.label())))
        .collect::<Map<String, Value>>());
}

fn kind_of(rows: &[Value], col: &str) -> &'static str {
    rows.iter()
        .map(|r| &r[col])
        .find(|v| !v.is_null())
        .map_or("null", |v| match v {
            Value::Bool(_) => "boolean",
            Value::Number(_) => "number",
            Value::String(_) => "text",
            _ => "json",
        })
}

/// An aggregate the model may see: grouped or aggregated, with no personal
/// column, and with the size of each group as `n`.
fn is_safe_aggregate(sql: &str, columns: &[String], judged: &[Option<Category>]) -> bool {
    let aggregates = ["group", "count", "sum", "avg", "min", "max", "total"]
        .iter()
        .any(|w| has_word(sql, w));
    aggregates
        && judged.iter().all(Option::is_none)
        && columns.iter().any(|c| c.eq_ignore_ascii_case("n"))
}

/// A private-mode result: a summary of each column, or the rows of a safe
/// aggregate without its small groups.
pub fn private(result: &Value, sql: &str, schema: &Schema, policy: &Policy) -> Value {
    let columns = column_names(result);
    let rows: &[Value] = result["rows"].as_array().map(Vec::as_slice).unwrap_or(&[]);
    let origins = origins_of(result, columns.len());
    let judged = judge_result(&columns, &origins, rows, sql, schema, policy);
    let mut out = Map::new();
    for key in ["rows_affected", "last_insert_rowid", "truncated"] {
        if let Some(v) = result.get(key) {
            out.insert(key.into(), v.clone());
        }
    }
    if rows.is_empty() && result.get("rows").is_none() {
        return Value::Object(out);
    }
    if is_safe_aggregate(sql, &columns, &judged) {
        let n_col = columns
            .iter()
            .find(|c| c.eq_ignore_ascii_case("n"))
            .unwrap();
        let (kept, dropped): (Vec<&Value>, Vec<&Value>) = rows.iter().partition(|r| {
            r[n_col.as_str()]
                .as_f64()
                .is_some_and(|n| n >= MIN_GROUP as f64)
        });
        out.insert("columns".into(), json!(columns));
        out.insert("row_count".into(), json!(kept.len()));
        out.insert("rows".into(), json!(kept));
        if !dropped.is_empty() {
            out.insert("groups_withheld".into(), json!(dropped.len()));
            out.insert(
                "privacy".into(),
                json!(format!(
                    "{} group(s) with n < {MIN_GROUP} left out.",
                    dropped.len()
                )),
            );
        }
        return Value::Object(out);
    }
    let summary: Vec<Value> = columns
        .iter()
        .zip(&judged)
        .map(|(c, k)| {
            let values: Vec<&Value> = rows.iter().map(|r| &r[c.as_str()]).collect();
            let nulls = values.iter().filter(|v| v.is_null()).count();
            let distinct: HashSet<String> = values
                .iter()
                .filter(|v| !v.is_null())
                .map(|v| v.to_string())
                .collect();
            json!({
                "name": c,
                "type": kind_of(rows, c),
                "nulls": nulls,
                "distinct": distinct.len(),
                "personal": k.is_some(),
            })
        })
        .collect();
    out.insert("row_count".into(), json!(rows.len()));
    out.insert("rows_withheld".into(), json!(rows.len()));
    out.insert("columns".into(), json!(summary));
    out.insert(
        "privacy".into(),
        json!(format!("Private mode: rows are not shown to you. Build the app so it runs this query itself and shows the data to the user, or ask for an aggregate with COUNT(*) AS n and no personal columns (groups with n < {MIN_GROUP} are left out).")),
    );
    Value::Object(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn policy(mode: Mode) -> Policy {
        Policy {
            mode,
            protect: classify::parse_list("salary"),
            allow: classify::parse_list("customers.city"),
        }
    }

    fn schema(p: &Policy) -> Schema {
        Schema::from_result(
            &json!({ "tables": [
                { "name": "customers", "columns": [
                    { "name": "id" }, { "name": "nome" }, { "name": "email" },
                    { "name": "city" }, { "name": "codigo_postal" }, { "name": "data_nascimento" },
                    { "name": "notas" }, { "name": "salary" }
                ]},
                { "name": "products", "columns": [{ "name": "id" }, { "name": "name" }, { "name": "price" }] }
            ]}),
            p,
        )
    }

    #[test]
    fn pseudonymizes_personal_columns_only() {
        let p = policy(Mode::Pseudonymize);
        let s = schema(&p);
        let mut t = Tokens::in_memory([1; 32]);
        let mut r = json!({
            "columns": ["id", "nome", "email", "city", "codigo_postal", "data_nascimento", "notas", "salary"],
            "rows": [
                { "id": 1, "nome": "Ana Silva", "email": "ana@x.pt", "city": "Lisboa", "codigo_postal": "1000-001",
                  "data_nascimento": "1984-03-02", "notas": "VIP, ligar depois das 18h", "salary": 2100 },
                { "id": 2, "nome": "Rui Costa", "email": null, "city": "Porto", "codigo_postal": "4000-123",
                  "data_nascimento": "1990-11-30", "notas": null, "salary": 1800 }
            ]
        });
        pseudonymize(&mut r, "SELECT * FROM customers", &s, &p, &mut t);
        let row = &r["rows"][0];
        assert_eq!(row["id"], 1);
        assert_eq!(row["city"], "Lisboa");
        assert!(row["nome"].as_str().unwrap().starts_with("[name-"));
        assert!(row["email"].as_str().unwrap().starts_with("[email-"));
        assert_eq!(row["codigo_postal"], "100*");
        assert_eq!(row["data_nascimento"], "1984");
        assert_eq!(row["notas"], "[withheld]");
        assert!(row["salary"].as_str().unwrap().starts_with("[value-"));
        assert_eq!(r["rows"][1]["email"], Value::Null);
        // The placeholder turns back into the value, number and all.
        assert_eq!(t.real(row["salary"].as_str().unwrap()), Some(&json!(2100)));
        assert!(r["privacy"]["nome"].is_string());
    }

    #[test]
    fn product_names_stay_and_aliases_of_protected_columns_do_not() {
        let p = policy(Mode::Pseudonymize);
        let s = schema(&p);
        let mut t = Tokens::in_memory([1; 32]);
        let mut r =
            json!({ "columns": ["name", "price"], "rows": [{ "name": "Chair", "price": 40 }] });
        pseudonymize(&mut r, "SELECT name, price FROM products", &s, &p, &mut t);
        assert_eq!(r["rows"][0]["name"], "Chair");
        assert!(r.get("privacy").is_none());

        let mut r = json!({ "columns": ["who"], "rows": [{ "who": "ANA SILVA" }] });
        pseudonymize(
            &mut r,
            "SELECT upper(nome) AS who FROM customers",
            &s,
            &p,
            &mut t,
        );
        assert!(r["rows"][0]["who"].as_str().unwrap().starts_with("[value-"));

        // An email under another name is caught by its values.
        let mut r = json!({ "columns": ["contact"], "rows": [{ "contact": "a@b.pt" }, { "contact": "c@d.pt" }] });
        pseudonymize(
            &mut r,
            "SELECT x AS contact FROM elsewhere",
            &Schema::default(),
            &p,
            &mut t,
        );
        assert!(r["rows"][1]["contact"]
            .as_str()
            .unwrap()
            .starts_with("[email-"));
    }

    #[test]
    fn columns_with_a_known_origin_are_judged_as_that_column() {
        let p = policy(Mode::Pseudonymize);
        let mut t = Tokens::in_memory([1; 32]);
        // Renamed, in a statement whose tables the schema does not know.
        let mut r = json!({
            "columns": ["contact", "label", "city", "total"],
            "origins": ["public.customers.nome", "public.products.name", "public.customers.city", null],
            "rows": [{ "contact": "Ana Silva", "label": "Chair", "city": "Lisboa", "total": "12" }]
        });
        pseudonymize(&mut r, "SELECT * FROM v", &Schema::default(), &p, &mut t);
        let row = &r["rows"][0];
        assert!(row["contact"].as_str().unwrap().starts_with("[name-"));
        assert_eq!(row["label"], "Chair");
        assert_eq!(row["city"], "Lisboa"); // allowed as customers.city
        assert_eq!(row["total"], "12");
    }

    #[test]
    fn private_mode_summarizes_or_shows_safe_aggregates() {
        let p = policy(Mode::Private);
        let s = schema(&p);
        let r = json!({
            "columns": ["nome", "city"], "truncated": false,
            "rows": [{ "nome": "Ana", "city": "Lisboa" }, { "nome": "Rui", "city": null }]
        });
        let out = private(&r, "SELECT nome, city FROM customers", &s, &p);
        assert!(out.get("rows").is_none());
        assert_eq!(out["row_count"], 2);
        assert_eq!(out["columns"][0]["personal"], true);
        assert_eq!(out["columns"][1]["nulls"], 1);
        assert!(!out.to_string().contains("Ana"));

        let agg = json!({
            "columns": ["city", "n"],
            "rows": [{ "city": "Lisboa", "n": 120 }, { "city": "Faro", "n": 2 }]
        });
        let out = private(
            &agg,
            "SELECT city, COUNT(*) AS n FROM customers GROUP BY city",
            &s,
            &p,
        );
        assert_eq!(out["rows"], json!([{ "city": "Lisboa", "n": 120 }]));
        assert!(out["privacy"].as_str().unwrap().contains("1 group"));

        // Grouped by a personal column: only a summary.
        let agg = json!({ "columns": ["nome", "n"], "rows": [{ "nome": "Ana", "n": 9 }] });
        let out = private(
            &agg,
            "SELECT nome, COUNT(*) AS n FROM customers GROUP BY nome",
            &s,
            &p,
        );
        assert!(out.get("rows").is_none());

        // An execute without rows passes as it is.
        let out = private(
            &json!({ "rows_affected": 3 }),
            "UPDATE customers SET city = 'x'",
            &s,
            &p,
        );
        assert_eq!(out, json!({ "rows_affected": 3 }));
    }

    #[test]
    fn schema_says_what_the_model_will_see() {
        let p = policy(Mode::Pseudonymize);
        let mut r = json!({ "tables": [{ "name": "customers", "columns": [{ "name": "email" }, { "name": "city" }] }] });
        let s = Schema::from_result(&r, &p);
        annotate_schema(&mut r, &s, Mode::Pseudonymize);
        assert_eq!(r["tables"][0]["columns"][0]["privacy"], "placeholder");
        assert!(r["tables"][0]["columns"][1].get("privacy").is_none());
        assert!(r["privacy"].is_string());
    }
}
