//! Shared data on GUN: what the server keeps for it (docs/GUN-SHARED-DATA-DESIGN.md).
//!
//! The data itself is not here. It is in the GUN graph, held by the super node
//! (`gun-node/`), in spaces signed by each owner's key. The server only:
//!
//! - knows each person's public GUN keys (`gun_keys`), made on their device, so others on
//!   this server can share data with them by email, and so it can tell that a space being
//!   pinned really is the person's own;
//! - keeps the whole key pair too, sealed with the server's secret (`gun_keys.pair`), and
//!   gives it to the person's other devices, so all of them sign as the same owner. That
//!   was decided over codes or approving from another device: no step for people, at the
//!   cost that whoever runs the server could sign as them;
//! - tells the super node which spaces to keep (`gun_spaces`, its control API's `/pin`):
//!   on publishing, and when an app's data is shared without publishing. A space is kept
//!   while its owner's account is (decided in the design), and for `KEEP_UNPUBLISHED`
//!   after the page goes, unless the owner deletes the data;
//! - announces the relay and the arbiter (`/v1/health`) and gives each published page's
//!   space to the site that serves it;
//! - moves what servers kept before GUN (the old engine's rows, `shared.rs`) onto it, page by
//!   page (`move_old_pages`): the super node writes it into the owner's space with the
//!   owner's pair, which the server keeps anyway (or makes, for an account that has none).

use super::{err, now, shared::KEEP_UNPUBLISHED, Auth};
use rusqlite::{params, Connection, OptionalExtension};
use serde::{Deserialize, Serialize};
use std::time::Duration;

pub const SCHEMA: &str = "
CREATE TABLE IF NOT EXISTS gun_keys (
    user_id TEXT PRIMARY KEY REFERENCES users(id) ON DELETE CASCADE,
    pub     TEXT NOT NULL UNIQUE,
    epub    TEXT NOT NULL,
    set_at  INTEGER NOT NULL
);
-- One row per app space the super node keeps for its owner. `slug` is the published page,
-- or '' for data shared without a page.
CREATE TABLE IF NOT EXISTS gun_spaces (
    user_id        TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
    uid            TEXT NOT NULL,
    slug           TEXT NOT NULL DEFAULT '' COLLATE NOCASE,
    pinned_at      INTEGER NOT NULL,
    unpinned_at    INTEGER,
    PRIMARY KEY (user_id, uid)
);
CREATE INDEX IF NOT EXISTS gun_spaces_slug ON gun_spaces (user_id, slug);
";

/// Most spaces one person may have kept (pages, data shared without one, group chats).
pub const MAX_SPACES: i64 = 100;

/// Messages a group's chat keeps; the oldest go past this (the space holds up to 2000).
pub const CHAT_KEEP: usize = 1500;

/// Where the super node is, from `TENKTS_GUN_RELAY`, `TENKTS_GUN_CONTROL` and
/// `TENKTS_GUN_CONTROL_TOKEN`. Without it, pages cannot share data.
#[derive(Clone, Debug)]
pub struct GunConfig {
    /// What clients connect to, e.g. `wss://tinker.click/gun`.
    pub relay: String,
    /// The super node's control API, e.g. `http://127.0.0.1:8766`.
    pub control: String,
    pub token: String,
}

/// The space of an app, as the desktop sends it with a publish.
#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq)]
pub struct Space {
    /// The owner's GUN pub; must be the key this account registered.
    pub owner: String,
    /// The app's lasting id (`shared.app`).
    pub uid: String,
}

/// A person's public keys.
#[derive(Clone, Debug, Serialize, PartialEq)]
pub struct Keys {
    #[serde(rename = "pub")]
    pub pub_key: String,
    pub epub: String,
}

/// A SEA public key: two base64url halves of 43 characters joined by a dot.
pub fn check_pub(s: &str) -> Result<(), String> {
    let half = |h: &str| {
        h.len() == 43
            && h.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    };
    match s.split_once('.') {
        Some((a, b)) if half(a) && half(b) => Ok(()),
        _ => Err("That is not a GUN public key.".into()),
    }
}

fn check_uid(s: &str) -> Result<(), String> {
    if (1..=64).contains(&s.len())
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
    {
        Ok(())
    } else {
        Err("The app's id is not valid.".into())
    }
}

pub fn migrate(conn: &Connection) -> rusqlite::Result<()> {
    conn.execute_batch(SCHEMA)?;
    // An app sent with its data shared names the sender's space.
    let has: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('sent_apps') WHERE name = 'gun'",
        [],
        |r| r.get(0),
    )?;
    if !has {
        conn.execute_batch("ALTER TABLE sent_apps ADD COLUMN gun TEXT")?;
    }
    // The whole pair, sealed, for the person's other devices.
    let has: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('gun_keys') WHERE name = 'pair'",
        [],
        |r| r.get(0),
    )?;
    if !has {
        conn.execute_batch("ALTER TABLE gun_keys ADD COLUMN pair TEXT")?;
    }
    // A space being filled from the old engine (migration) is kept but not yet the page's.
    let has: bool = conn.query_row(
        "SELECT COUNT(*) > 0 FROM pragma_table_info('gun_spaces') WHERE name = 'ready'",
        [],
        |r| r.get(0),
    )?;
    if !has {
        conn.execute_batch("ALTER TABLE gun_spaces ADD COLUMN ready INTEGER NOT NULL DEFAULT 1")?;
    }
    Ok(())
}

/// A SEA private key: 43 base64url characters.
fn check_private(s: &str) -> bool {
    s.len() == 43
        && s.bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
}

/// What the server seals the pair under: one account's, never anyone else's.
fn pair_seal(user: &str) -> String {
    format!("gun-pair:{user}")
}

/// Whether the control API's address keeps what is sent to it off the network in the clear:
/// on this machine (loopback), or https.
fn control_is_private(url: &str) -> bool {
    let lower = url.trim().to_ascii_lowercase();
    if lower.starts_with("https://") {
        return true;
    }
    let Some(rest) = lower.strip_prefix("http://") else {
        return false;
    };
    let host = rest.split('/').next().unwrap_or("");
    let host = if let Some(v6) = host.strip_prefix('[') {
        v6.split(']').next().unwrap_or("")
    } else {
        host.rsplit_once(':').map_or(host, |(h, _)| h)
    };
    host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback())
}

/// `<owner>/<uid>` of a space, checked.
pub fn check_link(link: &str) -> Result<(String, String), String> {
    let (owner, uid) = link
        .split_once('/')
        .ok_or("That is not an app's shared data.")?;
    check_pub(owner)?;
    check_uid(uid)?;
    Ok((owner.into(), uid.into()))
}

impl Auth {
    /// Use the super node (see `GunConfig`).
    pub fn with_gun(mut self, gun: Option<GunConfig>) -> Self {
        self.gun = gun;
        self
    }

    pub fn gun_config(&self) -> Option<&GunConfig> {
        self.gun.as_ref()
    }

    /// The relay and the arbiter's pub for `/v1/health`, `None` without a super node. The
    /// arbiter is asked of the super node once and remembered.
    pub fn gun_health(&self) -> Option<(String, Option<String>)> {
        let cfg = self.gun.as_ref()?;
        let mut known = self.gun_arbiter.lock().unwrap();
        if known.is_none() {
            *known = self
                .gun_control("GET", "/health", None)
                .ok()
                .and_then(|v| v["arbiter"].as_str().map(str::to_string));
        }
        Some((cfg.relay.clone(), known.clone()))
    }

    fn gun_control(
        &self,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
    ) -> Result<serde_json::Value, String> {
        self.gun_control_for(method, path, body, Duration::from_secs(5))
    }

    fn gun_control_for(
        &self,
        method: &str,
        path: &str,
        body: Option<serde_json::Value>,
        wait: Duration,
    ) -> Result<serde_json::Value, String> {
        let cfg = self
            .gun
            .as_ref()
            .ok_or("This server keeps no shared data.")?;
        let url = format!("{}{}", cfg.control.trim_end_matches('/'), path);
        let req = self
            .agent
            .request(method, &url)
            .timeout(wait)
            .set("Authorization", &format!("Bearer {}", cfg.token));
        let res = match body {
            Some(b) => req.send_json(b),
            None => req.call(),
        };
        match res {
            Ok(r) => r.into_json().map_err(|e| e.to_string()),
            Err(ureq::Error::Status(code, r)) => {
                // What the super node said, for the log: why it refused or failed.
                let said = r.into_string().unwrap_or_default();
                eprintln!(
                    "super node {path}: status {code}: {}",
                    said.chars().take(500).collect::<String>()
                );
                Err("The shared data server cannot be reached; try again in a moment.".into())
            }
            Err(e) => {
                eprintln!("super node {path}: {e}");
                Err("The shared data server cannot be reached; try again in a moment.".into())
            }
        }
    }

    fn gun_tell(&self, path: &str, owner: &str, uid: &str) -> Result<(), String> {
        self.gun_control(
            "POST",
            path,
            Some(serde_json::json!({ "owner": owner, "uid": uid })),
        )
        .map(|_| ())
    }

    /// Register this account's GUN keys. Once set, the key can only change while no space
    /// is kept under it, since everything in those spaces is signed by the old one.
    pub fn set_gun_keys(&self, user: &str, pub_key: &str, epub: &str) -> Result<Keys, String> {
        check_pub(pub_key)?;
        check_pub(epub)?;
        let db = self.db.lock().unwrap();
        let old: Option<String> = db
            .query_row(
                "SELECT pub FROM gun_keys WHERE user_id = ?1",
                params![user],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?;
        if old.as_deref() != Some(pub_key) {
            let kept: i64 = db
                .query_row(
                    "SELECT COUNT(*) FROM gun_spaces WHERE user_id = ?1",
                    params![user],
                    |r| r.get(0),
                )
                .map_err(err)?;
            if old.is_some() && kept > 0 {
                return Err(
                    "Your shared data is signed with another key; use the device that has it."
                        .into(),
                );
            }
        }
        db.execute(
            "INSERT INTO gun_keys (user_id, pub, epub, set_at) VALUES (?1, ?2, ?3, ?4)
             ON CONFLICT (user_id) DO UPDATE SET pub = ?2, epub = ?3, set_at = ?4",
            params![user, pub_key, epub, now()],
        )
        .map_err(|e| match e {
            rusqlite::Error::SqliteFailure(f, _)
                if f.code == rusqlite::ErrorCode::ConstraintViolation =>
            {
                "That key belongs to another account.".to_string()
            }
            e => err(e),
        })?;
        Ok(Keys {
            pub_key: pub_key.into(),
            epub: epub.into(),
        })
    }

    /// Keep the account's whole key pair (`{pub, priv, epub, epriv}` as SEA makes it),
    /// registering its public halves as `set_gun_keys` does: the same rules, so a pair
    /// replaces the one kept only while no space is kept under it.
    pub fn keep_gun_pair(&self, user: &str, pair: &serde_json::Value) -> Result<Keys, String> {
        let field = |k: &str| pair.get(k).and_then(|v| v.as_str()).unwrap_or("");
        let (pub_key, epub) = (field("pub"), field("epub"));
        if !check_private(field("priv")) || !check_private(field("epriv")) {
            return Err("That is not a key pair.".into());
        }
        let keys = self.set_gun_keys(user, pub_key, epub)?;
        let clean = serde_json::json!({
            "pub": pub_key, "priv": field("priv"), "epub": epub, "epriv": field("epriv"),
        });
        let sealed = self.sealer.seal(&pair_seal(user), &clean.to_string())?;
        self.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE gun_keys SET pair = ?2 WHERE user_id = ?1",
                params![user, sealed],
            )
            .map_err(err)?;
        Ok(keys)
    }

    /// The account's key pair, for one of its own devices. `None` until a device kept it.
    pub fn gun_pair_of(&self, user: &str) -> Result<Option<serde_json::Value>, String> {
        let sealed: Option<String> = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT pair FROM gun_keys WHERE user_id = ?1",
                params![user],
                |r| r.get(0),
            )
            .optional()
            .map_err(err)?
            .flatten();
        let Some(sealed) = sealed else {
            return Ok(None);
        };
        let plain = self.sealer.open(&pair_seal(user), &sealed)?;
        serde_json::from_str(&plain).map(Some).map_err(err)
    }

    pub fn gun_keys_of(&self, user: &str) -> Result<Option<Keys>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT pub, epub FROM gun_keys WHERE user_id = ?1",
                params![user],
                |r| {
                    Ok(Keys {
                        pub_key: r.get(0)?,
                        epub: r.get(1)?,
                    })
                },
            )
            .optional()
            .map_err(err)
    }

    /// Someone's keys and name by their address, for sharing data with them. Only active
    /// accounts on this server that have keys; `None` otherwise, without saying which.
    pub fn gun_keys_by_email(&self, email: &str) -> Result<Option<(Keys, String)>, String> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT k.pub, k.epub, u.name FROM gun_keys k JOIN users u ON u.id = k.user_id
                 WHERE lower(u.email) = lower(?1) AND u.disabled = 0",
                params![email.trim()],
                |r| {
                    Ok((
                        Keys {
                            pub_key: r.get(0)?,
                            epub: r.get(1)?,
                        },
                        r.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(err)
    }

    /// Keep the space of app `uid` under `slug` ('' for data shared without a page). The
    /// owner must be the account's own key. Asks the super node first, so a space is only
    /// recorded once it is kept.
    pub fn keep_space(&self, user: &str, space: &Space, slug: &str) -> Result<(), String> {
        self.keep_space_as(user, space, slug, true)
    }

    /// `keep_space`; with `ready` false the space is kept but not yet the page's (migration).
    fn keep_space_as(
        &self,
        user: &str,
        space: &Space,
        slug: &str,
        ready: bool,
    ) -> Result<(), String> {
        check_uid(&space.uid)?;
        let mine = self
            .gun_keys_of(user)?
            .ok_or("Your Tinker has not made its sharing key yet.")?;
        if mine.pub_key != space.owner {
            return Err("That shared data is not signed with your key.".into());
        }
        {
            let db = self.db.lock().unwrap();
            let (n, have): (i64, i64) = db
                .query_row(
                    "SELECT COUNT(*), COALESCE(SUM(uid = ?2), 0) FROM gun_spaces WHERE user_id = ?1",
                    params![user, space.uid],
                    |r| Ok((r.get(0)?, r.get(1)?)),
                )
                .map_err(err)?;
            if have == 0 && n >= MAX_SPACES {
                return Err(format!(
                    "You can keep shared data for up to {MAX_SPACES} apps."
                ));
            }
        }
        self.gun_tell("/pin", &space.owner, &space.uid)?;
        self.db
            .lock()
            .unwrap()
            .execute(
                "INSERT INTO gun_spaces (user_id, uid, slug, pinned_at, ready) VALUES (?1, ?2, ?3, ?4, ?5)
                 ON CONFLICT (user_id, uid) DO UPDATE SET
                    slug = CASE WHEN ?3 = '' THEN gun_spaces.slug ELSE ?3 END,
                    unpinned_at = NULL,
                    ready = MAX(gun_spaces.ready, ?5)",
                params![user, space.uid, slug, now(), ready],
            )
            .map_err(err)?;
        self.gun_sweep();
        Ok(())
    }

    /// Page `slug` now shows another app's data (`except`, its uid), or none: the spaces it
    /// showed before are kept for a while, as when a page goes, and their app keeps them.
    pub fn release_page_spaces(&self, user: &str, slug: &str, except: Option<&str>) {
        let _ = self.db.lock().unwrap().execute(
            "UPDATE gun_spaces SET unpinned_at = ?4 WHERE user_id = ?1 AND slug = ?2 AND uid <> COALESCE(?3, '')
             AND unpinned_at IS NULL",
            params![user, slug, except, now()],
        );
    }

    /// The page went: keep its space for a while (`delete`: let it go now).
    pub fn space_unpublished(&self, user: &str, slug: &str, delete: bool) {
        let rows: Vec<(String, String)> = {
            let db = self.db.lock().unwrap();
            let rows = db
                .prepare(
                    "SELECT s.uid, k.pub FROM gun_spaces s JOIN gun_keys k ON k.user_id = s.user_id
                     WHERE s.user_id = ?1 AND s.slug = ?2",
                )
                .and_then(|mut st| {
                    st.query_map(params![user, slug], |r| Ok((r.get(0)?, r.get(1)?)))?
                        .collect()
                })
                .unwrap_or_default();
            if delete {
                let _ = db.execute(
                    "DELETE FROM gun_spaces WHERE user_id = ?1 AND slug = ?2",
                    params![user, slug],
                );
            } else {
                let _ = db.execute(
                    "UPDATE gun_spaces SET unpinned_at = ?3 WHERE user_id = ?1 AND slug = ?2 AND unpinned_at IS NULL",
                    params![user, slug, now()],
                );
            }
            rows
        };
        if delete {
            for (uid, owner) in rows {
                let _ = self.gun_tell("/unpin", &owner, &uid);
            }
        }
    }

    /// Stop keeping and serving every space of a person (`slug` limits it to one page):
    /// takedowns and deleted accounts. Call before their rows go.
    pub fn take_down_spaces(&self, user: &str, slug: Option<&str>) {
        let rows: Vec<(String, String)> = {
            let db = self.db.lock().unwrap();
            db.prepare(
                "SELECT s.uid, k.pub FROM gun_spaces s JOIN gun_keys k ON k.user_id = s.user_id
                 WHERE s.user_id = ?1 AND (?2 IS NULL OR s.slug = ?2)",
            )
            .and_then(|mut st| {
                st.query_map(params![user, slug], |r| Ok((r.get(0)?, r.get(1)?)))?
                    .collect()
            })
            .unwrap_or_default()
        };
        for (uid, owner) in &rows {
            let _ = self.gun_tell("/takedown", owner, uid);
        }
        let _ = self.db.lock().unwrap().execute(
            "DELETE FROM gun_spaces WHERE user_id = ?1 AND (?2 IS NULL OR slug = ?2)",
            params![user, slug],
        );
    }

    /// Move page `slug` of `user` from the old engine onto GUN, if it is still there: its rules,
    /// access code and every record go into the app's space, written by the super node as the
    /// owner (`POST /import`), each visitor's record marked as theirs. Then the space is the
    /// page's and the old rows go. Nothing to do without a super node or old rows. An account
    /// with no key yet gets one (made by the super node, kept as a device would keep it); one
    /// whose devices registered a key without handing over the pair is left for later.
    /// `publishing` is the uid of the app being published there now, if any: a page from
    /// before apps had a lasting id becomes that app's (as its answers did on the old engine).
    pub fn move_old_page(
        &self,
        user: &str,
        slug: &str,
        publishing: Option<&str>,
    ) -> Result<(), String> {
        let Some(cfg) = self.gun.as_ref() else {
            return Ok(());
        };
        // The move hands owners' private keys to the super node: never in the clear over a network.
        if !control_is_private(&cfg.control) {
            return Err("The super node's control API must be on this machine or behind https to move shared data.".into());
        }
        let page = { super::shared::old_page(&self.db.lock().unwrap(), user, slug)? };
        let Some(page) = page else { return Ok(()) };
        if page.manifest.is_empty() {
            // Shares nothing now: nothing it held can be shown anywhere.
            return super::shared::forget(&self.db.lock().unwrap(), user, Some(slug));
        }
        let pair = match self.gun_pair_of(user)? {
            Some(pair) => pair,
            None if self.gun_keys_of(user)?.is_some() => return Err(
                "Its owner's key is on their devices only: it moves once one of them is online."
                    .into(),
            ),
            None => {
                let made = self.gun_control("POST", "/pair", Some(serde_json::json!({})))?;
                self.keep_gun_pair(user, &made)?;
                made
            }
        };
        let owner = pair["pub"].as_str().unwrap_or_default().to_string();
        // Pages published before apps had a lasting id: the app publishing there now, else a
        // new id; the owner's app finds the space through the page (`GET /v1/site/me`).
        let uid = match (page.app.as_str(), publishing) {
            ("", Some(app)) => app.to_string(),
            ("", None) => format!("m{}", &super::random(12)[..24]),
            (app, _) => app.to_string(),
        };
        let space = Space {
            owner,
            uid: uid.clone(),
        };
        self.keep_space_as(user, &space, slug, false)?;
        let records = { super::shared::records(&self.db.lock().unwrap(), &page)? };
        let body = serde_json::json!({
            "pair": pair, "uid": uid, "collections": super::shared::rules(&page),
            "open": page.open, "code": page.code, "listing": records,
        });
        self.gun_control_for("POST", "/import", Some(body), Duration::from_secs(120))?;
        let db = self.db.lock().unwrap();
        db.execute(
            "UPDATE gun_spaces SET ready = 1, unpinned_at = ?3 WHERE user_id = ?1 AND uid = ?2",
            params![user, uid, page.unpublished_at],
        )
        .map_err(err)?;
        super::shared::forget(&db, user, Some(slug))
    }

    /// Tell the super node who is in group `group` now (`POST /group`): it writes the chat's
    /// rules the first time, lets in and takes out whoever differs, and drops the oldest
    /// messages past `CHAT_KEEP`. It signs as the group's owner, with the pair the server
    /// keeps for them (made now, as for moving old pages, for an owner who has none). Members
    /// without a key yet are left out until they have one (`group_chats_need`).
    pub fn sync_group_chat(&self, group: &str) -> Result<(), String> {
        let Some(cfg) = self.gun.as_ref() else {
            return Ok(());
        };
        // The owner's private key goes to the super node: never in the clear over a network.
        if !control_is_private(&cfg.control) {
            return Err("The super node's control API must be on this machine or behind https for group chats.".into());
        }
        let found: Option<(String, i64)> = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT owner_id, chat_dirty FROM user_groups WHERE id = ?1",
                params![group],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()
            .map_err(err)?;
        let Some((owner, dirty)) = found else {
            return Ok(());
        };
        let pair = match self.gun_pair_of(&owner)? {
            Some(pair) => pair,
            None if self.gun_keys_of(&owner)?.is_some() => {
                return Err("The group owner's key is on their devices only: the chat starts once one of them is online.".into())
            }
            None => {
                let made = self.gun_control("POST", "/pair", Some(serde_json::json!({})))?;
                self.keep_gun_pair(&owner, &made)?;
                made
            }
        };
        let uid = super::groups::chat_uid(group);
        let space = Space {
            owner: pair["pub"].as_str().unwrap_or_default().to_string(),
            uid: uid.clone(),
        };
        self.keep_space_as(&owner, &space, "", true)?;
        let members: Vec<serde_json::Value> = {
            let db = self.db.lock().unwrap();
            let mut st = db
                .prepare(
                    "SELECT k.pub, k.epub, u.name FROM group_members m
                     JOIN users u ON u.id = m.user_id
                     JOIN gun_keys k ON k.user_id = m.user_id
                     WHERE m.group_id = ?1 AND m.user_id <> ?2 AND u.disabled = 0",
                )
                .map_err(err)?;
            let rows = st
                .query_map(params![group, owner], |r| {
                    Ok(serde_json::json!({ "pub": r.get::<_, String>(0)?, "epub": r.get::<_, String>(1)?, "name": r.get::<_, String>(2)? }))
                })
                .map_err(err)?;
            rows.collect::<Result<_, _>>().map_err(err)?
        };
        let body =
            serde_json::json!({ "pair": pair, "uid": uid, "members": members, "keep": CHAT_KEEP });
        self.gun_control_for("POST", "/group", Some(body), Duration::from_secs(120))?;
        // Done, unless someone joined or left while it ran: then once more next time.
        self.db
            .lock()
            .unwrap()
            .execute(
                "UPDATE user_groups SET chat_dirty = 0 WHERE id = ?1 AND chat_dirty = ?2",
                params![group, dirty],
            )
            .map_err(err)?;
        Ok(())
    }

    /// `sync_group_chat` for every group whose chat has not been told of a change. Answers
    /// how many are left; one that failed is tried again next time. One run at a time.
    pub fn sync_group_chats(&self) -> usize {
        use std::sync::atomic::{AtomicBool, Ordering};
        static RUNNING: AtomicBool = AtomicBool::new(false);
        if self.gun.is_none() || RUNNING.swap(true, Ordering::SeqCst) {
            return 0;
        }
        let groups: Vec<String> = {
            let db = self.db.lock().unwrap();
            db.prepare("SELECT id FROM user_groups WHERE chat_dirty > 0")
                .and_then(|mut st| st.query_map([], |r| r.get(0))?.collect())
                .unwrap_or_default()
        };
        let mut left = 0;
        for g in &groups {
            if let Err(e) = self.sync_group_chat(g) {
                eprintln!("the chat of group {g}: {e}");
                left += 1;
            }
        }
        RUNNING.store(false, Ordering::SeqCst);
        left
    }

    /// A group went: its chat is taken down on the super node and no longer kept.
    pub(super) fn take_down_group_chat(&self, owner: &str, group: &str) {
        let uid = super::groups::chat_uid(group);
        if let Ok(Some(k)) = self.gun_keys_of(owner) {
            let _ = self.gun_tell("/takedown", &k.pub_key, &uid);
        }
        let _ = self.db.lock().unwrap().execute(
            "DELETE FROM gun_spaces WHERE user_id = ?1 AND uid = ?2",
            params![owner, uid],
        );
    }

    /// Move every page still on the old engine (`move_old_page`), and drop its tables once
    /// none is left. Answers how many are left; a page that failed is tried again next time.
    pub fn move_old_pages(&self) -> usize {
        if self.gun.is_none() {
            return 0;
        }
        let pages = super::shared::old_pages(&self.db.lock().unwrap()).unwrap_or_default();
        let mut left = 0;
        for page in &pages {
            if let Err(e) = self.move_old_page(&page.user, &page.slug, None) {
                eprintln!(
                    "moving the shared data of page {} of {}: {e}",
                    page.slug, page.user
                );
                left += 1;
            }
        }
        if left == 0 && super::shared::drop_if_empty(&self.db.lock().unwrap()) && !pages.is_empty()
        {
            eprintln!(
                "moved the shared data of {} pages onto GUN; the old engine's tables are gone",
                pages.len()
            );
        }
        left
    }

    /// `take_down_spaces` for the person with this handle (an administrator's takedown).
    pub fn take_down_handle_spaces(&self, handle: &str, slug: Option<&str>) {
        let user: Option<String> = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT user_id FROM handles WHERE handle = ?1",
                params![handle],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if let Some(user) = user {
            self.take_down_spaces(&user, slug);
        }
    }

    /// `take_down_spaces` for an account being deleted: its data goes with it.
    pub fn take_down_user_spaces(&self, email: &str) {
        let user: Option<String> = self
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT id FROM users WHERE email = ?1",
                params![email.trim().to_lowercase()],
                |r| r.get(0),
            )
            .optional()
            .ok()
            .flatten();
        if let Some(user) = user {
            self.take_down_spaces(&user, None);
        }
    }

    /// Let go of spaces unpublished more than `KEEP_UNPUBLISHED` ago.
    pub fn gun_sweep(&self) {
        let before = now() - KEEP_UNPUBLISHED;
        let rows: Vec<(String, String, String)> = {
            let db = self.db.lock().unwrap();
            db.prepare(
                "SELECT s.user_id, s.uid, k.pub FROM gun_spaces s JOIN gun_keys k ON k.user_id = s.user_id
                 WHERE s.unpinned_at < ?1",
            )
            .and_then(|mut st| st.query_map(params![before], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?.collect())
            .unwrap_or_default()
        };
        for (user, uid, owner) in rows {
            if self.gun_tell("/unpin", &owner, &uid).is_ok() {
                let _ = self.db.lock().unwrap().execute(
                    "DELETE FROM gun_spaces WHERE user_id = ?1 AND uid = ?2",
                    params![user, uid],
                );
            }
        }
    }

    /// The space a published page uses, for the site that serves it: `{owner, uid}`.
    pub fn space_of_page(&self, user: &str, slug: &str) -> Option<Space> {
        self.db
            .lock()
            .unwrap()
            .query_row(
                "SELECT k.pub, s.uid FROM gun_spaces s JOIN gun_keys k ON k.user_id = s.user_id
                 WHERE s.user_id = ?1 AND s.slug = ?2 AND s.unpinned_at IS NULL AND s.ready = 1",
                params![user, slug],
                |r| {
                    Ok(Space {
                        owner: r.get(0)?,
                        uid: r.get(1)?,
                    })
                },
            )
            .optional()
            .ok()
            .flatten()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::shared::tests::old_party;
    use crate::auth::{shared::Settings, Allow};
    use std::io::{BufRead, BufReader, Read, Write};
    use std::sync::{Arc, Mutex};

    const PUB: &str =
        "PowQqzMVPdcYScnt1bBe60WqYVt9G5_Hbu8hjuquwAs.IpTHX7GhwDKXg2bPgfWsXJwxMXUrOqSgeW4x5taZWyI";
    const PUB2: &str =
        "un258CW9n4yWnB-C7sOBRR-9A1PsFXLN9E-mSAU5_2s.IzffNpSuMxzeTuPeecaeSLDCPyVEDqh0ZH4qUEzDN70";

    /// A stand-in for the super node's control API: answers every call and remembers them.
    fn fake_node() -> (String, Arc<Mutex<Vec<String>>>) {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let calls = Arc::new(Mutex::new(Vec::new()));
        let seen = calls.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let mut r = BufReader::new(stream.try_clone().unwrap());
                let mut line = String::new();
                r.read_line(&mut line).unwrap();
                let mut len = 0;
                loop {
                    let mut h = String::new();
                    r.read_line(&mut h).unwrap();
                    if h.trim().is_empty() {
                        break;
                    }
                    if let Some(v) = h.to_ascii_lowercase().strip_prefix("content-length:") {
                        len = v.trim().parse().unwrap();
                    }
                }
                let mut body = vec![0; len];
                r.read_exact(&mut body).unwrap();
                let path = line.split_whitespace().nth(1).unwrap_or("").to_string();
                seen.lock()
                    .unwrap()
                    .push(format!("{path} {}", String::from_utf8_lossy(&body)));
                let made = pair(PUB).to_string();
                let reply = if path == "/pair" {
                    made.as_str()
                } else {
                    r#"{"ok":true,"arbiter":"the-arbiter"}"#
                };
                let mut s = stream;
                let _ = write!(s, "HTTP/1.1 200 OK\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}", reply.len());
            }
        });
        (url, calls)
    }

    fn setup() -> (Auth, String, Arc<Mutex<Vec<String>>>) {
        let (url, calls) = fake_node();
        let auth =
            Auth::in_memory(vec![], "https://x", Allow::parse("*")).with_gun(Some(GunConfig {
                relay: "wss://example.test/gun".into(),
                control: url,
                token: "t".into(),
            }));
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        auth.set_handle(&ann.id, "ann").unwrap();
        (auth, ann.id, calls)
    }

    const PAGE: &str =
        r#"<script type="application/json" id="tinker-shared">{"bookings":{}}</script>"#;

    fn settings(owner: &str) -> Settings {
        Settings {
            gun: Some(Space {
                owner: owner.into(),
                uid: "app1".into(),
            }),
        }
    }

    #[test]
    fn a_groups_chat_is_kept_and_told_who_is_in_it() {
        let (auth, ann, calls) = setup();
        let (_, bob) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        auth.set_email_verified("bob@x.co").unwrap();
        let g = auth
            .create_group(&ann, "Club", &["bob@x.co".to_string()], "")
            .unwrap()
            .group;
        let inv = auth.group_inbox(&bob.id).unwrap().invitations[0].id;
        auth.answer_group_invitation(&bob.id, inv, super::super::groups::Answer::Yes)
            .unwrap();
        // Ann has no key: the server makes her one, pins the chat and sends who is in it.
        // Bob has none yet either, so he waits.
        assert_eq!(auth.sync_group_chats(), 0);
        let uid = format!("group-{}", g.id);
        let sent = last(&calls, "/group").unwrap();
        assert_eq!(sent["uid"], uid.as_str());
        assert_eq!(sent["members"], serde_json::json!([]));
        assert!(calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("/pin ") && c.contains(&uid)));
        let detail = auth.group(&bob.id, &g.id).unwrap();
        assert_eq!(
            detail.chat.as_deref(),
            Some(format!("{PUB}/{uid}").as_str())
        );
        // Nothing changed: nothing is sent.
        let before = calls.lock().unwrap().len();
        auth.sync_group_chats();
        assert_eq!(calls.lock().unwrap().len(), before);
        // Bob's key comes: he is let in.
        auth.set_gun_keys(&bob.id, PUB2, PUB2).unwrap();
        auth.group_chats_need(&bob.id);
        auth.sync_group_chats();
        let sent = last(&calls, "/group").unwrap();
        assert_eq!(sent["members"][0]["pub"], PUB2);
        assert_eq!(sent["members"][0]["name"], "Bob");
        // He leaves: the chat is told; the group goes: its chat is taken down.
        auth.remove_from_group(&bob.id, &g.id, &bob.id).unwrap();
        auth.sync_group_chats();
        assert_eq!(
            last(&calls, "/group").unwrap()["members"],
            serde_json::json!([])
        );
        auth.delete_group(&ann, &g.id).unwrap();
        assert!(calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("/takedown ") && c.contains(&uid)));
    }

    #[test]
    fn publishing_pins_the_space_and_the_page_names_it() {
        let (auth, ann, calls) = setup();
        // No key registered yet: nothing is pinned and the page is not published.
        assert!(auth
            .publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .is_err());
        auth.set_gun_keys(&ann, PUB, PUB2).unwrap();
        // Someone else's space cannot be pinned under this account.
        assert!(auth
            .publish_page(&ann, "party", "Party", PAGE, &settings(PUB2))
            .is_err());
        auth.publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .unwrap();
        assert!(calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("/pin ") && c.contains(PUB) && c.contains("app1")));
        let page = auth.published_page("ann", "party").unwrap();
        let gun = page.gun.unwrap();
        assert_eq!(gun["owner"], PUB);
        assert_eq!(gun["uid"], "app1");
        assert_eq!(gun["relay"], "wss://example.test/gun");
        assert_eq!(gun["arbiter"], "the-arbiter");
    }

    #[test]
    fn unpublishing_keeps_the_space_a_while_and_deleting_lets_it_go() {
        let (auth, ann, calls) = setup();
        auth.set_gun_keys(&ann, PUB, PUB2).unwrap();
        auth.publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .unwrap();
        assert!(auth.unpublish_page(&ann, "party", false));
        assert!(!calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("/unpin")));
        // Still kept (for KEEP_UNPUBLISHED), so the key cannot change under it.
        assert!(auth.set_gun_keys(&ann, PUB2, PUB2).is_err());
        auth.publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .unwrap();
        assert!(auth.unpublish_page(&ann, "party", true));
        assert!(calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("/unpin ") && c.contains("app1")));
        assert!(auth.set_gun_keys(&ann, PUB2, PUB2).is_ok());
    }

    #[test]
    fn takedowns_and_deleted_accounts_take_the_data_down() {
        let (auth, ann, calls) = setup();
        auth.set_gun_keys(&ann, PUB, PUB2).unwrap();
        auth.publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .unwrap();
        assert_eq!(auth.take_down("ann", Some("party")), 1);
        assert!(calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("/takedown ") && c.contains("app1")));
        assert!(auth.space_of_page(&ann, "party").is_none());
    }

    fn pair(pub_key: &str) -> serde_json::Value {
        serde_json::json!({ "pub": pub_key, "epub": PUB2, "priv": "a".repeat(43), "epriv": "b".repeat(43) })
    }

    #[test]
    fn the_pair_is_kept_for_the_accounts_own_devices() {
        let (auth, ann, _) = setup();
        assert!(auth.gun_pair_of(&ann).unwrap().is_none());
        auth.keep_gun_pair(&ann, &pair(PUB)).unwrap();
        // Registered as with the public halves alone, and given back whole.
        assert_eq!(auth.gun_keys_of(&ann).unwrap().unwrap().pub_key, PUB);
        assert_eq!(auth.gun_pair_of(&ann).unwrap().unwrap(), pair(PUB));
        // Sealed: what the database holds is not the key.
        let stored: String = auth
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT pair FROM gun_keys WHERE user_id = ?1",
                params![ann],
                |r| r.get(0),
            )
            .unwrap();
        assert!(!stored.contains(&"a".repeat(43)));
        // Another account gets nothing of it, and cannot take it.
        let (_, bob) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        assert!(auth.gun_pair_of(&bob.id).unwrap().is_none());
        assert!(auth.keep_gun_pair(&bob.id, &pair(PUB)).is_err());
        // Not a pair at all.
        let mut bad = pair(PUB);
        bad["priv"] = "short".into();
        assert!(auth.keep_gun_pair(&ann, &bad).is_err());
        // Once data is kept under it, another pair does not replace it.
        auth.publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .unwrap();
        assert!(auth.keep_gun_pair(&ann, &pair(PUB2)).is_err());
        assert_eq!(auth.gun_pair_of(&ann).unwrap().unwrap()["pub"], PUB);
    }

    /// The body of the last call to `path` the super node got.
    fn last(calls: &Arc<Mutex<Vec<String>>>, path: &str) -> Option<serde_json::Value> {
        let calls = calls.lock().unwrap();
        let c = calls
            .iter()
            .rev()
            .find(|c| c.starts_with(&format!("{path} ")))?;
        serde_json::from_str(&c[path.len() + 1..]).ok()
    }

    #[test]
    fn old_pages_move_onto_gun_with_every_answer_and_the_old_tables_go() {
        let (auth, ann, calls) = setup();
        old_party(&auth.db.lock().unwrap(), &ann, "app1");
        auth.db.lock().unwrap()
            .execute("INSERT INTO published (user_id, slug, title, html, published_at) VALUES (?1, 'party', 'Party', ?2, 1)", params![ann, PAGE])
            .unwrap();
        // Ann never used the new sharing: the super node makes her key, kept as her devices'.
        assert_eq!(auth.move_old_pages(), 0);
        assert_eq!(auth.gun_pair_of(&ann).unwrap().unwrap()["pub"], PUB);
        let import = last(&calls, "/import").unwrap();
        assert_eq!(import["pair"]["pub"], PUB);
        assert_eq!(import["uid"], "app1");
        assert_eq!(import["code"], "sesame");
        assert_eq!(import["open"], true);
        assert_eq!(import["collections"]["bookings"]["read"], "private");
        let bookings = &import["listing"]["collections"]["bookings"]["records"];
        assert_eq!(bookings[0]["value"]["name"], "Bo");
        assert_eq!(bookings[0]["author"], "vabcdef01");
        assert!(calls
            .lock()
            .unwrap()
            .iter()
            .any(|c| c.starts_with("/pin ") && c.contains("app1")));
        // The page is on GUN now, and the old tables are gone.
        assert_eq!(
            auth.published_page("ann", "party").unwrap().gun.unwrap()["uid"],
            "app1"
        );
        assert!(!super::super::shared::has_old(&auth.db.lock().unwrap()));
        // Nothing left: a second run does nothing.
        let n = calls.lock().unwrap().len();
        assert_eq!(auth.move_old_pages(), 0);
        assert_eq!(calls.lock().unwrap().len(), n);
    }

    #[test]
    fn a_page_without_an_app_id_becomes_the_publishing_apps_or_gets_one() {
        let (auth, ann, calls) = setup();
        auth.keep_gun_pair(&ann, &pair(PUB)).unwrap();
        // Republished: the app publishing it takes its answers, as on the old engine.
        old_party(&auth.db.lock().unwrap(), &ann, "");
        auth.publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .unwrap();
        assert_eq!(last(&calls, "/import").unwrap()["uid"], "app1");
        assert_eq!(auth.space_of_page(&ann, "party").unwrap().uid, "app1");
        // Moved on its own: a new id, which the page names.
        old_party(&auth.db.lock().unwrap(), &ann, "");
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE shared_pages SET slug = 'quiz'", [])
            .unwrap();
        auth.db
            .lock()
            .unwrap()
            .execute("UPDATE shared_records SET slug = 'quiz'", [])
            .unwrap();
        assert_eq!(auth.move_old_pages(), 0);
        let uid = last(&calls, "/import").unwrap()["uid"]
            .as_str()
            .unwrap()
            .to_string();
        assert!(uid.starts_with('m') && uid.len() == 25, "{uid}");
        assert_eq!(auth.space_of_page(&ann, "quiz").unwrap().uid, uid);
    }

    /// Against a real super node: `TINKER_TEST_GUN_CONTROL` (its control API, token "dev") and
    /// `TINKER_TEST_GUN_OUT` (where to write the owner's pair and the uid, for reading the space
    /// back with GUN). `cargo test --lib real_super_node -- --ignored`.
    #[test]
    #[ignore]
    fn an_old_page_moves_into_a_real_super_node() {
        let control = std::env::var("TINKER_TEST_GUN_CONTROL").expect("TINKER_TEST_GUN_CONTROL");
        let auth =
            Auth::in_memory(vec![], "https://x", Allow::parse("*")).with_gun(Some(GunConfig {
                relay: "ws://127.0.0.1:8765/gun".into(),
                control,
                token: "dev".into(),
            }));
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        let app = format!("real{}", now());
        old_party(&auth.db.lock().unwrap(), &ann.id, &app);
        assert_eq!(auth.move_old_pages(), 0);
        let pair = auth.gun_pair_of(&ann.id).unwrap().unwrap();
        assert_eq!(
            auth.space_of_page(&ann.id, "party").unwrap().owner,
            pair["pub"].as_str().unwrap()
        );
        let out = std::env::var("TINKER_TEST_GUN_OUT").expect("TINKER_TEST_GUN_OUT");
        std::fs::write(
            out,
            serde_json::json!({ "pair": pair, "uid": app }).to_string(),
        )
        .unwrap();
    }

    #[test]
    fn another_app_published_under_the_name_leaves_the_old_data_with_its_app() {
        let (auth, ann, _) = setup();
        auth.set_gun_keys(&ann, PUB, PUB2).unwrap();
        auth.publish_page(&ann, "party", "Party", PAGE, &settings(PUB))
            .unwrap();
        let other = Settings {
            gun: Some(Space {
                owner: PUB.into(),
                uid: "app2".into(),
            }),
        };
        auth.publish_page(&ann, "party", "Party", PAGE, &other)
            .unwrap();
        assert_eq!(auth.space_of_page(&ann, "party").unwrap().uid, "app2");
        // app1's space is kept a while, as an unpublished page's.
        let gone: Option<i64> = auth
            .db
            .lock()
            .unwrap()
            .query_row(
                "SELECT unpinned_at FROM gun_spaces WHERE user_id = ?1 AND uid = 'app1'",
                params![ann],
                |r| r.get(0),
            )
            .unwrap();
        assert!(gone.is_some());
        // An app older than GUN publishes the page that shares data, without its space: refused,
        // and app2's space stays the page's.
        assert_eq!(
            auth.publish_page(&ann, "party", "Party", PAGE, &Settings::default())
                .unwrap_err(),
            crate::auth::site::UPDATE_FOR_SHARED
        );
        assert_eq!(auth.space_of_page(&ann, "party").unwrap().uid, "app2");
        // Published without shared data: no space shows.
        auth.publish_page(&ann, "party", "Party", "<p>plain</p>", &Settings::default())
            .unwrap();
        assert!(auth.space_of_page(&ann, "party").is_none());
    }

    #[test]
    fn an_account_whose_key_is_on_its_devices_only_waits() {
        let (auth, ann, calls) = setup();
        auth.set_gun_keys(&ann, PUB, PUB2).unwrap();
        old_party(&auth.db.lock().unwrap(), &ann, "app1");
        assert_eq!(auth.move_old_pages(), 1);
        assert!(last(&calls, "/import").is_none());
        assert!(super::super::shared::has_old(&auth.db.lock().unwrap()));
        // A device hands over the pair: it moves.
        auth.keep_gun_pair(&ann, &pair(PUB)).unwrap();
        assert_eq!(auth.move_old_pages(), 0);
        assert!(last(&calls, "/import").is_some());
    }

    #[test]
    fn people_are_found_by_address_only_with_keys() {
        let (auth, ann, _) = setup();
        assert!(auth.gun_keys_by_email("ann@x.co").unwrap().is_none());
        auth.set_gun_keys(&ann, PUB, PUB2).unwrap();
        let (k, name) = auth.gun_keys_by_email("ANN@x.co").unwrap().unwrap();
        assert_eq!((k.pub_key.as_str(), name.as_str()), (PUB, "Ann"));
        let (_, bob) = auth.register("bob@x.co", "longenoughpw", "Bob").unwrap();
        assert!(auth.set_gun_keys(&bob.id, PUB, PUB2).is_err()); // ann's key
    }

    #[test]
    fn owners_keys_go_to_a_super_node_on_this_machine_or_over_https_only() {
        for ok in [
            "http://127.0.0.1:8766",
            "http://localhost:8766/",
            "http://[::1]:8766",
            "https://gun.example",
        ] {
            assert!(control_is_private(ok), "{ok}");
        }
        for bad in [
            "http://10.0.0.5:8766",
            "http://gun.example",
            "http://127.0.0.1.evil.example",
            "ftp://127.0.0.1",
            "",
        ] {
            assert!(!control_is_private(bad), "{bad}");
        }
        // A server set up that way moves nothing.
        let auth =
            Auth::in_memory(vec![], "https://x", Allow::parse("*")).with_gun(Some(GunConfig {
                relay: "wss://x/gun".into(),
                control: "http://10.0.0.5:8766".into(),
                token: "t".into(),
            }));
        let (_, ann) = auth.register("ann@x.co", "longenoughpw", "Ann").unwrap();
        old_party(&auth.db.lock().unwrap(), &ann.id, "app1");
        assert!(auth
            .move_old_page(&ann.id, "party", None)
            .unwrap_err()
            .contains("https"));
    }

    #[test]
    fn keys_are_checked() {
        assert!(check_pub(PUB).is_ok());
        assert!(check_pub("short.key").is_err());
        assert!(check_pub(&PUB.replace('.', "")).is_err());
        assert!(check_uid("0f3a9c-app_1").is_ok());
        assert!(check_uid("").is_err());
        assert!(check_uid("a/b").is_err());
    }
}
