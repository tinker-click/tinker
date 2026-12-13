//! The values the library passes around (apps, versions, turns...). Shared by
//! every `Store` implementation and by the HTTP API between them.

use crate::screen::Windows;
use serde::{Deserialize, Serialize};
use std::time::{SystemTime, UNIX_EPOCH};

/// What `Store::delete_current` did.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeleteOutcome {
    pub app_id: i64,
    /// The version that was deleted (`None` for an app without recorded versions).
    pub version_id: Option<i64>,
    pub title: String,
    /// The version number that became current, or `None` when the whole app went.
    pub promoted: Option<i64>,
}

/// Everything stored for one connector, read in one go for the settings page.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
pub struct ConnectorState {
    pub id: String,
    /// `None` when the connector has never been saved.
    pub enabled: Option<bool>,
    /// `(key, value, secret)`; secret values are still sealed.
    pub values: Vec<(String, String, bool)>,
    /// Manifest hash the user approved, for plugins.
    pub approval: Option<String>,
}

/// A deleted app (`version_id` is `None`) or a deleted version of a live app.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DeletedItem {
    pub app_id: i64,
    pub version_id: Option<i64>,
    pub version: Option<i64>,
    pub title: String,
    pub prompt: String,
    pub deleted_at: i64,
    /// For a deleted app: how many versions go with it.
    pub versions: i64,
}

/// Library entry without its HTML, for ranking and for the choice list.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppSummary {
    pub id: i64,
    pub title: String,
    pub prompt: String,
    pub use_count: i64,
    pub created_at: i64,
    pub last_used_at: i64,
    /// The interface language it was created in (`en`, `de`, `fr-ca`, …), if known.
    pub language: Option<String>,
    /// Shared with the other people on the server (only meaningful there).
    #[serde(default)]
    pub public: bool,
    /// Copied from someone else's public app (/discover) rather than made here.
    #[serde(default)]
    pub downloaded: bool,
    /// The user's category for it (an id in the `categories` table); `None` is the same as "other".
    #[serde(default)]
    pub category: Option<String>,
    /// The built-in or public design system selected on its last turn; `None` for any other.
    #[serde(default)]
    pub design_system: Option<String>,
    /// Locked by its owner (App > Lock): frozen until unlocked (App > Edit).
    #[serde(default)]
    pub completed: bool,
}

/// An app someone else on the server shares (`GET /v1/public/apps`).
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct PublicApp {
    /// The owner's account id and display name.
    pub owner: String,
    pub owner_name: String,
    /// The app is yours: opening it opens the original, not a copy.
    #[serde(default)]
    pub mine: bool,
    pub id: i64,
    pub title: String,
    pub prompt: String,
    /// When the owner last used it (unix seconds).
    pub updated: i64,
    /// When the owner made it (unix seconds; 0 from an older server).
    #[serde(default)]
    pub created_at: i64,
    /// Average stars (0 when nobody has rated it) and how many people rated it.
    #[serde(default)]
    pub rating: f64,
    #[serde(default)]
    pub ratings: i64,
    /// Identifies the app's picture (not the picture): fetch it only when this differs
    /// from the copy already kept (`GET /v1/public/apps/{owner}/{id}/thumb`).
    #[serde(default)]
    pub thumb_rev: Option<String>,
    /// The picture itself, as an older server sends it in the list. A current one leaves
    /// it out (see `thumb_rev`), and the client fetches it when needed.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub thumb: Option<String>,
    /// The owner's category for it (an id in the `categories` table); none from an older server.
    #[serde(default)]
    pub category: Option<String>,
    /// The built-in or public design system selected on its last turn; none from an older server.
    #[serde(default)]
    pub design_system: Option<String>,
    /// What the owner wrote about it as they made it public; shown whether or not the
    /// requests are. None when they wrote nothing, or from an older server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub description: Option<String>,
}

/// A public app as the library has it, whoever asks (`SqliteStore::public_listing`):
/// what is shown of it depends on who asks, so that is left to the server.
#[derive(Clone, Debug)]
pub struct PublicListed {
    pub owner: String,
    pub id: i64,
    pub title: String,
    pub prompt: String,
    pub created_at: i64,
    pub last_used_at: i64,
    pub category: Option<String>,
    pub design_system: Option<String>,
    pub anon_readable: bool,
    pub prompts_public: bool,
    pub thumb_rev: Option<String>,
    pub description: Option<String>,
}

/// Why a completed app was not changed (`AppSummary::completed`). The interfaces know
/// this text and show it in their own language (`err.app_completed`).
pub const APP_COMPLETED: &str =
    "This app is marked completed. Mark it editable to change it.";

/// The most characters an app's gallery description keeps.
pub const DESCRIPTION_MAX: usize = 500;

/// Which public apps to show, and how many (`GET /v1/public/apps`). Empty fields ask for all.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct PublicQuery {
    /// How many, at most `PUBLIC_PAGE_MAX`. Without it the server answers the whole list,
    /// as it always did, for the apps that do not ask for pages yet.
    pub limit: Option<usize>,
    /// Where to go on from: the `next` of the page before.
    pub cursor: Option<String>,
    /// Every word must appear in the name, the request or the owner's name.
    pub q: String,
    pub category: String,
    /// `ds:` and the name of a design system, or `none` for the apps without one.
    pub design: String,
    /// One person's apps: their account id.
    pub owner: String,
    /// `recent` (the default), `rating`, `ratings` or `name`.
    pub sort: String,
    pub hide_mine: bool,
}

/// The most apps one page of the gallery holds.
pub const PUBLIC_PAGE_MAX: usize = 100;

/// One page of the public apps.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct PublicPage {
    pub apps: Vec<PublicApp>,
    /// Where the next page starts; `None` on the last one.
    pub next: Option<String>,
    /// How many apps the query matches.
    pub total: usize,
    /// How many public apps the person asking can see, whatever the query.
    pub all: usize,
    /// How many of those are theirs.
    pub mine: usize,
    /// The design systems those apps use, by name.
    pub designs: Vec<String>,
}

impl PublicQuery {
    /// The words of `q`, in lower case, for `text_fits`.
    pub fn words(&self) -> Vec<String> {
        self.q.split_whitespace().map(str::to_lowercase).collect()
    }

    /// Every word is in `text` (in lower case).
    pub fn text_fits(words: &[String], text: &str) -> bool {
        words.iter().all(|w| text.contains(w.as_str()))
    }

    /// Everything but `q`. `known`: the categories there are; any other counts as "other".
    pub fn keeps(&self, a: &PublicApp, known: &[String]) -> bool {
        if self.hide_mine && a.mine {
            return false;
        }
        if !self.owner.is_empty() && a.owner != self.owner {
            return false;
        }
        if !self.category.is_empty() {
            let category = a
                .category
                .as_deref()
                .filter(|c| known.is_empty() || known.iter().any(|k| k == c))
                .unwrap_or("other");
            if category != self.category {
                return false;
            }
        }
        match (self.design.as_str(), a.design_system.as_deref()) {
            ("", _) | ("none", None) => true,
            ("none", Some(_)) | (_, None) => false,
            (wanted, Some(name)) => wanted.strip_prefix("ds:") == Some(name),
        }
    }

    /// The order of `sort`; apps that tie stay in one order, so pages do not overlap.
    pub fn compare(&self, a: &PublicApp, b: &PublicApp) -> std::cmp::Ordering {
        let by_rating = |a: &PublicApp, b: &PublicApp| b.rating.total_cmp(&a.rating);
        let by_ratings = |a: &PublicApp, b: &PublicApp| b.ratings.cmp(&a.ratings);
        let by_updated = |a: &PublicApp, b: &PublicApp| b.updated.cmp(&a.updated);
        match self.sort.as_str() {
            "rating" => by_rating(a, b)
                .then(by_ratings(a, b))
                .then(by_updated(a, b)),
            "ratings" => by_ratings(a, b).then(by_rating(a, b)),
            "name" => a
                .title
                .chars()
                .flat_map(char::to_lowercase)
                .cmp(b.title.chars().flat_map(char::to_lowercase)),
            _ => by_updated(a, b),
        }
        .then_with(|| a.owner.cmp(&b.owner))
        .then(a.id.cmp(&b.id))
    }

    /// How many to skip and to take, from `cursor` and `limit`.
    pub fn window(&self) -> (usize, usize) {
        let skip = self
            .cursor
            .as_deref()
            .and_then(|c| c.parse().ok())
            .unwrap_or(0);
        let take = self
            .limit
            .unwrap_or(PUBLIC_PAGE_MAX)
            .clamp(1, PUBLIC_PAGE_MAX);
        (skip, take)
    }

    /// The page of a whole list: what a client does itself with a server from before pages.
    pub fn page_of(&self, list: Vec<PublicApp>) -> PublicPage {
        let (all, mine) = (list.len(), list.iter().filter(|a| a.mine).count());
        let mut designs: Vec<String> = list
            .iter()
            .filter_map(|a| a.design_system.clone())
            .collect();
        designs.sort();
        designs.dedup();
        let words = self.words();
        let mut shown: Vec<PublicApp> = list
            .into_iter()
            .filter(|a| {
                self.keeps(a, &[])
                    && Self::text_fits(
                        &words,
                        &format!("{} {} {}", a.title, a.prompt, a.owner_name).to_lowercase(),
                    )
            })
            .collect();
        shown.sort_by(|a, b| self.compare(a, b));
        let total = shown.len();
        let (skip, take) = self.window();
        let apps: Vec<PublicApp> = shown.into_iter().skip(skip).take(take).collect();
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
}

/// Which of your own apps to show (My Apps). Empty fields ask for all.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default)]
pub struct AppsQuery {
    /// How many, at most `APPS_PAGE_MAX`.
    pub limit: Option<usize>,
    pub offset: usize,
    /// Every word must appear in the name or in the requests that made it.
    pub q: String,
    /// `other` includes the apps without one, or with one no longer known.
    pub category: String,
    /// `mine` or `downloaded`.
    pub kind: String,
    /// `recent` (the default), `used`, `newest` or `name`.
    pub sort: String,
}

/// The most apps one page of My Apps holds.
pub const APPS_PAGE_MAX: usize = 1000;

/// One page of your apps: made here first, then the ones copied, each with only its first request.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct AppsPage {
    pub apps: Vec<AppSummary>,
    /// The `offset` of the next page; `None` on the last one.
    pub next: Option<usize>,
    /// How many apps the query matches.
    pub total: usize,
    /// How many apps there are, whatever the query.
    pub all: usize,
}

impl AppsQuery {
    pub fn take(&self) -> usize {
        self.limit.unwrap_or(APPS_PAGE_MAX).clamp(1, APPS_PAGE_MAX)
    }

    /// The page of a whole list: what a client does itself with a server from before pages.
    pub fn page_of(&self, list: Vec<AppSummary>, known: &[String]) -> AppsPage {
        let all = list.len();
        let words: Vec<String> = self.q.split_whitespace().map(str::to_lowercase).collect();
        let mut shown: Vec<AppSummary> = list
            .into_iter()
            .filter(|a| {
                let category = a
                    .category
                    .as_deref()
                    .filter(|c| known.is_empty() || known.iter().any(|k| k == c))
                    .unwrap_or("other");
                let text = format!("{} {}", a.title, a.prompt).to_lowercase();
                (self.category.is_empty() || category == self.category)
                    && (self.kind != "mine" || !a.downloaded)
                    && (self.kind != "downloaded" || a.downloaded)
                    && words.iter().all(|w| text.contains(w.as_str()))
            })
            .collect();
        shown.sort_by(|a, b| {
            a.downloaded
                .cmp(&b.downloaded)
                .then_with(|| match self.sort.as_str() {
                    "used" => b
                        .use_count
                        .cmp(&a.use_count)
                        .then(b.last_used_at.cmp(&a.last_used_at)),
                    "newest" => b.created_at.cmp(&a.created_at),
                    "name" => a
                        .title
                        .chars()
                        .flat_map(char::to_lowercase)
                        .cmp(b.title.chars().flat_map(char::to_lowercase)),
                    _ => b.last_used_at.cmp(&a.last_used_at),
                })
                .then(b.id.cmp(&a.id))
        });
        let total = shown.len();
        let apps: Vec<AppSummary> = shown
            .into_iter()
            .skip(self.offset)
            .take(self.take())
            .map(|mut a| {
                if let Some((first, _)) = a.prompt.split_once(" → ") {
                    a.prompt = first.to_string();
                }
                a
            })
            .collect();
        let next = (self.offset + apps.len() < total).then_some(self.offset + apps.len());
        AppsPage {
            apps,
            next,
            total,
            all,
        }
    }
}

/// One person's rating of a public app, with their comment.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct AppRating {
    pub user_name: String,
    pub stars: i64,
    #[serde(default)]
    pub comment: String,
    pub updated: i64,
    /// It is yours.
    #[serde(default)]
    pub mine: bool,
}

/// One saved state of an app, without its HTML.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionSummary {
    pub id: i64,
    pub version: i64,
    pub kind: String,
    pub request: String,
    pub title: String,
    pub html_bytes: i64,
    pub lines_added: i64,
    pub lines_removed: i64,
    pub provider: String,
    pub model: String,
    pub restored_from: Option<i64>,
    pub created_at: i64,
    /// True for the newest version, which is the app as it stands.
    pub current: bool,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionList {
    pub app_id: i64,
    pub title: String,
    pub prompt: String,
    pub versions: Vec<VersionSummary>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct VersionDiff {
    pub version: i64,
    /// The version compared against; `None` for the first one.
    pub against: Option<i64>,
    pub lines: Vec<crate::diff::Line>,
}

/// An earlier request and the follow-ups asked after it in the same
/// conversation, in the order they were asked (`/prompts-show`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct PromptThread {
    pub text: String,
    pub follow_ups: Vec<String>,
    /// What the latest turn of each of these prompts (by text) cost; prompts
    /// with no recorded turn are left out.
    #[serde(default)]
    pub costs: std::collections::BTreeMap<String, PromptCost>,
}

/// How long a request's turn took (wall clock), the tokens it used
/// (input, output and cache reads and writes together) and the model that
/// answered (none for a turn served from the library).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct PromptCost {
    pub ms: i64,
    pub tokens: i64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Ranked {
    #[serde(flatten)]
    pub app: AppSummary,
    pub score: f32,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct CachedApp {
    pub id: i64,
    pub title: String,
    pub html: String,
    /// The extra windows saved with it (see `screen.rs`).
    pub windows: Windows,
}

/// Token counts of one turn.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct TokenUsage {
    pub input: u64,
    pub output: u64,
    pub cache_read: u64,
    pub cache_write: u64,
}

impl TokenUsage {
    pub fn add(&mut self, other: TokenUsage) {
        self.input += other.input;
        self.output += other.output;
        self.cache_read += other.cache_read;
        self.cache_write += other.cache_write;
    }
}

/// What one turn cost: timings, model calls and tokens.
#[derive(Clone, Debug, Default, Serialize, Deserialize)]
pub struct TurnRecord {
    pub prompt_id: Option<i64>,
    pub app_id: Option<i64>,
    pub provider: String,
    pub model: String,
    pub effort: String,
    pub from_library: bool,
    pub fresh: bool,
    pub outcome: String,
    pub started_at: i64,
    pub duration_ms: i64,
    pub wait_ms: i64,
    pub lookup_ms: i64,
    pub first_token_ms: Option<i64>,
    pub steps: i64,
    pub tool_calls: i64,
    pub renders: i64,
    pub html_bytes: i64,
    pub usage: TokenUsage,
    /// The system prompt the model got: its id in the prompt library
    /// (`compact`, `scholar`, `p-…`). None for a turn without a model call.
    #[serde(default)]
    pub system_prompt: Option<String>,
    /// The marked sections of that prompt the request got (see `tinker_core::guide`).
    #[serde(default)]
    pub prompt_sections: Vec<String>,
    /// The first 16 hex digits of the SHA-256 of the prompt's text as it was
    /// (before it was cut down), so edited copies can be told apart.
    #[serde(default)]
    pub prompt_hash: Option<String>,
    /// Marked sections left out although the model called one of their tools:
    /// their `when` words missed what the request needed.
    #[serde(default)]
    pub prompt_misses: Vec<String>,
    /// On the first turn of a conversation, the tools offered that the model
    /// did not call. None on later turns.
    #[serde(default)]
    pub tools_unused: Option<Vec<String>>,
    /// The tools offered to the model. None for a turn without a model call.
    #[serde(default)]
    pub tools_offered: Option<Vec<String>>,
    /// The tools the model called, each once, in the order it first called them.
    /// None for a turn without a model call.
    #[serde(default)]
    pub tools_called: Option<Vec<String>>,
    /// The tools added during the turn because the model asked for them
    /// (`request_tools`, `find_tools`), in order. None for a turn without a model call.
    #[serde(default)]
    pub tools_granted: Option<Vec<String>>,
    /// Every call of the turn asking for tools (`request_tools`, `find_tools`),
    /// in order: what it asked, how it ended and why, and what was added (see
    /// `tinker_core::grants::Grants::requests`). None for a turn without a model call.
    #[serde(default)]
    pub tool_requests: Option<Vec<serde_json::Value>>,
}

pub fn now() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0)
}

pub use tinker_core::library::clean_title;

/// Lowercase, collapse whitespace, strip surrounding punctuation.
pub fn normalize(s: &str) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .to_lowercase()
        .trim_matches(|c: char| !c.is_alphanumeric())
        .to_string()
}

/// An app someone sent you (Share > Send to…), waiting in your inbox. It is not in
/// your library until you accept it.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxItem {
    pub id: i64,
    pub from_name: String,
    pub from_email: String,
    pub title: String,
    pub prompt: String,
    /// What the sender wrote with it; may be empty.
    #[serde(default)]
    pub note: String,
    pub sent_at: i64,
    /// The app's picture (an image data URL), when it has one.
    #[serde(default)]
    pub thumb: Option<String>,
    /// The sender's data space on GUN, `<owner>/<uid>`, when they shared the app's data
    /// with the receiver: the accepted copy reads and writes it as a member.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub gun: Option<String>,
}

/// A group you are in (Groups > My groups…).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupSummary {
    pub id: String,
    pub name: String,
    pub owner_name: String,
    pub owner_email: String,
    /// Yours in it: `owner` or `member`.
    pub role: String,
    pub members: i64,
    /// Join requests waiting for an answer; only the owner sees them, 0 for members.
    #[serde(default)]
    pub requests: i64,
    pub created_at: i64,
}

/// Someone in a group. Only the group's members see these.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupMember {
    pub id: String,
    pub name: String,
    pub email: String,
    pub role: String,
    pub joined_at: i64,
}

/// An invitation the owner sent that has not been answered yet.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupPendingInvite {
    pub id: i64,
    pub email: String,
    pub sent_at: i64,
    /// No one with this address uses the server yet.
    pub external: bool,
}

/// One group, with who is in it. `invites` is filled for the owner only.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupDetail {
    #[serde(flatten)]
    pub group: GroupSummary,
    pub members: Vec<GroupMember>,
    #[serde(default)]
    pub invites: Vec<GroupPendingInvite>,
    /// The group's chat on GUN, `<owner pub>/<uid>`; none while the server keeps no shared
    /// data or the owner has no key yet.
    #[serde(default)]
    pub chat: Option<String>,
}

/// What became of one address of an invitation.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupInviteOutcome {
    pub email: String,
    /// `invited` (they use this server); for an address no one uses yet, where the
    /// invitation waits for an account with it: `emailed` (they were sent an email on how
    /// to join), `no_mail` (the server sends no email: tell them yourself), `not_emailed`
    /// (past your daily email limit, or sending failed); `member` (already in), `already`
    /// (invited before), `full` (too many invitations waiting), `yourself`, or `invalid`.
    pub outcome: String,
}

/// A new group and what became of each address it was sent to.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupCreated {
    pub group: GroupSummary,
    pub invites: Vec<GroupInviteOutcome>,
}

/// An invitation to join a group, waiting in your inbox.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupInvitation {
    pub id: i64,
    pub group_id: String,
    pub group_name: String,
    pub from_name: String,
    pub from_email: String,
    #[serde(default)]
    pub message: String,
    pub sent_at: i64,
}

/// Someone asking to join one of your groups.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupJoinRequest {
    pub id: i64,
    pub group_id: String,
    pub group_name: String,
    pub from_name: String,
    pub from_email: String,
    #[serde(default)]
    pub note: String,
    pub sent_at: i64,
}

/// What waits for your answer about groups.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupInbox {
    pub invitations: Vec<GroupInvitation>,
    pub requests: Vec<GroupJoinRequest>,
}

/// An app a member shared into a group's gallery. It is the member's own app, as it is
/// now in their library; opening it copies it into yours.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct GroupApp {
    pub owner_id: String,
    pub owner_name: String,
    pub app_id: i64,
    pub title: String,
    #[serde(default)]
    pub description: String,
    pub shared_at: i64,
    /// You shared it.
    #[serde(default)]
    pub mine: bool,
}

/// Someone you blocked: nothing of theirs reaches you.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct BlockedPerson {
    pub id: String,
    pub name: String,
    pub email: String,
    pub at: i64,
}

/// One inbox item with the app itself, to copy into the library on accepting.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct InboxApp {
    #[serde(flatten)]
    pub item: InboxItem,
    pub html: String,
    #[serde(default)]
    pub windows: Windows,
}
