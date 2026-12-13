//! The app library itself: the apps TenKts has generated, their HTML and their
//! version history. Lets an app (a source editor, an IDE, a refactoring
//! helper…) read other apps and save improved versions of them.
//!
//! It deliberately does not hand out SQL. The library database also holds the
//! sealed connector secrets, so the tools below are the only way in: they touch
//! the `apps` and `app_versions` tables and nothing else. Every change is saved
//! as a new version, so nothing an app writes is ever lost, and there is no
//! tool that deletes an app.

use super::{Access, Connector, Field, Kind, Tool, Values};
use crate::state::AppState;
use futures_util::future::BoxFuture;
use serde_json::{json, Value};
use tinker_core::library_tools::{self, DEFAULT_LIMIT, MAX_HTML, MAX_LIMIT};

pub struct Apps;

const READ_WRITE: &str = "Read and write";
const READ_ONLY: &str = "Read only";

impl Connector for Apps {
    fn id(&self) -> &'static str {
        "apps"
    }

    fn name(&self) -> &'static str {
        "App library"
    }

    fn description(&self) -> &'static str {
        library_tools::DESCRIPTION
    }

    fn guide(&self) -> &'static str {
        library_tools::GUIDE
    }

    fn fields(&self) -> Vec<Field> {
        vec![Field::new("access", "Access", Kind::Select)
            .default(READ_WRITE)
            .options(&[READ_WRITE, READ_ONLY])
            .help("Read and write lets apps (an editor, an IDE) save changes to your apps as new versions. Read only lets them look but not save.")]
    }

    fn tools(&self) -> Vec<Tool> {
        library_tools::tools()
            .into_iter()
            .map(|t| Tool {
                name: t.name,
                title: t.title,
                description: t.description,
                schema: t.schema,
                access: if t.writes {
                    Access::Change
                } else {
                    Access::Read
                },
            })
            .collect()
    }

    fn test<'a>(&'a self, _values: &'a Values) -> BoxFuture<'a, Result<String, String>> {
        Box::pin(async {
            Ok("The app library is part of Tinker; nothing to connect to.".to_string())
        })
    }

    fn call<'a>(
        &'a self,
        tool: &'a str,
        _values: &'a Values,
        _args: &'a Value,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move { Err(format!("`{tool}` needs the app library.")) })
    }

    fn describe(&self, tool: &str, args: &Value) -> String {
        library_tools::describe(tool, args)
    }

    /// The apps are the person's own, and every save is a new version that can
    /// be undone, so reading and saving are not confirmed. No tool deletes.
    fn needs_no_approval(
        &self,
        _values: &Values,
        _tool: &str,
        access: Access,
        _args: &Value,
    ) -> bool {
        access != Access::Send
    }
}

impl Apps {
    /// A call: the library's own data, so it needs the app state.
    pub fn call_local<'a>(
        &'a self,
        state: &'a AppState,
        tool: &'a str,
        values: &'a Values,
        args: &'a Value,
    ) -> BoxFuture<'a, Result<Value, String>> {
        Box::pin(async move {
            let writes = matches!(tool, "apps_save" | "apps_create" | "apps_restore");
            if writes && values.get("access").is_some_and(|v| v == READ_ONLY) {
                return Err("The App library connector is read only. Ask the user to set Access to \"Read and write\" in /connectors.".into());
            }
            run(state, tool, args)
        })
    }
}

fn id_arg(args: &Value) -> Result<i64, String> {
    args["id"]
        .as_i64()
        .ok_or_else(|| "Missing integer argument `id`.".to_string())
}

fn version_arg(args: &Value) -> Result<i64, String> {
    args["version"]
        .as_i64()
        .ok_or_else(|| "Missing integer argument `version`.".to_string())
}

fn html_arg(args: &Value) -> Result<&str, String> {
    let html = args["html"]
        .as_str()
        .ok_or("Missing string argument `html`.")?;
    if html.trim().is_empty() {
        return Err("`html` is empty.".into());
    }
    if html.len() > MAX_HTML {
        return Err(format!(
            "`html` is too big (limit {} MB).",
            MAX_HTML / 1_000_000
        ));
    }
    Ok(html)
}

fn text_arg(args: &Value, key: &str) -> Option<String> {
    args[key]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .map(String::from)
}

fn db(e: impl ToString) -> String {
    e.to_string()
}

fn missing(id: i64) -> String {
    format!("There is no app #{id} in the library.")
}

fn run(state: &AppState, tool: &str, args: &Value) -> Result<Value, String> {
    let cache = &state.cache;
    match tool {
        "apps_list" => {
            let limit = args["limit"]
                .as_u64()
                .map_or(DEFAULT_LIMIT, |n| (n as usize).clamp(1, MAX_LIMIT));
            let query = text_arg(args, "query").unwrap_or_default();
            let apps = cache.app_infos(&query, limit).map_err(db)?;
            Ok(json!({ "count": apps.len(), "apps": apps }))
        }
        "apps_get" => {
            let id = id_arg(args)?;
            let version = args["version"].as_i64();
            let (title, prompt, html, number) = cache
                .app_source(id, version)
                .map_err(db)?
                .ok_or_else(|| match version {
                    Some(v) => format!("App #{id} has no version {v}."),
                    None => missing(id),
                })?;
            Ok(
                json!({ "id": id, "version": number, "title": title, "prompt": prompt, "html": html }),
            )
        }
        "apps_open" => {
            // The host's page does the showing once this has checked the app exists.
            let id = id_arg(args)?;
            let (title, _, _, _) = cache
                .app_source(id, None)
                .map_err(db)?
                .ok_or_else(|| missing(id))?;
            Ok(json!({ "id": id, "title": title }))
        }
        "apps_versions" => {
            let id = id_arg(args)?;
            let list = cache.versions(id).map_err(db)?.ok_or_else(|| missing(id))?;
            serde_json::to_value(list).map_err(|e| e.to_string())
        }
        "apps_diff" => {
            let (id, version) = (id_arg(args)?, version_arg(args)?);
            let row = cache
                .version_row(id, version)
                .ok_or_else(|| format!("App #{id} has no version {version}."))?;
            let diff = cache
                .version_diff(id, row)
                .map_err(db)?
                .ok_or_else(|| missing(id))?;
            serde_json::to_value(diff).map_err(|e| e.to_string())
        }
        "apps_save" => {
            let id = id_arg(args)?;
            let html = html_arg(args)?;
            let request = text_arg(args, "request").unwrap_or_else(|| "Edited in an app".into());
            let request: String = request.chars().take(300).collect();
            let title = text_arg(args, "title").map(|t| t.chars().take(200).collect::<String>());
            let changed = cache
                .edit_app(id, &request, html, title.as_deref())
                .map_err(db)?
                .ok_or_else(|| missing(id))?;
            let (_, _, _, version) = cache
                .app_source(id, None)
                .map_err(db)?
                .ok_or_else(|| missing(id))?;
            Ok(json!({ "id": id, "version": version, "changed": changed }))
        }
        "apps_create" => {
            let title = text_arg(args, "title").ok_or("Missing string argument `title`.")?;
            let title: String = title.chars().take(200).collect();
            let html = html_arg(args)?;
            if let Some(id) = cache.find_by_html(html).map_err(db)? {
                return Ok(json!({ "id": id, "created": false }));
            }
            state.may_create_apps()?;
            let request = text_arg(args, "request").unwrap_or_else(|| title.clone());
            let id = cache
                .insert_app(&request, &title, html, "editor", "", "")
                .map_err(db)?;
            Ok(json!({ "id": id, "created": true }))
        }
        "apps_restore" => {
            let (id, version) = (id_arg(args)?, version_arg(args)?);
            let row = cache
                .version_row(id, version)
                .ok_or_else(|| format!("App #{id} has no version {version}."))?;
            cache
                .restore_version(id, row)
                .map_err(db)?
                .ok_or_else(|| missing(id))?;
            let (_, _, _, newest) = cache
                .app_source(id, None)
                .map_err(db)?
                .ok_or_else(|| missing(id))?;
            Ok(json!({ "id": id, "restored": version, "version": newest }))
        }
        other => Err(format!("Unknown app library tool `{other}`.")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn call(state: &AppState, tool: &str, args: Value) -> Result<Value, String> {
        run(state, tool, &args)
    }

    #[test]
    fn reads_edits_and_restores_apps_without_losing_history() {
        let state = AppState::for_test();
        let made = call(
            &state,
            "apps_create",
            json!({ "title": "Clock", "html": "<p>1</p>", "request": "a clock" }),
        )
        .unwrap();
        let id = made["id"].as_i64().unwrap();
        assert_eq!(made["created"], true);
        // The same page is not added twice.
        let again = call(
            &state,
            "apps_create",
            json!({ "title": "Clock 2", "html": "<p>1</p>" }),
        )
        .unwrap();
        assert_eq!(
            (again["id"].as_i64().unwrap(), again["created"].clone()),
            (id, json!(false))
        );

        let listed = call(&state, "apps_list", json!({ "query": "CLOCK" })).unwrap();
        assert_eq!(listed["count"], 1);
        assert_eq!(listed["apps"][0]["html_bytes"], 8);
        assert_eq!(
            call(&state, "apps_list", json!({ "query": "zzz" })).unwrap()["count"],
            0
        );

        let saved = call(&state, "apps_save", json!({ "id": id, "html": "<p>2</p>\n<b>x</b>", "request": "bigger", "title": "Big clock" })).unwrap();
        assert_eq!(
            (saved["version"].clone(), saved["changed"].clone()),
            (json!(2), json!(true))
        );
        let same = call(
            &state,
            "apps_save",
            json!({ "id": id, "html": "<p>2</p>
<b>x</b>", "request": "noop", "title": "Big clock" }),
        )
        .unwrap();
        assert_eq!(
            (same["version"].clone(), same["changed"].clone()),
            (json!(2), json!(false))
        );
        let now = call(&state, "apps_get", json!({ "id": id })).unwrap();
        assert_eq!(
            (
                now["html"].as_str().unwrap(),
                now["title"].as_str().unwrap()
            ),
            ("<p>2</p>\n<b>x</b>", "Big clock")
        );
        assert_eq!(now["prompt"], "a clock → bigger"); // the no-op save left it alone
        let opened = call(&state, "apps_open", json!({ "id": id })).unwrap();
        assert_eq!(opened["title"], "Big clock");
        assert!(call(&state, "apps_open", json!({ "id": id + 1 })).is_err());
        let old = call(&state, "apps_get", json!({ "id": id, "version": 1 })).unwrap();
        assert_eq!(old["html"], "<p>1</p>");

        let history = call(&state, "apps_versions", json!({ "id": id })).unwrap();
        assert_eq!(history["versions"].as_array().unwrap().len(), 2);
        assert_eq!(history["versions"][0]["kind"], "edited");
        let diff = call(&state, "apps_diff", json!({ "id": id, "version": 2 })).unwrap();
        assert!(diff["lines"]
            .as_array()
            .unwrap()
            .iter()
            .any(|l| l["tag"] == "+"));

        let back = call(&state, "apps_restore", json!({ "id": id, "version": 1 })).unwrap();
        assert_eq!(back["version"], 3);
        assert_eq!(
            call(&state, "apps_get", json!({ "id": id })).unwrap()["html"],
            "<p>1</p>"
        );
        assert_eq!(
            call(&state, "apps_versions", json!({ "id": id })).unwrap()["versions"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
    }

    #[test]
    fn refuses_bad_requests() {
        let state = AppState::for_test();
        assert!(call(&state, "apps_get", json!({ "id": 99 }))
            .unwrap_err()
            .contains("no app #99"));
        assert!(call(&state, "apps_save", json!({ "id": 99, "html": "<p/>" })).is_err());
        assert!(call(&state, "apps_save", json!({ "id": 1, "html": "  " }))
            .unwrap_err()
            .contains("empty"));
        assert!(call(&state, "apps_get", json!({})).is_err());
        assert!(call(&state, "apps_restore", json!({ "id": 1, "version": 5 })).is_err());
        assert!(call(&state, "apps_drop", json!({})).is_err());
    }

    #[test]
    fn read_only_blocks_writes_but_not_reads() {
        let state = AppState::for_test();
        let id = call(
            &state,
            "apps_create",
            json!({ "title": "A", "html": "<p>a</p>" }),
        )
        .unwrap()["id"]
            .as_i64()
            .unwrap();
        let ro = Values::from([("access".to_string(), READ_ONLY.to_string())]);
        let go = |tool: &'static str, args: Value| {
            let ro = ro.clone();
            let state = &state;
            futures_util::FutureExt::now_or_never(Apps.call_local(
                state,
                tool,
                Box::leak(Box::new(ro)),
                Box::leak(Box::new(args)),
            ))
            .unwrap()
        };
        assert!(go("apps_save", json!({ "id": id, "html": "<p>b</p>" }))
            .unwrap_err()
            .contains("read only"));
        assert!(go("apps_create", json!({ "title": "B", "html": "<p>b</p>" })).is_err());
        assert!(go("apps_get", json!({ "id": id })).is_ok());
    }
}
