//! Placeholders for real values: `[email-3f9a1c2b]`. A placeholder is made
//! from the value with a keyed hash, so the same value always gets the same
//! one (joins, GROUP BY and COUNT DISTINCT still work), and it reveals nothing
//! without the key. The pairs are kept in `privacy.sqlite` next to the
//! library, the real values sealed with a key of their own, which the vault
//! seals in turn: this file never leaves the computer and is useless alone.

use super::classify::Category;
use hmac::{Hmac, Mac};
use regex::Regex;
use rusqlite::{params, Connection, OptionalExtension};
use serde_json::Value;
use sha2::Sha256;
use std::collections::HashMap;
use std::path::Path;
use std::sync::LazyLock;

type Key = [u8; 32];

/// A placeholder anywhere in a text.
pub static TAG: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"\[[a-z]{2,8}-[0-9a-f]{8,16}\]").expect("a valid pattern"));

/// The longest a placeholder can be, for holding back the end of a stream.
pub const MAX_TAG_LEN: usize = 1 + 8 + 1 + 16 + 1;

const META_KEY: &str = "key";
const KEY_AAD: &str = "privacy/key";

pub struct Tokens {
    tag_key: Key,
    seal_key: Key,
    by_token: HashMap<String, Value>,
    by_real: HashMap<(&'static str, String), String>,
    /// Made since the last `flush`: (token, category, sealed real).
    pending: Vec<(String, &'static str, String)>,
    db: Option<Connection>,
    /// Goes up with every new placeholder, so caches built on the set can tell.
    generation: u64,
}

fn hmac(key: &[u8], parts: &[&[u8]]) -> [u8; 32] {
    let mut mac = <Hmac<Sha256> as Mac>::new_from_slice(key).expect("HMAC takes any key length");
    for p in parts {
        mac.update(p);
        mac.update(&[0]);
    }
    mac.finalize().into_bytes().into()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

fn unhex(s: &str) -> Option<Key> {
    if s.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, b) in out.iter_mut().enumerate() {
        *b = u8::from_str_radix(&s[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

const CATEGORIES: [Category; 12] = [
    Category::Email,
    Category::Phone,
    Category::Name,
    Category::Address,
    Category::Postal,
    Category::Id,
    Category::Iban,
    Category::Card,
    Category::Ip,
    Category::Birth,
    Category::Text,
    Category::Value,
];

fn static_tag(tag: &str) -> &'static str {
    CATEGORIES
        .iter()
        .map(|c| c.tag())
        .find(|t| *t == tag)
        .unwrap_or("value")
}

impl Tokens {
    fn with_key(master: Key, db: Option<Connection>) -> Self {
        Self {
            tag_key: hmac(&master, &[b"tag"]),
            seal_key: hmac(&master, &[b"seal"]),
            by_token: HashMap::new(),
            by_real: HashMap::new(),
            pending: Vec::new(),
            db,
            generation: 0,
        }
    }

    /// Kept in memory only (tests).
    #[cfg(test)]
    pub fn in_memory(master: Key) -> Self {
        Self::with_key(master, None)
    }

    /// Open (or make) the file at `path`. `seal` and `open` protect its key
    /// with the vault.
    pub fn open(
        path: &Path,
        seal: impl Fn(&str, &str) -> Result<String, String>,
        open: impl Fn(&str, &str) -> Result<String, String>,
    ) -> Result<Self, String> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        }
        let conn = Connection::open(path).map_err(|e| e.to_string())?;
        conn.execute_batch(
            "CREATE TABLE IF NOT EXISTS meta (k TEXT PRIMARY KEY, v TEXT NOT NULL);
             CREATE TABLE IF NOT EXISTS tokens (token TEXT PRIMARY KEY, category TEXT NOT NULL, sealed TEXT NOT NULL);",
        )
        .map_err(|e| e.to_string())?;
        conn.execute_batch(super::log::SCHEMA)
            .map_err(|e| e.to_string())?;
        super::log::prune(&conn)?;
        let stored: Option<String> = conn
            .query_row("SELECT v FROM meta WHERE k = ?1", [META_KEY], |r| r.get(0))
            .optional()
            .map_err(|e| e.to_string())?;
        let master = match stored {
            Some(sealed) => unhex(&open(KEY_AAD, &sealed)?).ok_or("The privacy key is damaged.")?,
            None => {
                let key = crate::vault::random_key();
                conn.execute(
                    "INSERT INTO meta (k, v) VALUES (?1, ?2)",
                    params![META_KEY, seal(KEY_AAD, &hex(&key))?],
                )
                .map_err(|e| e.to_string())?;
                key
            }
        };
        let mut tokens = Self::with_key(master, None);
        {
            let mut stmt = conn
                .prepare("SELECT token, category, sealed FROM tokens")
                .map_err(|e| e.to_string())?;
            let rows = stmt
                .query_map([], |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                    ))
                })
                .map_err(|e| e.to_string())?;
            for row in rows {
                let (token, category, sealed) = row.map_err(|e| e.to_string())?;
                // A pair that no longer opens is skipped: its placeholder is made again.
                let Ok(json) = crate::vault::open_with(&tokens.seal_key, &token, &sealed) else {
                    continue;
                };
                let Ok(real) = serde_json::from_str::<Value>(&json) else {
                    continue;
                };
                tokens.remember(token, static_tag(&category), real);
            }
        }
        tokens.db = Some(conn);
        Ok(tokens)
    }

    fn remember(&mut self, token: String, tag: &'static str, real: Value) {
        self.by_real.insert((tag, real.to_string()), token.clone());
        self.by_token.insert(token, real);
        self.generation += 1;
    }

    /// The placeholder for `real`, made the first time it is asked for.
    pub fn token(&mut self, category: Category, real: &Value) -> String {
        let tag = category.tag();
        let json = real.to_string();
        if let Some(t) = self.by_real.get(&(tag, json.clone())) {
            return t.clone();
        }
        let mut salt: u32 = 0;
        let token = loop {
            let digest = hmac(
                &self.tag_key,
                &[tag.as_bytes(), json.as_bytes(), &salt.to_le_bytes()],
            );
            // Eight hex digits, more after a collision.
            let len = if salt == 0 { 8 } else { 16 };
            let candidate = format!("[{tag}-{}]", &hex(&digest)[..len]);
            if !self.by_token.contains_key(&candidate) {
                break candidate;
            }
            salt += 1;
        };
        if self.db.is_some() {
            if let Ok(sealed) = crate::vault::seal_with(&self.seal_key, &token, &json) {
                self.pending.push((token.clone(), tag, sealed));
            }
        }
        self.remember(token.clone(), tag, real.clone());
        token
    }

    /// The real value behind a placeholder made here.
    pub fn real(&self, token: &str) -> Option<&Value> {
        self.by_token.get(token)
    }

    /// The real value as text, for putting back into a text.
    pub fn real_text(&self, token: &str) -> Option<String> {
        self.real(token).map(|v| match v {
            Value::String(s) => s.clone(),
            other => other.to_string(),
        })
    }

    /// Every pair, for the scrubber: (placeholder, real value).
    pub fn pairs(&self) -> impl Iterator<Item = (&String, &Value)> {
        self.by_token.iter()
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The file, when there is one (not in tests that keep it in memory).
    pub fn db(&self) -> Option<&Connection> {
        self.db.as_ref()
    }

    /// Seal a text (a log entry) with this file's own key.
    pub fn seal(&self, aad: &str, plain: &str) -> Result<String, String> {
        crate::vault::seal_with(&self.seal_key, aad, plain)
    }

    pub fn unseal(&self, aad: &str, sealed: &str) -> Result<String, String> {
        crate::vault::open_with(&self.seal_key, aad, sealed)
    }

    /// Write the placeholders made since the last flush, in one transaction.
    pub fn flush(&mut self) -> Result<(), String> {
        let Some(conn) = self.db.as_mut() else {
            self.pending.clear();
            return Ok(());
        };
        if self.pending.is_empty() {
            return Ok(());
        }
        let tx = conn.transaction().map_err(|e| e.to_string())?;
        {
            let mut stmt = tx
                .prepare(
                    "INSERT OR IGNORE INTO tokens (token, category, sealed) VALUES (?1, ?2, ?3)",
                )
                .map_err(|e| e.to_string())?;
            for (token, tag, sealed) in &self.pending {
                stmt.execute(params![token, tag, sealed])
                    .map_err(|e| e.to_string())?;
            }
        }
        tx.commit().map_err(|e| e.to_string())?;
        self.pending.clear();
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn same_value_same_placeholder_and_back() {
        let mut t = Tokens::in_memory([7; 32]);
        let a = t.token(Category::Email, &json!("ana@x.pt"));
        assert!(TAG.is_match(&a) && a.starts_with("[email-"), "{a}");
        assert_eq!(t.token(Category::Email, &json!("ana@x.pt")), a);
        assert_ne!(t.token(Category::Email, &json!("rui@x.pt")), a);
        // Numbers come back as numbers.
        let n = t.token(Category::Id, &json!(123456789));
        assert_eq!(t.real(&n), Some(&json!(123456789)));
        assert_eq!(t.real_text(&a).as_deref(), Some("ana@x.pt"));
        // Another key, other placeholders.
        let mut other = Tokens::in_memory([8; 32]);
        assert_ne!(other.token(Category::Email, &json!("ana@x.pt")), a);
    }

    #[test]
    fn kept_sealed_on_disk_and_read_back() {
        let dir =
            std::env::temp_dir().join(format!("tenkts-privacy-{}", uuid::Uuid::new_v4().simple()));
        let path = dir.join("privacy.sqlite");
        let vault = [3u8; 32];
        let seal = |aad: &str, p: &str| crate::vault::seal_with(&vault, aad, p);
        let open = |aad: &str, s: &str| crate::vault::open_with(&vault, aad, s);
        let token = {
            let mut t = Tokens::open(&path, seal, open).unwrap();
            let token = t.token(Category::Name, &json!("Maria Pereira"));
            t.flush().unwrap();
            token
        };
        let raw = std::fs::read(&path).unwrap();
        assert!(!String::from_utf8_lossy(&raw).contains("Maria Pereira"));
        let t = Tokens::open(&path, seal, open).unwrap();
        assert_eq!(t.real(&token), Some(&json!("Maria Pereira")));
        // A wrong vault key cannot open it.
        let wrong = [4u8; 32];
        assert!(Tokens::open(
            &path,
            |a: &str, p: &str| crate::vault::seal_with(&wrong, a, p),
            |a: &str, s: &str| crate::vault::open_with(&wrong, a, s)
        )
        .is_err());
        drop(t);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
