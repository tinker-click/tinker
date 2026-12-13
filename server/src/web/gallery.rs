//! The gallery of apps people have made public, with accounts on the node
//! (`TENKTS_WEB_ACCOUNTS=node`): it is the node's gallery, read through each browser's own
//! session there, as the desktop's `commands/public.rs` reads it.

use super::{host, Browser, Web};
use serde_json::{json, Value};
use std::sync::Arc;
use tenkts_store::{ApiStore, PublicQuery};

/// The browser's session on the node; `signed_out` (which the page acts on) without one.
pub(super) fn node(browser: &Browser) -> Result<Arc<ApiStore>, String> {
    if browser.store().is_err() {
        return Err("signed_out".into());
    }
    browser
        .node()
        .ok_or_else(|| "There is no gallery in this version of Tinker for the web.".into())
}

/// Run a blocking call on the node off the async threads.
async fn on_node<T, F>(node: Arc<ApiStore>, f: F) -> Result<Value, String>
where
    T: serde::Serialize + Send + 'static,
    F: FnOnce(&ApiStore) -> anyhow::Result<T> + Send + 'static,
{
    let out = tokio::task::spawn_blocking(move || f(&node))
        .await
        .map_err(|e| e.to_string())?
        .map_err(|e| e.to_string())?;
    serde_json::to_value(out).map_err(|e| e.to_string())
}

fn owner_id(args: &Value) -> Result<(String, i64), String> {
    let owner = args["owner"].as_str().ok_or("no owner")?.to_string();
    let id = args["id"].as_i64().ok_or("no app id")?;
    Ok((owner, id))
}

/// `/discover`: one page of the public apps, and whether the node has ratings on.
pub(super) async fn list(node: Arc<ApiStore>, args: &Value) -> Result<Value, String> {
    let query: PublicQuery =
        serde_json::from_value(args["query"].clone()).map_err(|e| format!("bad query: {e}"))?;
    let ratings = node.ratings_enabled();
    let mut page = on_node(node, move |n| n.public_page(&query)).await?;
    page["ratings"] = json!(ratings);
    Ok(page)
}

/// The picture of a public app.
pub(super) async fn thumb(node: Arc<ApiStore>, args: &Value) -> Result<Value, String> {
    let (owner, id) = owner_id(args)?;
    on_node(node, move |n| n.public_thumb(&owner, id)).await
}

/// The stars and comments on a public app; none when the node has ratings off.
pub(super) async fn ratings(node: Arc<ApiStore>, args: &Value) -> Result<Value, String> {
    if !node.ratings_enabled() {
        return Ok(json!([]));
    }
    let (owner, id) = owner_id(args)?;
    on_node(node, move |n| n.app_ratings(&owner, id)).await
}

/// Rate a public app 1 to 5 stars, or withdraw the rating with 0.
pub(super) async fn rate(node: Arc<ApiStore>, args: &Value) -> Result<Value, String> {
    if !node.ratings_enabled() {
        return Err("Ratings are turned off on this server.".into());
    }
    let (owner, id) = owner_id(args)?;
    let stars = args["stars"].as_i64().unwrap_or(0);
    let comment = args["comment"].as_str().unwrap_or_default().to_string();
    on_node(node, move |n| {
        if stars == 0 {
            n.unrate_app(&owner, id)
        } else {
            n.rate_app(&owner, id, stars, &comment)
        }
    })
    .await
    .map(|_| Value::Null)
}

/// Copy someone's public app into this person's library (once: an identical copy is
/// reused) and put it on screen, as the desktop's `open_public_app` does.
pub(super) async fn open(
    web: &Arc<Web>,
    browser: &Arc<Browser>,
    args: &Value,
) -> Result<Value, String> {
    let node = node(browser)?;
    let task = args["task"].as_i64().unwrap_or_default();
    let (owner, id) = owner_id(args)?;
    // The gallery lists an app's prompts as "first → second → …"; the copy is named by the first.
    let first = args["prompt"]
        .as_str()
        .unwrap_or_default()
        .split(" → ")
        .next()
        .unwrap_or_default()
        .trim()
        .to_string();
    let thumb = args["thumb"]
        .as_str()
        .filter(|t| t.starts_with("data:image/") && t.len() <= 300_000)
        .map(str::to_string);
    let (mine, title, prompt) = tokio::task::spawn_blocking(move || {
        use tenkts_store::Store;
        let found = node
            .public_app(&owner, id)
            .map_err(|e| e.to_string())?
            .ok_or("That app is no longer public.")?;
        let prompt = if first.is_empty() {
            found.title.clone()
        } else {
            first
        };
        let mine = match node.find_by_html(&found.html).map_err(|e| e.to_string())? {
            Some(mine) => mine,
            None => {
                let mine = node
                    .insert_app(&prompt, &found.title, &found.html, "shared", "", "")
                    .map_err(|e| e.to_string())?;
                node.set_windows(mine, &found.windows)
                    .map_err(|e| e.to_string())?;
                mine
            }
        };
        // The picture is a nicety, and whose app this is a copy of lets it be rated later.
        if let Some(t) = thumb {
            let _ = node.set_app_thumb(mine, Some(&t));
        }
        node.meta_set(&format!("origin.{mine}"), &format!("{owner}/{id}"));
        Ok::<_, String>((mine, found.title, prompt))
    })
    .await
    .map_err(|e| e.to_string())??;
    host::open_saved(
        web,
        browser,
        task,
        mine,
        "Copied from a shared app. It is in your library now.",
    )
    .await?;
    Ok(json!({ "title": title, "prompt": prompt, "path": "" }))
}
