//! Design systems the model writes with `create_design_system` (from a website
//! or a picture) and reads back with `get_design_system` when it builds an app
//! in one: checking a design system, its id, and the text the model gets.
//! The user reviews, edits and deletes them in the desktop's Design systems card.
//! A set of built-in ones ships with the app (`builtin_design_systems`).

use serde_json::{json, Value};

/// Most colors and fonts a design system keeps.
const MAX_COLORS: usize = 48;
const MAX_FONTS: usize = 8;
/// The written guide (Markdown): spacing, type scale, components, voice.
const MAX_GUIDE: usize = 30_000;

/// A design system's id from its name: `ds-` and a slug of it.
pub fn design_system_id(name: &str) -> String {
    let mut slug = String::new();
    for c in name.to_lowercase().chars() {
        if c.is_ascii_lowercase() || c.is_ascii_digit() {
            slug.push(c);
        } else if !slug.ends_with('-') {
            slug.push('-');
        }
    }
    let slug = slug.trim_matches('-');
    format!("ds-{}", if slug.is_empty() { "design" } else { slug })
}

/// Text of `v`, trimmed and cut to `max` characters.
fn text(v: &Value, max: usize) -> String {
    v.as_str()
        .unwrap_or_default()
        .trim()
        .chars()
        .take(max)
        .collect()
}

fn hex(v: &Value, which: &str) -> Result<String, String> {
    let c = v.as_str().unwrap_or_default().trim();
    let digits = c.strip_prefix('#').unwrap_or("");
    if !matches!(digits.len(), 3 | 6 | 8) || !digits.chars().all(|ch| ch.is_ascii_hexdigit()) {
        return Err(format!(
            "The color \"{which}\" must be a hex value like #e61a27, got \"{c}\"."
        ));
    }
    Ok(c.to_lowercase())
}

fn font_family(v: &Value, which: &str) -> Result<String, String> {
    let f = text(v, 200);
    let ok = !f.is_empty()
        && f.chars()
            .all(|c| c.is_alphanumeric() || matches!(c, ' ' | ',' | '-' | '_' | '"' | '\'' | '.'));
    if !ok {
        return Err(format!(
            "The font \"{which}\" must be a plain CSS font-family list."
        ));
    }
    Ok(f)
}

/// Check a design system (a `create_design_system` input, or one edited in
/// the card) and return the normalised one that is kept, with its `id`.
pub fn design_system_spec(input: &Value) -> Result<Value, String> {
    let name = text(&input["name"], 60);
    if name.is_empty() {
        return Err("Missing `name`.".into());
    }
    let mut colors = Vec::new();
    for c in input["colors"].as_array().into_iter().flatten() {
        let label = text(&c["name"], 40);
        if label.is_empty() {
            return Err("Every color needs a `name`.".into());
        }
        colors.push(json!({
            "name": label,
            "value": hex(&c["value"], &label)?,
            "use": text(&c["use"], 160),
        }));
    }
    if colors.is_empty() {
        return Err("Give at least one color in `colors`.".into());
    }
    if colors.len() > MAX_COLORS {
        return Err(format!("Keep `colors` to {MAX_COLORS} or fewer."));
    }
    let mut fonts = Vec::new();
    for f in input["fonts"].as_array().into_iter().flatten() {
        let role = text(&f["role"], 40);
        if role.is_empty() {
            return Err("Every font needs a `role`.".into());
        }
        fonts.push(json!({
            "family": font_family(&f["family"], &role)?,
            "role": role,
            "use": text(&f["use"], 160),
        }));
    }
    if fonts.len() > MAX_FONTS {
        return Err(format!("Keep `fonts` to {MAX_FONTS} or fewer."));
    }
    let guide = input["guide"].as_str().unwrap_or_default().trim();
    if guide.chars().count() > MAX_GUIDE {
        return Err(format!(
            "`guide` is too long; keep it under {MAX_GUIDE} characters."
        ));
    }
    Ok(json!({
        "id": design_system_id(&name),
        "name": name,
        "about": text(&input["about"], 300),
        "source": text(&input["source"], 500),
        "colors": colors,
        "fonts": fonts,
        "guide": guide,
    }))
}

/// The design systems that ship with the app (`core/design-systems.json`), checked like any
/// other and marked `"builtin": true`. Every account sees them; nobody can change them.
pub fn builtin_design_systems() -> &'static [Value] {
    static LIST: std::sync::OnceLock<Vec<Value>> = std::sync::OnceLock::new();
    LIST.get_or_init(|| {
        let raw: Vec<Value> = serde_json::from_str(include_str!("../design-systems.json"))
            .expect("core/design-systems.json is a JSON array");
        raw.iter()
            .map(|d| {
                let mut ds = design_system_spec(d).expect("a built-in design system is valid");
                ds["builtin"] = json!(true);
                ds
            })
            .collect()
    })
}

/// The names built-in design systems used to have, and the ones they have now. They were
/// renamed because the old ones are other companies' trademarks. Kept so that what was
/// saved under an old name carries over: an account's choice (`current_id`) and the name
/// on its apps (version 23 of the store's schema).
pub const RENAMED: &[(&str, &str)] = &[
    ("Apple", "Studio White"),
    ("Braun", "Faceplate"),
    ("Teenage Engineering", "Blueprint Toy"),
    ("Nothing", "Dot Matrix"),
    ("Sonos", "Quiet Room"),
    ("Vitra", "Gallery Modern"),
    ("Herman Miller", "Ergonomic Modern"),
    ("Knoll", "Swiss Poster"),
    ("Muji", "Unbleached"),
    ("IKEA", "Flat Pack"),
    ("Dyson", "Cutaway"),
    ("Porsche", "Precision Grey"),
    ("Volvo", "Nordic Calm"),
    ("Mazda", "Crimson Motion"),
    ("Hermès", "Atelier Orange"),
    ("Aesop", "Apothecary"),
    ("Patagonia", "Summit Earth"),
    ("Stripe", "Luminous Docs"),
    ("Linear", "Midnight Console"),
    ("Airbnb", "Coral Cards"),
    ("Leica", "Rangefinder"),
    ("Bang & Olufsen", "Sculpted Aluminium"),
    ("Lego", "Primary Blocks"),
];

/// The id to use for a saved `id`: the new one when a built-in design system was renamed.
pub fn current_id(id: &str) -> String {
    RENAMED
        .iter()
        .find(|(old, _)| design_system_id(old) == id)
        .map_or_else(|| id.to_string(), |(_, new)| design_system_id(new))
}

/// Whether `id` belongs to a built-in design system, or to one under its old name: those
/// names stay taken, and an entry of an older account with such an id stays hidden.
pub fn is_builtin_design_system(id: &str) -> bool {
    builtin_design_systems().iter().any(|d| d["id"] == id)
        || RENAMED.iter().any(|(old, _)| design_system_id(old) == id)
}

/// "- Primary `#e61a27`: Buttons", without the use when there is none.
fn entry(label: &Value, value: &Value, usage: &Value) -> String {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let usage = s(usage);
    let usage = if usage.is_empty() {
        usage
    } else {
        format!(": {usage}")
    };
    format!("- {} `{}`{usage}\n", s(label), s(value))
}

/// A kept design system as the model reads it (`get_design_system`).
pub fn design_system_text(ds: &Value) -> String {
    let s = |v: &Value| v.as_str().unwrap_or_default().to_string();
    let mut out = format!("# {} design system\n", s(&ds["name"]));
    for (label, key) in [("About", "about"), ("Based on", "source")] {
        let v = s(&ds[key]);
        if !v.is_empty() {
            out.push_str(&format!("{label}: {v}\n"));
        }
    }
    out.push_str("\n## Colors\n");
    for c in ds["colors"].as_array().into_iter().flatten() {
        out.push_str(&entry(&c["name"], &c["value"], &c["use"]));
    }
    let fonts = ds["fonts"].as_array().cloned().unwrap_or_default();
    if !fonts.is_empty() {
        out.push_str("\n## Fonts\n");
        for f in &fonts {
            out.push_str(&entry(&f["role"], &f["family"], &f["use"]));
        }
    }
    let guide = s(&ds["guide"]);
    if !guide.is_empty() {
        out.push_str(&format!("\n## Guide\n{guide}\n"));
    }
    out
}

/// The user's design system as a section of the system prompt, its headings one level down.
pub fn design_section(design: &str) -> String {
    let body: String = design
        .lines()
        .map(|l| {
            if l.starts_with('#') {
                format!("#{l}\n")
            } else {
                format!("{l}\n")
            }
        })
        .collect();
    format!(
        "\n\n# The user's design system\n\nNew apps follow this design system unless the user asks for another look. It is all here: do not call get_design_system for it. It takes the place of the window's theme and the `--tk-*` tokens: declare its colors, fonts, radii and shadows as your own CSS custom properties (for example `--ds-primary`) and style with those. The token rules in Building the interface and the Current theme apply only to apps built without it, such as when the user asks for the window's look.\n\n{}",
        body.trim_end()
    )
}

// What an account keeps of design systems, as the meta entries a host stores:
// `KEY` (a JSON array of the account's own, each with its `id`, newest last) and
// `CHOICE_KEY` (`{"selected": id or null, "skipped": bool}`). The functions below
// take and give those lists, so the desktop and the apps share the rules.

/// The meta entry holding the account's own design systems.
pub const KEY: &str = "design_systems";
/// The meta entry holding which one new apps use, and whether the question was skipped.
pub const CHOICE_KEY: &str = "design_system_choice";

/// The account's own design systems from their meta entry.
pub fn parse_own(raw: Option<&str>) -> Vec<Value> {
    raw.and_then(|s| serde_json::from_str::<Vec<Value>>(s).ok())
        .unwrap_or_default()
        .into_iter()
        .filter(|d| d["id"].as_str().is_some_and(|id| id.starts_with("ds-")))
        .collect()
}

/// The account's own, then the built-in ones. A built-in one always wins: an entry of the
/// account with its id (older accounts have some) stays stored but is not shown.
pub fn all(own: &[Value]) -> Vec<Value> {
    let mut list: Vec<Value> = own
        .iter()
        .filter(|d| !is_builtin_design_system(d["id"].as_str().unwrap_or_default()))
        .cloned()
        .collect();
    list.extend(builtin_design_systems().iter().cloned());
    list
}

/// The one called `name` (by name or id, ignoring case).
pub fn find(own: &[Value], name: &str) -> Option<Value> {
    let want = name.trim().to_lowercase();
    let id = design_system_id(name);
    all(own).into_iter().find(|d| {
        d["id"] == id.as_str() || d["name"].as_str().is_some_and(|n| n.to_lowercase() == want)
    })
}

/// The account's choice, with `selected` only while that design system still exists.
pub fn choice(raw: Option<&str>, own: &[Value]) -> Value {
    let saved: Value = raw
        .and_then(|s| serde_json::from_str(s).ok())
        .unwrap_or_default();
    let selected = saved["selected"]
        .as_str()
        .map(current_id)
        .filter(|id| all(own).iter().any(|d| d["id"] == id.as_str()));
    json!({ "selected": selected, "skipped": saved["skipped"] == true })
}

/// The design system new apps use, if one is selected.
pub fn selected(raw: Option<&str>, own: &[Value]) -> Option<Value> {
    let id = choice(raw, own)["selected"].as_str()?.to_string();
    all(own).into_iter().find(|d| d["id"] == id.as_str())
}

/// The name to keep on an app built with this design system, which the gallery shows
/// to everyone: only a built-in or public one's, so a private one's stays private.
pub fn gallery_name(ds: &Value) -> Option<String> {
    (ds["builtin"] == true || ds["public"] == true)
        .then(|| ds["name"].as_str().map(str::to_string))
        .flatten()
}

/// The choice after selecting `selected` (none: stop using one) and/or skipping the question.
pub fn set_choice(
    raw: Option<&str>,
    own: &[Value],
    selected: Option<&str>,
    skipped: Option<bool>,
) -> Result<Value, String> {
    if let Some(id) = selected {
        if !all(own).iter().any(|d| d["id"] == id) {
            return Err("That design system no longer exists.".into());
        }
    }
    let skipped = skipped.unwrap_or(choice(raw, own)["skipped"] == true);
    Ok(json!({ "selected": selected, "skipped": skipped }))
}

/// Keep a checked design system, replacing one of the same id. One that was public stays public.
pub fn keep(own: &mut Vec<Value>, ds: &Value) {
    let mut ds = ds.clone();
    if own
        .iter()
        .any(|d| d["id"] == ds["id"] && d["public"] == true)
    {
        ds["public"] = json!(true);
    }
    own.retain(|d| d["id"] != ds["id"]);
    own.push(ds);
}

/// Add a copy of a built-in design system to the account's own under a new name, which
/// nothing in its list may have. Returns its id.
pub fn copy_builtin(own: &mut Vec<Value>, id: &str, name: &str) -> Result<String, String> {
    let mut spec = builtin_design_systems()
        .iter()
        .find(|d| d["id"] == id)
        .ok_or("There is no such design system.")?
        .clone();
    spec["name"] = json!(name);
    if name.trim().is_empty() {
        return Err("Give the copy a name.".into());
    }
    let ds = design_system_spec(&spec)?;
    let new_id = ds["id"].as_str().unwrap_or_default().to_string();
    if is_builtin_design_system(&new_id) || own.iter().any(|d| d["id"] == new_id.as_str()) {
        return Err(format!(
            "There is already a design system called \"{}\".",
            ds["name"].as_str().unwrap_or_default()
        ));
    }
    own.push(ds);
    Ok(new_id)
}

/// Make one of the account's own public (or private again): it then shows in other
/// people's lists. A built-in one is not the account's to share.
pub fn set_public(own: &mut [Value], id: &str, public: bool) -> Result<(), String> {
    if is_builtin_design_system(id) {
        return Err("A built-in design system cannot be shared. Copy it to make your own.".into());
    }
    let ds = own
        .iter_mut()
        .find(|d| d["id"] == id)
        .ok_or("There is no such design system.")?;
    if public {
        ds["public"] = json!(true);
    } else if let Some(d) = ds.as_object_mut() {
        d.remove("public");
    }
    Ok(())
}

/// Add a copy of a design system someone else made public to the account's own: private,
/// and theirs to change and share like any other. Under another name when the name is
/// taken; a copy already there, unchanged, is used again. Returns its id.
pub fn copy_public(own: &mut Vec<Value>, shared: &Value) -> Result<String, String> {
    let mut ds = design_system_spec(shared)?;
    let same = |d: &Value| {
        ["about", "source", "colors", "fonts", "guide"]
            .iter()
            .all(|k| d[*k] == ds[*k])
    };
    if let Some(id) = own.iter().find(|d| same(d)).and_then(|d| d["id"].as_str()) {
        return Ok(id.to_string());
    }
    let name = ds["name"].as_str().unwrap_or_default().to_string();
    let free = |id: &str| !is_builtin_design_system(id) && !own.iter().any(|d| d["id"] == id);
    let mut n = 1;
    while !free(ds["id"].as_str().unwrap_or_default()) {
        n += 1;
        let suffix = format!(" {n}");
        let base: String = name.chars().take(60 - suffix.len()).collect();
        let named = format!("{}{suffix}", base.trim_end());
        ds["id"] = json!(design_system_id(&named));
        ds["name"] = json!(named);
    }
    let id = ds["id"].as_str().unwrap_or_default().to_string();
    own.push(ds);
    Ok(id)
}

/// Save a design system edited in a card. `old` is the id it had, so a renamed one
/// replaces itself where it was. No name of a built-in one can be taken. Returns the
/// id it now has.
pub fn save(own: &mut Vec<Value>, old: Option<&str>, spec: &Value) -> Result<String, String> {
    let mut ds = design_system_spec(spec)?;
    let new_id = ds["id"].as_str().unwrap_or_default().to_string();
    let name = ds["name"].as_str().unwrap_or_default().to_string();
    let has = |own: &[Value], id: &str| own.iter().any(|d| d["id"] == id);
    if is_builtin_design_system(&new_id) {
        return Err(format!(
            "The name \"{name}\" is reserved. Choose another name."
        ));
    }
    let old = old.filter(|o| has(own, o)).unwrap_or(&new_id).to_string();
    if new_id != old && has(own, &new_id) {
        return Err(format!(
            "There is already a design system called \"{name}\"."
        ));
    }
    match own.iter().position(|d| d["id"] == old.as_str()) {
        Some(at) => {
            // Edited or renamed, a public one stays public.
            if own[at]["public"] == true {
                ds["public"] = json!(true);
            }
            own[at] = ds;
        }
        None => own.push(ds),
    }
    Ok(new_id)
}

/// What `get_design_system` answers: one design system's text, or without `name`
/// the list (name and one line each). The bool is whether it is an error.
pub fn get_tool(own: &[Value], input: &Value) -> (String, bool) {
    let wanted = input["name"].as_str().map(str::trim).unwrap_or_default();
    if !wanted.is_empty() {
        return match find(own, wanted) {
            Some(ds) => (design_system_text(&ds), false),
            None => (format!("There is no design system called \"{wanted}\". Call get_design_system without a name to list them."), true),
        };
    }
    let list = all(own);
    if list.is_empty() {
        return ("The user has no design systems yet.".into(), false);
    }
    let s = |d: &Value, k: &str| d[k].as_str().unwrap_or_default().to_string();
    (
        list.iter()
            .map(|d| format!("- {}: {}\n", s(d, "name"), s(d, "about")))
            .collect(),
        false,
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_account_keeps_its_own_and_a_choice() {
        let mut own = parse_own(None);
        assert!(
            find(&own, "Luminous Docs").is_some(),
            "built-ins are found by name"
        );
        assert!(save(
            &mut own,
            None,
            &json!({ "name": "Luminous Docs", "colors": sample()["colors"] })
        )
        .is_err());
        let id = save(&mut own, None, &sample()).unwrap();
        assert_eq!(id, "ds-acme-web");
        let mut renamed = sample();
        renamed["name"] = json!("Acme");
        assert_eq!(save(&mut own, Some(&id), &renamed).unwrap(), "ds-acme");
        assert_eq!(own.len(), 1, "a rename replaces");
        assert!(set_choice(None, &own, Some("ds-gone"), None).is_err());
        let c = set_choice(None, &own, Some("ds-acme"), None)
            .unwrap()
            .to_string();
        assert_eq!(selected(Some(&c), &own).unwrap()["name"], "Acme");
        own.clear();
        assert!(
            selected(Some(&c), &own).is_none(),
            "a deleted one counts as none"
        );
        assert!(get_tool(&own, &json!({ "name": "nope" })).1);
        assert!(!get_tool(&own, &json!({})).0.is_empty());
    }

    #[test]
    fn a_built_in_one_is_copied_under_a_new_name_and_never_changed() {
        // An older account's entry of the same id is kept but not shown.
        let mut shadow =
            design_system_spec(&json!({ "name": "Luminous Docs", "colors": sample()["colors"] }))
                .unwrap();
        shadow["guide"] = json!("Old.");
        let mut own = vec![shadow];
        let shown = all(&own);
        let docs: Vec<_> = shown
            .iter()
            .filter(|d| d["id"] == "ds-luminous-docs")
            .collect();
        assert_eq!(docs.len(), 1);
        assert_eq!(docs[0]["builtin"], true);
        assert_eq!(shown.len(), builtin_design_systems().len());
        assert!(set_public(&mut own, "ds-luminous-docs", true).is_err());
        assert!(save(
            &mut own,
            Some("ds-luminous-docs"),
            &json!({ "name": "Luminous Docs", "colors": sample()["colors"] })
        )
        .is_err());

        for taken in ["Luminous Docs", " luminous docs ", "Faceplate", ""] {
            assert!(
                copy_builtin(&mut own, "ds-luminous-docs", taken).is_err(),
                "{taken}"
            );
        }
        assert!(copy_builtin(&mut own, "ds-gone", "Mine").is_err());
        let id = copy_builtin(&mut own, "ds-luminous-docs", "My Docs").unwrap();
        assert_eq!(id, "ds-my-docs");
        assert!(
            copy_builtin(&mut own, "ds-faceplate", "my docs").is_err(),
            "taken by the copy"
        );
        let copy = own.iter().find(|d| d["id"] == "ds-my-docs").unwrap();
        assert!(copy.get("builtin").is_none());
        assert_eq!(
            copy["guide"],
            builtin_design_systems()
                .iter()
                .find(|d| d["id"] == "ds-luminous-docs")
                .unwrap()["guide"]
        );
        assert_eq!(
            all(&own).first().unwrap()["id"],
            "ds-my-docs",
            "the account's own first"
        );
    }

    #[test]
    fn a_public_one_stays_public_until_made_private() {
        let mut own = Vec::new();
        let id = save(&mut own, None, &sample()).unwrap();
        assert!(set_public(&mut own, "ds-gone", true).is_err());
        set_public(&mut own, &id, true).unwrap();
        let mut renamed = sample();
        renamed["name"] = json!("Acme");
        let id = save(&mut own, Some(&id), &renamed).unwrap();
        assert_eq!(own[0]["public"], true, "edited");
        keep(&mut own, &design_system_spec(&renamed).unwrap());
        assert_eq!(own[0]["public"], true, "made again");
        set_public(&mut own, &id, false).unwrap();
        assert!(own[0].get("public").is_none());
    }

    #[test]
    fn only_built_in_and_public_ones_are_named_in_the_gallery() {
        let mut own = design_system_spec(&sample()).unwrap();
        assert_eq!(gallery_name(&own), None, "private");
        own["public"] = json!(true);
        assert_eq!(gallery_name(&own).as_deref(), Some("Acme Web"));
        let builtin = &builtin_design_systems()[0];
        assert_eq!(gallery_name(builtin).as_deref(), builtin["name"].as_str());
    }

    #[test]
    fn a_copy_of_a_public_one_is_private_and_named_apart() {
        let mut shared = design_system_spec(&sample()).unwrap();
        shared["id"] = json!("public-0123456789-acme-web");
        shared["owner_name"] = json!("ann");
        shared["public"] = json!(true);

        let mut own = Vec::new();
        let id = copy_public(&mut own, &shared).unwrap();
        assert_eq!(id, "ds-acme-web");
        assert!(own[0].get("public").is_none() && own[0].get("owner_name").is_none());
        assert_eq!(copy_public(&mut own, &shared).unwrap(), id, "used again");
        assert_eq!(own.len(), 1);

        // Changed since, the next copy stands beside it.
        own[0]["guide"] = json!("Mine now.");
        assert_eq!(copy_public(&mut own, &shared).unwrap(), "ds-acme-web-2");
        assert_eq!(own[1]["name"], "Acme Web 2");

        // A built-in name is never taken, and a long name still fits.
        shared["name"] = json!("Luminous Docs");
        assert_eq!(
            copy_public(&mut Vec::new(), &shared).unwrap(),
            "ds-luminous-docs-2"
        );
        shared["name"] = json!("x".repeat(60));
        let mut own = vec![design_system_spec(&shared).unwrap()];
        own[0]["guide"] = json!("Mine now.");
        copy_public(&mut own, &shared).unwrap();
        assert_eq!(own[1]["name"].as_str().unwrap().chars().count(), 60);
    }

    #[test]
    fn the_design_system_is_a_section_of_its_own() {
        let s = design_section(
            "# Faceplate design system\nAbout: less\n\n## Colors\n- Ink `#1a1a1a`\n",
        );
        assert!(s.starts_with("\n\n# The user's design system\n"));
        assert!(
            s.contains("\n## Faceplate design system\nAbout: less\n\n### Colors\n- Ink `#1a1a1a`")
        );
    }

    fn sample() -> Value {
        json!({
            "name": " Acme Web ",
            "about": "Bold red on white.",
            "source": "https://acme.example",
            "colors": [{ "name": "Primary", "value": "#E61A27", "use": "Buttons, links" }],
            "fonts": [{ "role": "Body", "family": "Inter, Arial, sans-serif" }],
            "guide": "## Spacing\n8 px grid.",
        })
    }

    #[test]
    fn ids_are_slugs_of_the_name() {
        assert_eq!(design_system_id("Acme Web"), "ds-acme-web");
        assert_eq!(design_system_id("!!!"), "ds-design");
    }

    #[test]
    fn a_design_system_is_checked_and_normalised() {
        let ds = design_system_spec(&sample()).unwrap();
        assert_eq!(ds["id"], "ds-acme-web");
        assert_eq!(ds["name"], "Acme Web");
        assert_eq!(ds["colors"][0]["value"], "#e61a27");
        let text = design_system_text(&ds);
        assert!(text.contains("- Primary `#e61a27`: Buttons, links"));
        assert!(text.contains("## Guide\n## Spacing"));
    }

    #[test]
    fn a_renamed_built_in_one_carries_over_and_its_old_name_stays_taken() {
        for (old, new) in RENAMED {
            assert!(
                builtin_design_systems().iter().any(|d| d["name"] == *new),
                "{new}"
            );
            assert!(
                !builtin_design_systems().iter().any(|d| d["name"] == *old),
                "{old}"
            );
        }
        assert_eq!(RENAMED.len(), builtin_design_systems().len());

        // The choice follows the rename, on every platform's way of reading it.
        let raw = json!({ "selected": "ds-stripe", "skipped": false }).to_string();
        assert_eq!(choice(Some(&raw), &[])["selected"], "ds-luminous-docs");
        assert_eq!(selected(Some(&raw), &[]).unwrap()["name"], "Luminous Docs");
        assert_eq!(current_id("ds-herm-s"), "ds-atelier-orange");
        assert_eq!(current_id("ds-acme"), "ds-acme");

        // An older account's entry under an old id stays hidden, and the name stays taken.
        let spec = json!({ "name": "Stripe", "colors": sample()["colors"] });
        let old = design_system_spec(&spec).unwrap();
        assert!(!all(&[old]).iter().any(|d| d["name"] == "Stripe"));
        assert!(save(&mut Vec::new(), None, &spec).is_err());
        assert!(
            find(&[], "Stripe").is_none(),
            "the old name does not lead to the new one"
        );
        let ours =
            design_system_spec(&json!({ "name": "Acme", "colors": sample()["colors"] })).unwrap();
        assert_eq!(all(&[ours]).first().unwrap()["name"], "Acme");
    }

    #[test]
    fn the_built_in_design_systems_are_valid_and_distinct() {
        let list = builtin_design_systems();
        assert!(list.len() >= 23);
        let mut ids: Vec<_> = list.iter().map(|d| d["id"].as_str().unwrap()).collect();
        ids.sort();
        ids.dedup();
        assert_eq!(ids.len(), list.len());
        assert!(list.iter().all(|d| d["builtin"] == true));
        assert!(is_builtin_design_system("ds-luminous-docs"));
        assert!(!is_builtin_design_system("ds-acme-web"));
    }

    #[test]
    fn bad_input_is_refused() {
        let mut bad = sample();
        bad["colors"][0]["value"] = json!("red");
        assert!(design_system_spec(&bad).is_err());
        let mut bad = sample();
        bad["fonts"][0]["family"] = json!("a; } x {");
        assert!(design_system_spec(&bad).is_err());
        let mut bad = sample();
        bad["colors"] = json!([]);
        assert!(design_system_spec(&bad).is_err());
        assert!(design_system_spec(&json!({ "colors": sample()["colors"] })).is_err());
    }
}
