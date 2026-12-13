//! Custom themes the model designs with `create_theme`: checking the call
//! (colors, fonts, the logo) and the `--tk-*` tokens apps get from the result.
//! The desktop and the iOS app share both.

use base64::Engine;
use serde_json::{json, Map, Value};
use std::collections::BTreeMap;

const THEME_COLORS: [&str; 9] = [
    "bg",
    "surface",
    "surface_2",
    "fg",
    "muted",
    "border",
    "accent",
    "accent_fg",
    "danger",
];

fn theme_color(v: &Value, key: &str, which: &str) -> Result<String, String> {
    let c = v.as_str().unwrap_or_default().trim();
    let digits = c.strip_prefix('#').unwrap_or("");
    if !matches!(digits.len(), 3 | 6) || !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(format!(
            "`{which}.{key}` must be a hex color like #e61a27, got \"{c}\"."
        ));
    }
    Ok(c.to_lowercase())
}

fn theme_palette(input: &Value, which: &str, fallback: Option<&Value>) -> Result<Value, String> {
    let given = input.get(which).filter(|v| v.is_object());
    let Some(given) = given.or(fallback) else {
        return Err(format!("Missing `{which}` palette."));
    };
    let mut out = Map::new();
    for key in THEME_COLORS {
        let v = &given[key];
        if v.is_null() && key == "danger" {
            out.insert(key.into(), json!("#d92d20"));
            continue;
        }
        if v.is_null() {
            return Err(format!("`{which}.{key}` is missing."));
        }
        out.insert(key.into(), json!(theme_color(v, key, which)?));
    }
    Ok(Value::Object(out))
}

fn theme_font(input: &Value, key: &str, fallback: &str) -> Result<String, String> {
    let f = input[key]
        .as_str()
        .map(str::trim)
        .filter(|f| !f.is_empty())
        .unwrap_or(fallback);
    let ok = f.len() <= 200
        && f.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | ',' | '-' | '_' | '"' | '\'' | '.'));
    if !ok {
        return Err(format!("`{key}` must be a plain CSS font-family list."));
    }
    Ok(f.to_string())
}

const MAX_LOGO_BYTES: usize = 500 * 1024;

/// An SVG that cannot run anything or reach out: one `<svg>` element, no
/// scripts, embedded documents or external references.
fn svg_check(svg: &str) -> Result<(), String> {
    let low = svg.trim().to_lowercase();
    if !low.starts_with("<svg") && !low.starts_with("<?xml") || !low.ends_with("</svg>") {
        return Err("The SVG logo must be one complete <svg>…</svg> element.".into());
    }
    // The SVG namespace itself is the one address allowed.
    let low = low.replace("http://www.w3.org/", "");
    for bad in [
        "<script",
        "<foreignobject",
        "<iframe",
        "<image",
        "javascript:",
        "http://",
        "https://",
        "@import",
        "<!entity",
        "<!doctype",
    ] {
        if low.contains(bad) {
            return Err(format!(
                "The SVG logo must be self-contained: remove `{bad}`."
            ));
        }
    }
    Ok(())
}

/// Turn a logo image (PNG, JPEG, WebP, GIF or SVG, recognised by its bytes,
/// not by what the server claimed) into a `data:` URI for the theme.
pub fn image_data_uri(bytes: &[u8]) -> Result<String, String> {
    if bytes.len() > MAX_LOGO_BYTES {
        return Err(format!(
            "The logo is {} KB; the limit is {} KB. Use a smaller image or an SVG.",
            bytes.len() / 1024,
            MAX_LOGO_BYTES / 1024
        ));
    }
    let mime = if bytes.starts_with(b"\x89PNG\r\n\x1a\n") {
        "image/png"
    } else if bytes.starts_with(&[0xFF, 0xD8, 0xFF]) {
        "image/jpeg"
    } else if bytes.starts_with(b"GIF87a") || bytes.starts_with(b"GIF89a") {
        "image/gif"
    } else if bytes.len() > 12 && &bytes[..4] == b"RIFF" && &bytes[8..12] == b"WEBP" {
        "image/webp"
    } else {
        let text = std::str::from_utf8(bytes)
            .map_err(|_| "The logo is not a PNG, JPEG, WebP, GIF or SVG image.".to_string())?;
        svg_check(text)?;
        "image/svg+xml"
    };
    Ok(format!(
        "data:{mime};base64,{}",
        base64::engine::general_purpose::STANDARD.encode(bytes)
    ))
}

/// Check a `create_theme` input and return the normalised theme the UI stores.
/// Everything is whitelisted here (hex colors, plain font lists, small
/// numbers) because the UI turns it into CSS.
pub fn theme_spec(input: &Value) -> Result<Value, String> {
    let name: String = input["name"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(40)
        .collect();
    if name.is_empty() {
        return Err("Missing `name`.".into());
    }
    let about: String = input["about"]
        .as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(200)
        .collect();
    let light = theme_palette(input, "light", None)?;
    let dark = theme_palette(input, "dark", Some(&light))?;
    let sans = "system-ui, -apple-system, \"Segoe UI\", Roboto, Arial, sans-serif";
    let font = theme_font(input, "font", sans)?;
    let display = theme_font(input, "display_font", &font)?;
    let mono = theme_font(
        input,
        "mono_font",
        "ui-monospace, Menlo, Consolas, monospace",
    )?;
    let radius = input["radius"].as_i64().unwrap_or(12).clamp(0, 32);
    let shadow = match input["shadow"].as_str().unwrap_or("soft") {
        s @ ("none" | "soft" | "strong") => s,
        other => {
            return Err(format!(
                "`shadow` must be none, soft or strong, got \"{other}\"."
            ))
        }
    };
    let logo = match input["logo_svg"]
        .as_str()
        .map(str::trim)
        .filter(|l| !l.is_empty())
    {
        None => Value::Null,
        Some(svg) => json!(image_data_uri(svg.as_bytes())?),
    };
    let logo_opacity = input["logo_opacity"]
        .as_f64()
        .unwrap_or(0.9)
        .clamp(0.1, 1.0);
    let swatch = swatch_data_uri(&light, &dark);
    Ok(json!({
        "name": name, "about": about, "light": light, "dark": dark,
        "font": font, "display_font": display, "mono_font": mono,
        "radius": radius, "shadow": shadow, "logo": logo, "logo_opacity": logo_opacity,
        "swatch": swatch,
    }))
}

/// The palette keys a swatch shows, left to right, one chip each.
const SWATCH_CHIPS: [&str; 7] = [
    "bg",
    "surface",
    "surface_2",
    "muted",
    "fg",
    "accent",
    "danger",
];

/// A paint swatch of a theme for the /theme card: a strip of colour chips,
/// the light palette on top and the dark one below. The built-in themes get
/// the same picture from their CSS (scripts/theme-swatches.py).
pub fn swatch_svg(light: &Value, dark: &Value) -> String {
    let mut chips = String::new();
    for (row, palette) in [light, dark].into_iter().enumerate() {
        for (i, key) in SWATCH_CHIPS.into_iter().enumerate() {
            let fill = palette[key].as_str().unwrap_or("#808080");
            chips.push_str(&format!(
                "<rect x=\"{}\" y=\"{}\" width=\"12\" height=\"18\" fill=\"{fill}\"/>",
                i * 12,
                row * 18
            ));
        }
    }
    let edge = light["border"].as_str().unwrap_or("#808080");
    format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 84 36\" width=\"84\" height=\"36\">\
         <clipPath id=\"c\"><rect width=\"84\" height=\"36\" rx=\"6\"/></clipPath>\
         <g clip-path=\"url(#c)\">{chips}</g>\
         <rect x=\".5\" y=\".5\" width=\"83\" height=\"35\" rx=\"5.5\" fill=\"none\" stroke=\"{edge}\"/></svg>"
    )
}

fn swatch_data_uri(light: &Value, dark: &Value) -> String {
    format!(
        "data:image/svg+xml;base64,{}",
        base64::engine::general_purpose::STANDARD.encode(swatch_svg(light, dark))
    )
}

/// The `--tk-*` tokens apps get from a theme `theme_spec` returned, for the
/// light or dark appearance: the same set the built-in themes give
/// (scripts/export-themes.py), as the desktop styles a custom theme (ui/theme.js).
pub fn tokens(spec: &Value, dark: bool) -> BTreeMap<String, String> {
    let palette = &spec[if dark { "dark" } else { "light" }];
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut out = BTreeMap::new();
    for key in THEME_COLORS {
        out.insert(format!("--tk-{}", key.replace('_', "-")), s(&palette[key]));
    }
    out.insert(
        "--tk-success".into(),
        if dark { "#4ade80" } else { "#15803d" }.into(),
    );
    out.insert("--tk-font".into(), s(&spec["font"]));
    out.insert("--tk-font-display".into(), s(&spec["display_font"]));
    out.insert("--tk-mono".into(), s(&spec["mono_font"]));
    out.insert(
        "--tk-radius".into(),
        format!("{}px", spec["radius"].as_i64().unwrap_or(12)),
    );
    out.insert("--tk-border-width".into(), "1px".into());
    let shadow = match (spec["shadow"].as_str().unwrap_or("soft"), dark) {
        ("none", _) => "none",
        ("strong", false) => "0 8px 32px rgba(0,0,0,.25)",
        ("strong", true) => "0 8px 32px rgba(0,0,0,.75)",
        (_, false) => "0 4px 24px rgba(0,0,0,.08)",
        (_, true) => "0 4px 24px rgba(0,0,0,.6)",
    };
    out.insert("--tk-shadow".into(), shadow.into());
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn theme_input_is_whitelisted() {
        let pal = json!({"bg":"#fff","surface":"#ffffff","surface_2":"#eee","fg":"#111","muted":"#666","border":"#ddd","accent":"#e61a27","accent_fg":"#fff"});
        let ok = theme_spec(&json!({"name": "Coke", "light": pal})).unwrap();
        assert_eq!(ok["dark"]["accent"], "#e61a27");
        assert_eq!(ok["radius"], 12);
        assert!(ok["swatch"]
            .as_str()
            .unwrap()
            .starts_with("data:image/svg+xml;base64,"));
        let svg = swatch_svg(&ok["light"], &ok["dark"]);
        assert_eq!(svg.matches("fill=\"#e61a27\"").count(), 2);
        assert!(svg.contains("stroke=\"#ddd\""));
        let mut bad = pal.clone();
        bad["accent"] = json!("red; } body { display:none");
        assert!(theme_spec(&json!({"name": "x", "light": bad})).is_err());
        assert!(theme_spec(&json!({"name": "x", "light": pal, "font": "a; } x {"})).is_err());
        let svg = "<svg xmlns=\"http://www.w3.org/2000/svg\" viewBox=\"0 0 10 10\"><path d=\"M0 0h10v10z\"/></svg>";
        assert!(
            theme_spec(&json!({"name": "x", "light": pal, "logo_svg": svg})).unwrap()["logo"]
                .is_string()
        );
        let png = [0x89, b'P', b'N', b'G', 0x0d, 0x0a, 0x1a, 0x0a, 0, 0, 0, 0];
        assert!(image_data_uri(&png)
            .unwrap()
            .starts_with("data:image/png;base64,"));
        assert!(image_data_uri(&[0xFF, 0xD8, 0xFF, 0xE0, 0])
            .unwrap()
            .starts_with("data:image/jpeg;"));
        assert!(image_data_uri(b"<html>not an image</html>").is_err());
        assert!(image_data_uri(&vec![0xFF; 600 * 1024]).is_err());
        let evil = "<svg xmlns=\"http://www.w3.org/2000/svg\"><script>alert(1)</script></svg>";
        assert!(theme_spec(&json!({"name": "x", "light": pal, "logo_svg": evil})).is_err());
        let ext = "<svg xmlns=\"http://www.w3.org/2000/svg\"><use href=\"https://evil.test/a.svg#x\"/></svg>";
        assert!(theme_spec(&json!({"name": "x", "light": pal, "logo_svg": ext})).is_err());
    }

    #[test]
    fn tokens_match_the_built_in_themes() {
        let pal = json!({"bg":"#fff","surface":"#ffffff","surface_2":"#eee","fg":"#111","muted":"#666","border":"#ddd","accent":"#e61a27","accent_fg":"#fff"});
        let spec =
            theme_spec(&json!({"name": "Coke", "light": pal, "radius": 4, "shadow": "none"}))
                .unwrap();
        let t = tokens(&spec, false);
        assert_eq!(t["--tk-accent"], "#e61a27");
        assert_eq!(t["--tk-surface-2"], "#eee");
        assert_eq!(t["--tk-danger"], "#d92d20");
        assert_eq!(t["--tk-radius"], "4px");
        assert_eq!(t["--tk-shadow"], "none");
        assert_eq!(tokens(&spec, true)["--tk-success"], "#4ade80");
        assert_eq!(t.len(), 16);
    }
}
