//! Parsing tool arguments.

use serde_json::Value;

// `window` (with `beside` + `side` and `share`) is read by the engine, which runs
// `split_ui` for the iOS app too.
pub use tinker_core::screen::window_arg;

pub(super) fn id_arg(input: &Value) -> Result<i64, String> {
    input["id"]
        .as_i64()
        .ok_or_else(|| "Missing integer argument `id`.".to_string())
}

pub(super) fn str_arg(input: &Value, key: &str) -> Result<String, String> {
    input[key]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| format!("Missing string argument `{key}`."))
}

pub(super) fn opt_str(input: &Value, key: &str) -> Option<String> {
    input[key]
        .as_str()
        .filter(|s| !s.is_empty())
        .map(str::to_string)
}
