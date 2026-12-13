//! Local SQLite library of every prompt and every generated app. Used to
//! reopen a previously built app instead of generating it again.
//!
//! One file can hold the libraries of many people (the server keeps all of its
//! users in one database). Every row of the tables that belong to a person has an
//! `owner`, and every statement works on the rows of the store's owner only: see
//! `SqliteStore::for_owner`. The desktop app's own library has the owner `""`.

mod apps;
mod connectors;
mod schema;
mod search;
mod settings;
mod sharing;
mod transfer;
mod trash;
mod turns;
mod versions;
mod vfiles;

use crate::db::Db;
use rusqlite::{functions::FunctionFlags, Connection};
use std::{
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

/// The database, shared by the stores of all the owners that use the file.
struct Shared {
    conn: Mutex<Db>,
    /// The owner the statement that is running works for, as the SQL function
    /// `owner()` reports it. Set while `conn` is locked, so it cannot be mixed up.
    owner: Arc<Mutex<String>>,
    path: PathBuf,
}

/// The library of one owner in a SQLite file.
pub struct SqliteStore {
    shared: Arc<Shared>,
    owner: String,
}

/// The settings every read-write connection to the database gets, so the
/// library and the accounts (one file, two connections) behave the same.
///
/// `synchronous = NORMAL` is safe with WAL: a power cut can lose the last few
/// commits but never corrupts the file. The WAL is trimmed back to 64 MB after
/// a checkpoint, and the page cache is 64 MB.
pub fn tune(conn: &Connection) -> rusqlite::Result<()> {
    conn.pragma_update_and_check(None, "journal_mode", "WAL", |_| Ok(()))?;
    conn.pragma_update(None, "synchronous", "NORMAL")?;
    conn.pragma_update(None, "foreign_keys", "ON")?;
    conn.pragma_update(None, "journal_size_limit", 64 * 1024 * 1024)?;
    conn.pragma_update(None, "cache_size", -64_000)?;
    Ok(())
}

impl SqliteStore {
    pub fn open(path: PathBuf) -> anyhow::Result<Self> {
        if let Some(dir) = path.parent().filter(|d| !d.as_os_str().is_empty()) {
            std::fs::create_dir_all(dir)?;
        }
        let conn = Connection::open(&path)?;
        conn.busy_timeout(std::time::Duration::from_secs(5))?;
        Self::with_connection(conn, path)
    }

    /// A throwaway library in memory (tests, and the fallback when the file cannot be opened).
    pub fn in_memory() -> Self {
        let conn = Connection::open_in_memory().unwrap();
        Self::with_connection(conn, PathBuf::from(":memory:")).unwrap()
    }

    fn with_connection(conn: Connection, path: PathBuf) -> anyhow::Result<Self> {
        Self::init(&conn)?;
        let owner = Arc::new(Mutex::new(String::new()));
        let current = owner.clone();
        conn.create_scalar_function("owner", 0, FunctionFlags::SQLITE_UTF8, move |_| {
            Ok(current.lock().unwrap_or_else(|e| e.into_inner()).clone())
        })?;
        // SQLite's own lower() only knows ASCII: searches would miss "Über" for "über".
        conn.create_scalar_function(
            "unicode_lower",
            1,
            FunctionFlags::SQLITE_UTF8 | FunctionFlags::SQLITE_DETERMINISTIC,
            |ctx| Ok(ctx.get::<String>(0)?.to_lowercase()),
        )?;
        let store = Self {
            shared: Arc::new(Shared {
                conn: Mutex::new(Db::new(conn)),
                owner,
                path,
            }),
            owner: String::new(),
        };
        store.seed_folders()?;
        Ok(store)
    }

    /// The library of `owner` in the same file. Nobody can reach the rows of
    /// another owner through it.
    pub fn for_owner(&self, owner: &str) -> anyhow::Result<SqliteStore> {
        let store = SqliteStore {
            shared: self.shared.clone(),
            owner: owner.to_string(),
        };
        store.seed_folders()?;
        Ok(store)
    }

    pub fn path(&self) -> &PathBuf {
        &self.shared.path
    }

    /// The connection, set up to work for this store's owner until it is dropped.
    fn db(&self) -> MutexGuard<'_, Db> {
        let guard = self.shared.conn.lock().unwrap();
        *self.shared.owner.lock().unwrap_or_else(|e| e.into_inner()) = self.owner.clone();
        guard
    }
}
