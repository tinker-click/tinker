//! Markers in a system prompt's text, such as `<now/>` or `<window_count/>`,
//! replaced with what they stand for on every request. A marker may also be
//! written with a space (`<now />`). Markers the host gives no value for, and
//! any other tag, are left as they are.

use crate::prompt::LANGUAGES;

/// The markers there are, in the order the prompt editor lists them.
pub const MARKERS: [&str; 14] = [
    "now",
    "date",
    "time",
    "weekday",
    "timezone",
    "window_count",
    "language",
    "theme",
    "model",
    "os",
    "shell",
    "home",
    "folders",
    "tools",
];

/// The markers that depend on the request rather than the device and the
/// moment: an editor shows "set by each request" for them.
pub const PER_REQUEST: [&str; 4] = ["window_count", "language", "theme", "tools"];

/// What a host knows about a request, for the markers.
pub struct Facts<'a> {
    /// How many windows are on screen (0 when nothing is).
    pub windows: usize,
    /// The interface language code (`en`, `de`…).
    pub language: &'a str,
    /// The theme the user picked, described; may be empty.
    pub theme: &'a str,
    pub model: &'a str,
    pub os: &'a str,
    pub shell: &'a str,
    pub home: &'a str,
    pub folders: &'a [&'a str],
    pub tools: &'a [&'a str],
}

/// The value of every marker, the times in the device's own time zone.
pub fn values(f: &Facts) -> Vec<(&'static str, String)> {
    let local = chrono::Local::now();
    let none = |s: &str| match s.trim() {
        "" => "none".to_string(),
        s => s.to_string(),
    };
    vec![
        ("now", local.format("%Y-%m-%d %H:%M").to_string()),
        ("date", local.format("%Y-%m-%d").to_string()),
        ("time", local.format("%H:%M").to_string()),
        ("weekday", local.format("%A").to_string()),
        ("timezone", local.format("UTC%:z").to_string()),
        ("window_count", f.windows.to_string()),
        ("language", language_name(f.language)),
        ("theme", none(f.theme)),
        ("model", f.model.to_string()),
        ("os", f.os.to_string()),
        ("shell", none(f.shell)),
        ("home", none(f.home)),
        ("folders", none(&f.folders.join(", "))),
        ("tools", none(&f.tools.join(", "))),
    ]
}

/// `text` with each marker in `values` (name, value) replaced by its value.
pub fn fill(text: &str, values: &[(&str, String)]) -> String {
    if !text.contains('<') {
        return text.to_string();
    }
    let mut out = text.to_string();
    for (name, value) in values {
        out = out
            .replace(&format!("<{name}/>"), value)
            .replace(&format!("<{name} />"), value);
    }
    out
}

/// The name of a language code (`de` → `German (informal: …)`), or the code itself when it
/// is not one of the interface's languages.
pub fn language_name(code: &str) -> String {
    LANGUAGES
        .iter()
        .find(|(c, _)| *c == code)
        .map_or(code, |(_, name)| name)
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn markers_are_replaced_with_or_without_a_space() {
        let values = [
            ("now", "2026-10-29 14:05".to_string()),
            ("window_count", "2".into()),
        ];
        assert_eq!(
            fill("At <now/>, <window_count /> windows.", &values),
            "At 2026-10-29 14:05, 2 windows."
        );
    }

    #[test]
    fn other_tags_are_left_as_they_are() {
        let values = [("now", "x".to_string())];
        assert_eq!(fill("<model/> and <br/>", &values), "<model/> and <br/>");
    }

    #[test]
    fn every_marker_has_a_value() {
        let values = values(&Facts {
            windows: 2,
            language: "en",
            theme: "",
            model: "m",
            os: "ios",
            shell: "",
            home: "",
            folders: &[],
            tools: &["render_ui"],
        });
        let names: Vec<_> = values.iter().map(|(n, _)| *n).collect();
        assert_eq!(names, MARKERS);
        let filled = fill("<window_count/> <shell/> <tools/>", &values);
        assert_eq!(filled, "2 none render_ui");
    }

    #[test]
    fn languages_are_named() {
        assert!(language_name("de").starts_with("German (informal"));
        assert_eq!(language_name("xx"), "xx");
    }
}
