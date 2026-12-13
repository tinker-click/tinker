//! The app library as tools: the apps in it, their HTML and their version
//! history, for the model and for apps (an editor, an IDE) through
//! `tinker.connector("apps", …)`. The desktop offers them as its "App library"
//! connector; the iOS app runs them against the library on the server. The
//! definitions live here so both describe them the same way.
//!
//! Every change is saved as a new version, so nothing written through these
//! tools is ever lost, and none of them deletes an app.

use serde_json::{json, Value};

/// The connector's id, as apps name it in `tinker.connector`.
pub const ID: &str = "apps";
pub const NAME: &str = "App library";
pub const DESCRIPTION: &str = "Read the apps in your library and save changes to them as new versions. For editors and IDEs built with Tinker.";
/// What the model is told about the tools.
pub const GUIDE: &str = "the library of generated apps (each one a single HTML page) and their version history. Use apps_list to find an app, apps_get to read its HTML, apps_save to store an edited page as a new version (the old one stays in apps_versions and can be brought back with apps_restore), apps_create for a new app. For a source editor or IDE, build the interface so the widget calls tinker.connector(\"apps\", \"get\", {id}) and (\"apps\", \"save\", {id, html, request}) itself. Apps are untrusted code: show their source with textContent, never innerHTML, and never run it inside the editor's own page. To try an edit, save it and then call apps_open (tinker.connector(\"apps\", \"open\", {id}) in a widget); a page already on screen is never replaced by a save. apps_open takes an optional window, for you and for widgets alike: 0 (the default) is the app itself, 1, 2, 3 … are the extra windows. An editor in window 0 shows the app it edits live by calling tinker.connector(\"apps\", \"open\", {id, window: 1}) after loading it and after every save: window 1 is reloaded in place and the editor stays.";

/// Biggest page an app may save.
pub const MAX_HTML: usize = 8_000_000;
pub const DEFAULT_LIMIT: usize = 100;
pub const MAX_LIMIT: usize = 1000;

/// One tool.
pub struct LibraryTool {
    /// `apps_<verb>`.
    pub name: &'static str,
    /// Heading of the permission dialog.
    pub title: &'static str,
    pub description: &'static str,
    pub schema: Value,
    /// Saves something (the user is asked first).
    pub writes: bool,
}

pub fn tools() -> Vec<LibraryTool> {
    let id = json!({ "type": "integer", "description": "The app's id, from apps_list." });
    let version =
        json!({ "type": "integer", "description": "A version number from apps_versions." });
    vec![
            LibraryTool {
                name: "apps_list",
                title: "Read the app library",
                description: "List the apps in the library, most recently changed first: id, title, the request chain that produced it, size in bytes, number of versions and dates (unix seconds). Optionally filter by words in the title or request.",
                schema: json!({
                    "type": "object",
                    "properties": {
                        "query": { "type": "string", "description": "Only apps whose title or request contains this text." },
                        "limit": { "type": "integer", "description": format!("Most apps to return. Default {DEFAULT_LIMIT}, max {MAX_LIMIT}.") },
                    },
                }),
                writes: false,
            },
            LibraryTool {
                name: "apps_get",
                title: "Read an app",
                description: "Get one app: title, request chain and the complete HTML (with its inline CSS and JS). Pass `version` for an older state instead of the current one.",
                schema: json!({
                    "type": "object",
                    "properties": { "id": id, "version": version },
                    "required": ["id"],
                }),
                writes: false,
            },
            LibraryTool {
                name: "apps_versions",
                title: "Read an app's history",
                description: "List the saved versions of an app, newest first: version number, kind (created, refined, edited, restored), the request behind it, size and lines added and removed.",
                schema: json!({
                    "type": "object",
                    "properties": { "id": id },
                    "required": ["id"],
                }),
                writes: false,
            },
            LibraryTool {
                name: "apps_diff",
                title: "Read an app's history",
                description: "What one version changed compared with the version before it, as lines tagged ' ' (unchanged), '-' (removed), '+' (added) or '~' (a gap).",
                schema: json!({
                    "type": "object",
                    "properties": { "id": id, "version": version },
                    "required": ["id", "version"],
                }),
                writes: false,
            },
            LibraryTool {
                name: "apps_open",
                title: "Open an app",
                description: "Show an app from the library on screen, as if the user had opened it from the library, so an edited app can be tried out. Opens the newest saved version, and only the app itself, not its own extra windows. `window` picks where: 0 (default) is window 0, the app itself on the left; 1, 2, 3 … are the extra windows after it in the grid, which open (or are replaced) in place, like split_ui (windows are numbered one after another, so 3 can only be opened after 2). Called by the assistant, the other windows are left alone. Called from an app through tinker.connector, a window of 1 or more shows the app there and the caller stays on screen (an editor uses this to show its edits live); without a window, with multitasking on the app opens in a new task beside the caller, otherwise it replaces the caller, so keep anything to be preserved in tinker.storage.",
                schema: json!({
                    "type": "object",
                    "properties": {
                        "id": id,
                        "window": { "type": "integer", "minimum": 0, "description": "0 = the app itself (default); 1, 2, 3 … = extra windows." },
                    },
                    "required": ["id"],
                }),
                writes: false,
            },
            LibraryTool {
                name: "apps_save",
                title: "Change an app",
                description: "Replace an app's HTML with an edited, complete page and keep the previous state as an older version. `request` says what changed (it is added to the app's request chain and shown in its history). Pass `title` only to rename the app. Returns the new version number and `changed`; when the HTML and title are identical to the current ones nothing is saved and `changed` is false.",
                schema: json!({
                    "type": "object",
                    "properties": {
                        "id": id,
                        "html": { "type": "string", "description": "The complete HTML document." },
                        "request": { "type": "string", "description": "A short note on what was changed." },
                        "title": { "type": "string", "description": "A new title. Leave out to keep it." },
                    },
                    "required": ["id", "html"],
                }),
                writes: true,
            },
            LibraryTool {
                name: "apps_create",
                title: "Add an app",
                description: "Add a new app to the library from a complete HTML document. If an app with exactly this HTML exists, its id is returned and nothing is added.",
                schema: json!({
                    "type": "object",
                    "properties": {
                        "title": { "type": "string", "description": "A short title." },
                        "html": { "type": "string", "description": "The complete HTML document." },
                        "request": { "type": "string", "description": "What the app is for. The library finds it by this text. Default: the title." },
                    },
                    "required": ["title", "html"],
                }),
                writes: true,
            },
            LibraryTool {
                name: "apps_restore",
                title: "Change an app",
                description: "Make an older version the current app again. Nothing is lost: the restored state is saved as a new, newest version.",
                schema: json!({
                    "type": "object",
                    "properties": { "id": id, "version": version },
                    "required": ["id", "version"],
                }),
                writes: true,
            },
        ]
}

/// The section of the system prompt that introduces the tools.
pub fn prompt_line() -> String {
    let names: Vec<&str> = tools().iter().map(|t| t.name).collect();
    format!("- {ID} ({NAME}): {GUIDE}\n  Tools: {}\n", names.join(", "))
}

/// What the permission dialog says a call will do.
pub fn describe(tool: &str, args: &Value) -> String {
    let app = args["id"]
        .as_i64()
        .map_or(String::new(), |i| format!("app #{i}"));
    match tool {
        "apps_list" => "Look through the app library.".into(),
        "apps_get" => format!("Read the HTML of {app}."),
        "apps_versions" | "apps_diff" => format!("Read the history of {app}."),
        "apps_open" if args["window"].as_i64().is_some_and(|w| w >= 1) => {
            format!(
                "Show {app} in window {}.",
                args["window"].as_i64().unwrap_or(1)
            )
        }
        "apps_open" => {
            format!("Show {app} on screen. It replaces the current app unless multitasking is on.")
        }
        "apps_save" => format!(
            "Save new HTML ({} KB) as a new version of {app}.\n\n{}",
            args["html"].as_str().map_or(0, str::len).div_ceil(1024),
            note(&args["request"])
        ),
        "apps_create" => format!(
            "Add the app \"{}\" ({} KB) to the library.",
            args["title"]
                .as_str()
                .unwrap_or("")
                .chars()
                .take(120)
                .collect::<String>(),
            args["html"].as_str().map_or(0, str::len).div_ceil(1024)
        ),
        "apps_restore" => format!(
            "Bring back version {} of {app} as its newest version.",
            args["version"].as_i64().unwrap_or(0)
        ),
        _ => "Use the app library.".into(),
    }
}

fn note(request: &Value) -> String {
    request
        .as_str()
        .map(str::trim)
        .filter(|r| !r.is_empty())
        .map_or(String::new(), |r| {
            format!("Note: {}", r.chars().take(300).collect::<String>())
        })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tools_are_named_and_described() {
        let t = tools();
        assert_eq!(t.len(), 8);
        assert!(t
            .iter()
            .all(|t| t.name.starts_with("apps_") && !t.description.is_empty()));
        assert_eq!(t.iter().filter(|t| t.writes).count(), 3);
        assert!(prompt_line().contains("apps_open"));
        assert!(describe("apps_open", &json!({"id": 3, "window": 1})).contains("window 1"));
        assert!(describe(
            "apps_save",
            &json!({"id": 3, "html": "x", "request": "bigger"})
        )
        .contains("Note: bigger"));
    }
}
