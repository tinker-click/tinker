//! The public apps of everyone on the server, kept in memory so that listing them costs
//! one query a minute instead of a walk over the library for each request.
//!
//! A change someone makes through this server shows at once: `touched` marks their apps
//! and the next reader reads those again. What this process cannot see (another server
//! process on the same file, `tinker-cli` disabling an account or renaming it) shows when
//! the list is read again in full, at most `MAX_AGE` later.

use crate::{auth::Auth, Libraries};
use serde_json::Value;
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};
use tenkts_store::{api::AuthUser, PublicApp, PublicListed, PublicPage, PublicQuery};

const MAX_AGE: Duration = Duration::from_secs(60);

/// One public app, whoever asks. `app.prompt` is the owner's: see `show`.
struct Row {
    app: PublicApp,
    anon_readable: bool,
    prompts_public: bool,
    /// The name and the owner's name in lower case, for the query's words.
    text: String,
    /// The request in lower case. Only searched when the person asking may see it.
    prompt_text: String,
}

#[derive(Default)]
struct List {
    rows: Vec<Arc<Row>>,
    /// Where each app is in `rows`.
    index: HashMap<(String, i64), usize>,
    categories: Vec<String>,
}

#[derive(Default)]
struct State {
    list: Arc<List>,
    built: Option<Instant>,
}

#[derive(Default)]
pub struct Gallery {
    state: Mutex<State>,
    /// Whose apps changed since the list was last brought up to date.
    touched: Mutex<HashSet<String>>,
    /// The themes and design systems people made public, by the setting they are kept in.
    shared: Mutex<HashMap<&'static str, SharedState>>,
}

/// What people can make public from a list kept in one of their settings.
pub struct SharedKind {
    /// The setting (`meta` entry) that holds the list.
    pub key: &'static str,
    /// What the id of an entry of the list starts with.
    prefix: &'static str,
    /// What of an entry others get to see.
    fields: &'static [&'static str],
    /// The large field: lists can leave it out, and `<field>_rev` says when it changed.
    pub heavy: &'static str,
}

pub const THEMES: &SharedKind = &SharedKind {
    key: "custom_themes",
    prefix: "custom-",
    fields: &[
        "name",
        "about",
        "light",
        "dark",
        "font",
        "display_font",
        "mono_font",
        "radius",
        "shadow",
        "logo_opacity",
        "swatch",
        "logo",
    ],
    heavy: "logo",
};

pub const DESIGN_SYSTEMS: &SharedKind = &SharedKind {
    key: "design_systems",
    prefix: "ds-",
    fields: &["name", "about", "source", "colors", "fonts", "guide"],
    heavy: "guide",
};

/// One public entry: `owner` is its owner's account, `entry` what others get to see.
pub struct SharedEntry {
    pub owner: String,
    pub entry: Value,
}

#[derive(Default)]
struct SharedState {
    list: Arc<Vec<SharedEntry>>,
    built: Option<Instant>,
    changed: bool,
}

/// A short, stable stand-in for an account id in public theme ids (FNV-1a).
fn owner_hash(id: &str) -> String {
    let mut h: u64 = 0xcbf29ce484222325;
    for b in id.bytes() {
        h = (h ^ b as u64).wrapping_mul(0x100000001b3);
    }
    format!("{:010x}", h & 0xff_ffff_ffff)
}

fn row(
    a: PublicListed,
    owner: &AuthUser,
    ratings: &HashMap<(String, i64), (f64, i64)>,
) -> Arc<Row> {
    let (stars, votes) = ratings
        .get(&(a.owner.clone(), a.id))
        .copied()
        .unwrap_or((0.0, 0));
    // Empty for an old account without a name: never the address instead.
    let owner_name = owner.name.clone();
    Arc::new(Row {
        // The description is the owner's to show: searched whoever asks.
        text: format!(
            "{} {} {}",
            a.title,
            owner_name,
            a.description.as_deref().unwrap_or_default()
        )
        .to_lowercase(),
        prompt_text: a.prompt.to_lowercase(),
        anon_readable: a.anon_readable,
        prompts_public: a.prompts_public,
        app: PublicApp {
            owner: a.owner,
            owner_name,
            mine: false,
            id: a.id,
            title: a.title,
            prompt: a.prompt,
            updated: a.last_used_at,
            created_at: a.created_at,
            rating: (stars * 10.0).round() / 10.0,
            ratings: votes,
            thumb_rev: a.thumb_rev,
            thumb: None,
            category: a.category,
            design_system: a.design_system,
            description: a.description,
        },
    })
}

impl List {
    fn new(rows: Vec<Arc<Row>>, categories: Vec<String>) -> Self {
        let index = rows
            .iter()
            .enumerate()
            .map(|(i, r)| ((r.app.owner.clone(), r.app.id), i))
            .collect();
        List {
            rows,
            index,
            categories,
        }
    }
}

/// Who is asking, and what that lets them see.
pub struct Viewer {
    me: Option<String>,
    ratings_on: bool,
}

impl Viewer {
    pub fn new(me: Option<&AuthUser>, ratings_on: bool) -> Self {
        Viewer {
            me: me.map(|u| u.id.clone()),
            ratings_on,
        }
    }

    fn sees(&self, r: &Row) -> bool {
        self.me.is_some() || r.anon_readable
    }

    fn owns(&self, r: &Row) -> bool {
        self.me.as_deref() == Some(r.app.owner.as_str())
    }

    /// The requests that made it are the owner's to share: empty unless they chose to.
    fn sees_prompt(&self, r: &Row) -> bool {
        self.owns(r) || r.prompts_public
    }

    fn show(&self, r: &Row) -> PublicApp {
        let mut a = r.app.clone();
        a.mine = self.owns(r);
        if !self.sees_prompt(r) {
            a.prompt.clear();
        }
        if !self.ratings_on {
            (a.rating, a.ratings) = (0.0, 0);
        }
        a
    }
}

impl Gallery {
    /// Someone changed the setting `key`: if it holds what people share, read it again.
    pub fn setting_changed(&self, key: &str) {
        if let Some(s) = self.shared.lock().unwrap().get_mut(key) {
            s.changed = true;
        }
    }

    /// What everyone made public of this kind, by name, with the owner's name and an id of its own.
    pub fn shared(
        &self,
        auth: &Auth,
        libraries: &Libraries,
        kind: &'static SharedKind,
    ) -> Arc<Vec<SharedEntry>> {
        let mut all = self.shared.lock().unwrap();
        let state = all.entry(kind.key).or_default();
        if state.changed || state.built.map_or(true, |t| t.elapsed() >= MAX_AGE) {
            match Self::read_shared(auth, libraries, kind) {
                Ok(list) => {
                    state.list = Arc::new(list);
                    state.built = Some(Instant::now());
                    state.changed = false;
                }
                Err(e) => {
                    crate::report_server_error(
                        "server",
                        &format!("cannot list {}: {e}", kind.key),
                        "gallery",
                    );
                }
            }
        }
        state.list.clone()
    }

    fn read_shared(
        auth: &Auth,
        libraries: &Libraries,
        kind: &SharedKind,
    ) -> tenkts_store::db::Result<Vec<SharedEntry>> {
        let users: HashMap<String, AuthUser> = auth
            .active_users()
            .into_iter()
            .map(|u| (u.id.clone(), u))
            .collect();
        let mut out = Vec::new();
        for (id, raw) in libraries.everyone().meta_of_everyone(kind.key)? {
            let Some(owner) = users.get(&id) else {
                continue;
            };
            let entries: Vec<Value> = serde_json::from_str(&raw).unwrap_or_default();
            for t in entries.iter().filter(|t| t["public"] == true) {
                let Some(slug) = t["id"].as_str().and_then(|id| id.strip_prefix(kind.prefix))
                else {
                    continue;
                };
                let mut entry = serde_json::Map::new();
                for field in kind.fields {
                    if !t[*field].is_null() {
                        entry.insert((*field).into(), t[*field].clone());
                    }
                }
                entry.insert(
                    "id".into(),
                    format!("public-{}-{slug}", owner_hash(&owner.id)).into(),
                );
                entry.insert("owner_name".into(), owner.name.clone().into());
                if let Some(heavy) = t[kind.heavy].as_str() {
                    entry.insert(format!("{}_rev", kind.heavy), owner_hash(heavy).into());
                }
                out.push(SharedEntry {
                    owner: id.clone(),
                    entry: Value::Object(entry),
                });
            }
        }
        out.sort_by(|a, b| a.entry["name"].as_str().cmp(&b.entry["name"].as_str()));
        Ok(out)
    }

    /// The apps of `owner` changed.
    pub fn touched(&self, owner: &str) {
        self.touched.lock().unwrap().insert(owner.to_string());
    }

    /// The list, brought up to date.
    fn list(&self, auth: &Auth, libraries: &Libraries) -> Arc<List> {
        let mut state = self.state.lock().unwrap();
        let touched: Vec<String> = self.touched.lock().unwrap().drain().collect();
        let stale = state.built.map_or(true, |t| t.elapsed() >= MAX_AGE);
        if stale {
            match Self::read_all(auth, libraries) {
                Ok(list) => {
                    state.list = Arc::new(list);
                    state.built = Some(Instant::now());
                }
                Err(e) => {
                    crate::report_server_error(
                        "server",
                        &format!("cannot list the public apps: {e}"),
                        "gallery",
                    );
                }
            }
        } else if !touched.is_empty() {
            state.list = Arc::new(Self::read_touched(&state.list, &touched, auth, libraries));
        }
        state.list.clone()
    }

    fn read_all(auth: &Auth, libraries: &Libraries) -> tenkts_store::db::Result<List> {
        let everyone = libraries.everyone();
        let users: HashMap<String, AuthUser> = auth
            .active_users()
            .into_iter()
            .map(|u| (u.id.clone(), u))
            .collect();
        let ratings = auth.rating_summaries(None);
        let rows = everyone
            .public_listing(None)?
            .into_iter()
            .filter_map(|a| {
                let owner = users.get(&a.owner)?;
                Some(row(a, owner, &ratings))
            })
            .collect();
        Ok(List::new(rows, everyone.categories().unwrap_or_default()))
    }

    /// The list with the apps of the people in `touched` read again. Someone whose apps
    /// cannot be read keeps the ones already listed, until the next full read.
    fn read_touched(old: &List, touched: &[String], auth: &Auth, libraries: &Libraries) -> List {
        let everyone = libraries.everyone();
        let mut fresh = Vec::new();
        let mut gone: HashSet<&str> = HashSet::new();
        for id in touched {
            let Ok(listed) = everyone.public_listing(Some(id)) else {
                continue;
            };
            gone.insert(id);
            let Some(owner) = auth.active_user(id) else {
                continue;
            };
            let ratings = auth.rating_summaries(Some(id));
            fresh.extend(listed.into_iter().map(|a| row(a, &owner, &ratings)));
        }
        let mut rows: Vec<Arc<Row>> = old
            .rows
            .iter()
            .filter(|r| !gone.contains(r.app.owner.as_str()))
            .cloned()
            .collect();
        rows.append(&mut fresh);
        List::new(rows, old.categories.clone())
    }

    /// Every app the viewer can see, the most recently used first: what the server answers
    /// to the apps that do not ask for pages yet.
    pub fn whole(&self, auth: &Auth, libraries: &Libraries, viewer: &Viewer) -> Vec<PublicApp> {
        let list = self.list(auth, libraries);
        let mut out: Vec<PublicApp> = list
            .rows
            .iter()
            .filter(|r| viewer.sees(r))
            .map(|r| viewer.show(r))
            .collect();
        out.sort_by_key(|a| std::cmp::Reverse(a.updated));
        out
    }

    /// One page for the viewer.
    pub fn page(
        &self,
        auth: &Auth,
        libraries: &Libraries,
        viewer: &Viewer,
        query: &PublicQuery,
    ) -> PublicPage {
        let list = self.list(auth, libraries);
        let mut query = query.clone();
        // Without ratings, the orders by stars mean nothing (and must not give them away).
        if !viewer.ratings_on && matches!(query.sort.as_str(), "rating" | "ratings") {
            query.sort.clear();
        }
        let words = query.words();
        let (mut all, mut mine) = (0, 0);
        let mut designs: Vec<String> = Vec::new();
        let mut shown: Vec<&Row> = Vec::new();
        let mut seen_designs: HashSet<&str> = HashSet::new();
        for r in list.rows.iter().map(Arc::as_ref).filter(|r| viewer.sees(r)) {
            all += 1;
            let own = viewer.owns(r);
            mine += own as usize;
            if let Some(d) = r.app.design_system.as_deref() {
                if seen_designs.insert(d) {
                    designs.push(d.to_string());
                }
            }
            if query.hide_mine && own {
                continue;
            }
            let fits = words.iter().all(|w| {
                r.text.contains(w.as_str())
                    || (viewer.sees_prompt(r) && r.prompt_text.contains(w.as_str()))
            });
            if fits && query.keeps(&r.app, &list.categories) {
                shown.push(r);
            }
        }
        designs.sort();
        shown.sort_by(|a, b| query.compare(&a.app, &b.app));
        let total = shown.len();
        let (skip, take) = query.window();
        let apps: Vec<PublicApp> = shown
            .iter()
            .skip(skip)
            .take(take)
            .map(|r| viewer.show(r))
            .collect();
        let next = (skip + apps.len() < total).then(|| (skip + apps.len()).to_string());
        PublicPage {
            apps,
            next,
            total,
            all,
            mine,
            designs,
        }
    }

    /// One app, as the viewer sees it; `None` when it is private, gone, or not for them.
    pub fn one(
        &self,
        auth: &Auth,
        libraries: &Libraries,
        viewer: &Viewer,
        owner: &str,
        id: i64,
    ) -> Option<PublicApp> {
        let list = self.list(auth, libraries);
        let r = list.rows.get(*list.index.get(&(owner.to_string(), id))?)?;
        viewer.sees(r).then(|| viewer.show(r))
    }
}
