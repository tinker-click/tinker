//! What the server keeps about one person, for the app's My Account card: their model
//! usage, a copy of everything kept about them (the right of access, GDPR article 15) and
//! whether they may delete their own account (article 17). The library is not here: it
//! goes out as its own SQLite snapshot (`GET /v1/account/library`).

use super::{err, now, Auth};
use rusqlite::{params, types::ValueRef};
use serde::Serialize;
use serde_json::{json, Map, Value};
use tenkts_store::api::Role;

/// Columns never handed out, even to their owner: they are of no use to a person and would
/// let whoever holds the file sign in as them or read the server's other secrets.
fn secret(column: &str) -> bool {
    let c = column.to_ascii_lowercase();
    [
        "hash", "token", "secret", "password", "sealed", "private", "key_pair", "pair",
    ]
    .iter()
    .any(|s| c.contains(s))
}

/// The tables that belong to the library (`owner` column): they go in the library snapshot.
const LIBRARY_COLUMN: &str = "owner";

/// One model and what was used of it.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct ModelUse {
    pub model: String,
    pub calls: i64,
    pub input: i64,
    pub output: i64,
    pub cost: i64,
}

/// One calendar month (`2026-11`) and what it cost.
#[derive(Debug, Default, Serialize, PartialEq, Eq)]
pub struct MonthUse {
    pub month: String,
    pub calls: i64,
    pub cost: i64,
}

/// This month by model, the last seven days by model, and by month.
pub type Usage = (Vec<ModelUse>, Vec<ModelUse>, Vec<MonthUse>);

impl Auth {
    /// What `user_id` used through the server: by model since `since`, by model since
    /// `week_since` (the last seven days), and by month for the twelve months up to now.
    pub fn usage_of(&self, user_id: &str, since: i64, week_since: i64) -> Result<Usage, String> {
        let db = self.db.lock().unwrap();
        let by_model = |since: i64| {
            db.prepare(
                "SELECT model, COUNT(*), SUM(input_tokens + cache_read + cache_write), SUM(output_tokens), SUM(cost)
                 FROM model_usage WHERE user_id = ?1 AND started_at >= ?2
                 GROUP BY model ORDER BY SUM(cost) DESC, model",
            )
            .and_then(|mut q| {
                q.query_map(params![user_id, since], |r| {
                    Ok(ModelUse { model: r.get(0)?, calls: r.get(1)?, input: r.get(2)?, output: r.get(3)?, cost: r.get(4)? })
                })?
                .collect::<Result<Vec<_>, _>>()
            })
            .map_err(err)
        };
        let models = by_model(since)?;
        let week = by_model(week_since)?;
        let year_ago = now() - 366 * 24 * 3600;
        let months = db
            .prepare(
                "SELECT strftime('%Y-%m', started_at, 'unixepoch'), COUNT(*), SUM(cost)
                 FROM model_usage WHERE user_id = ?1 AND started_at >= ?2
                 GROUP BY 1 ORDER BY 1 DESC LIMIT 12",
            )
            .and_then(|mut q| {
                q.query_map(params![user_id, year_ago], |r| {
                    Ok(MonthUse {
                        month: r.get(0)?,
                        calls: r.get(1)?,
                        cost: r.get(2)?,
                    })
                })?
                .collect::<Result<Vec<_>, _>>()
            })
            .map_err(err)?;
        Ok((models, week, months))
    }

    /// Everything the server keeps about `user_id` outside the library, by table: their
    /// account, sign-ins, sessions, credit, purchases, usage, published pages, groups...
    /// Every table with a `user_id` column (or another that names them), less the
    /// columns that are secrets (`secret`).
    pub fn account_data(&self, user_id: &str) -> Result<Value, String> {
        let db = self.db.lock().unwrap();
        let tables: Vec<(String, Vec<String>)> = db
            .prepare(
                "SELECT m.name, group_concat(p.name, ',') FROM sqlite_master m, pragma_table_info(m.name) p
                 WHERE m.type = 'table' AND m.name NOT LIKE 'sqlite_%'
                 GROUP BY m.name ORDER BY m.name",
            )
            .and_then(|mut q| {
                q.query_map([], |r| {
                    let cols: String = r.get(1)?;
                    Ok((r.get(0)?, cols.split(',').map(str::to_string).collect()))
                })?
                .collect::<Result<Vec<_>, _>>()
            })
            .map_err(err)?;
        let mut out = Map::new();
        for (table, cols) in tables {
            if cols.iter().any(|c| c == LIBRARY_COLUMN) {
                continue;
            }
            // The columns that say whose a row is.
            let whose: Vec<&String> = if table == "users" {
                cols.iter().filter(|c| *c == "id").collect()
            } else {
                cols.iter()
                    .filter(|c| {
                        matches!(
                            c.as_str(),
                            "user_id"
                                | "owner_id"
                                | "from_id"
                                | "to_id"
                                | "member_id"
                                | "inviter_id"
                        )
                    })
                    .collect()
            };
            if whose.is_empty() {
                continue;
            }
            let shown: Vec<&String> = cols.iter().filter(|c| !secret(c)).collect();
            if shown.is_empty() {
                continue;
            }
            let sql = format!(
                "SELECT {} FROM \"{table}\" WHERE {}",
                shown
                    .iter()
                    .map(|c| format!("\"{c}\""))
                    .collect::<Vec<_>>()
                    .join(", "),
                whose
                    .iter()
                    .map(|c| format!("\"{c}\" = ?1"))
                    .collect::<Vec<_>>()
                    .join(" OR "),
            );
            let mut q = db.prepare(&sql).map_err(err)?;
            let rows = q
                .query_map(params![user_id], |r| {
                    let mut row = Map::new();
                    for (i, c) in shown.iter().enumerate() {
                        let v = match r.get_ref(i)? {
                            ValueRef::Null => Value::Null,
                            ValueRef::Integer(n) => json!(n),
                            ValueRef::Real(f) => json!(f),
                            ValueRef::Text(t) => json!(String::from_utf8_lossy(t)),
                            ValueRef::Blob(b) => json!(format!("({} bytes)", b.len())),
                        };
                        row.insert(c.to_string(), v);
                    }
                    Ok(Value::Object(row))
                })
                .map_err(err)?
                .collect::<Result<Vec<_>, _>>()
                .map_err(err)?;
            if !rows.is_empty() {
                out.insert(table, Value::Array(rows));
            }
        }
        Ok(Value::Object(out))
    }

    /// Why `user_id` may not delete their own account, if they may not: the server's
    /// last administrator would leave it with none.
    pub fn may_delete_self(&self, user_id: &str) -> Result<Option<&'static str>, String> {
        let db = self.db.lock().unwrap();
        let (mine, admins): (bool, i64) = db
            .query_row(
                "SELECT COALESCE((SELECT role = ?2 FROM users WHERE id = ?1), 0),
                        (SELECT COUNT(*) FROM users WHERE role = ?2 AND disabled = 0)",
                params![user_id, Role::Administrator.key()],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .map_err(err)?;
        Ok((mine && admins <= 1).then_some(
            "You are this server's only administrator. Make someone else an administrator first.",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_stay_out() {
        assert!(secret("password_hash"));
        assert!(secret("token_hash"));
        assert!(secret("api_key_sealed"));
        assert!(!secret("email"));
        assert!(!secret("created_at"));
    }
}
