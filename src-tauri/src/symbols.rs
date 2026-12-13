//! Apple's SF Symbols for the interface's icons on macOS (ui/js/core/apple-symbols.js).
//!
//! The symbol is drawn by this Mac's own AppKit when asked, so no Apple artwork ships with the
//! app, and the interface on Windows and Linux keeps its own icons. The picture is black on
//! clear: the page uses it as a mask and paints it in the icon's colour.

use base64::Engine;

/// A PNG data URL of the symbol called `name` (e.g. `square.and.arrow.up`), drawn large so it
/// stays sharp when scaled down; `None` when this macOS does not have it, or elsewhere.
#[tauri::command]
pub fn sf_symbol(name: String) -> Option<String> {
    if name.is_empty() || name.len() > 80 || !name.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'.') {
        return None;
    }
    png(&name).map(|bytes| format!("data:image/png;base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes)))
}

#[cfg(target_os = "macos")]
fn png(name: &str) -> Option<Vec<u8>> {
    use objc2_app_kit::{NSBitmapImageFileType, NSBitmapImageRep, NSFontWeightRegular, NSImage, NSImageSymbolConfiguration};
    use objc2_foundation::{NSDictionary, NSString};

    let image = NSImage::imageWithSystemSymbolName_accessibilityDescription(&NSString::from_str(name), None)?;
    // SAFETY: NSFontWeightRegular is an AppKit constant, always set.
    let config = NSImageSymbolConfiguration::configurationWithPointSize_weight(64.0, unsafe { NSFontWeightRegular });
    let image = image.imageWithSymbolConfiguration(&config)?;
    let tiff = image.TIFFRepresentation()?;
    let rep = NSBitmapImageRep::imageRepWithData(&tiff)?;
    // SAFETY: an empty dictionary is a valid set of properties.
    let data = unsafe { rep.representationUsingType_properties(NSBitmapImageFileType::PNG, &NSDictionary::new()) }?;
    Some(data.to_vec())
}

#[cfg(not(target_os = "macos"))]
fn png(_: &str) -> Option<Vec<u8>> {
    None
}

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    #[test]
    fn draws_every_symbol_the_interface_names() {
        let ui = concat!(env!("CARGO_MANIFEST_DIR"), "/../ui");
        let mut names = std::collections::BTreeSet::new();
        // `data-sf="name"` in markup, and the values of a `SYMBOLS = { key: "name", ... };` table.
        let re = |s: &str, out: &mut std::collections::BTreeSet<String>| {
            let tables = s.split("SYMBOLS = {").skip(1).map(|t| t.split("};").next().unwrap_or(""));
            let quoted = tables.flat_map(|t| t.split(": \"").skip(1)).chain(s.split("data-sf=\"").skip(1));
            for part in quoted {
                let name: String = part.chars().take_while(|c| c.is_ascii_alphanumeric() || *c == '.').collect();
                if !name.is_empty() && part[name.len()..].starts_with('"') {
                    out.insert(name);
                }
            }
        };
        for f in walk(std::path::Path::new(ui)) {
            if let Ok(s) = std::fs::read_to_string(&f) {
                re(&s, &mut names);
            }
        }
        let missing: Vec<_> = names.iter().filter(|n| png(n).is_none()).collect();
        assert!(names.len() > 30, "found only {names:?}");
        assert!(missing.is_empty(), "macOS has no symbol named {missing:?}");
        let png = png("square.and.arrow.up").unwrap();
        assert_eq!(&png[1..4], b"PNG");
        assert!(sf_symbol("../etc".into()).is_none());
    }

    fn walk(dir: &std::path::Path) -> Vec<std::path::PathBuf> {
        let mut out = vec![];
        for e in std::fs::read_dir(dir).into_iter().flatten().flatten() {
            let p = e.path();
            if p.is_dir() && !p.ends_with("vendor") { out.extend(walk(&p)); }
            else if matches!(p.extension().and_then(|e| e.to_str()), Some("js" | "html")) { out.push(p); }
        }
        out
    }
}
