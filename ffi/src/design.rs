//! Design systems on iOS (`tinker_core::design`): the ones the model writes
//! (`create_design_system`) and the built-in ones. The app keeps the account's
//! own in the library's meta entries (`designKeys`) and passes their text in and
//! out of these functions, which hold the rules the desktop shares: what is
//! valid, how a card's edit is saved, which one new apps use and what the
//! model reads.

use crate::{failed, CoreError};
use serde_json::{json, Value};
use tinker_core::design as ds;

#[derive(Clone, Debug, uniffi::Record)]
pub struct DesignColor {
    pub name: String,
    /// `#rrggbb`.
    pub value: String,
    pub usage: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DesignFont {
    pub role: String,
    pub family: String,
    pub usage: String,
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DesignSystem {
    pub id: String,
    pub name: String,
    pub about: String,
    pub source: String,
    /// Ships with the app: never changed, shared or deleted, only copied under another name.
    pub builtin: bool,
    /// One of the account's own that other people on the server can use.
    pub is_public: bool,
    /// Made public by someone else: their name.
    pub owner: Option<String>,
    pub colors: Vec<DesignColor>,
    pub fonts: Vec<DesignFont>,
    /// The rest, in Markdown.
    pub guide: String,
}

/// Which design system new apps use, and whether the composer's question was skipped.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DesignChoice {
    pub selected: Option<String>,
    pub skipped: bool,
}

/// The meta entries an account keeps, and the new text of the ones a change touched.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DesignStore {
    /// The account's own design systems (JSON), shared with the desktop.
    pub own: String,
    /// The choice (JSON).
    pub choice: String,
}

/// What a tool call did: the answer for the model, and the new text of the
/// account's own list when it changed.
#[derive(Clone, Debug, uniffi::Record)]
pub struct DesignToolResult {
    pub content: String,
    pub is_error: bool,
    pub own: Option<String>,
    /// The name, when `create_design_system` kept one.
    pub created: Option<String>,
}

fn text(v: &Value, k: &str) -> String {
    v[k].as_str().unwrap_or_default().to_string()
}

fn to_record(d: &Value) -> DesignSystem {
    let list = |k: &str| d[k].as_array().cloned().unwrap_or_default();
    DesignSystem {
        id: text(d, "id"),
        name: text(d, "name"),
        about: text(d, "about"),
        source: text(d, "source"),
        builtin: d["builtin"] == true,
        is_public: d["public"] == true,
        owner: d["owner_name"].as_str().map(str::to_string),
        colors: list("colors")
            .iter()
            .map(|c| DesignColor {
                name: text(c, "name"),
                value: text(c, "value"),
                usage: text(c, "use"),
            })
            .collect(),
        fonts: list("fonts")
            .iter()
            .map(|f| DesignFont {
                role: text(f, "role"),
                family: text(f, "family"),
                usage: text(f, "use"),
            })
            .collect(),
        guide: text(d, "guide"),
    }
}

fn to_spec(d: &DesignSystem) -> Value {
    json!({
        "name": d.name, "about": d.about, "source": d.source, "guide": d.guide,
        "colors": d.colors.iter().map(|c| json!({ "name": c.name, "value": c.value, "use": c.usage })).collect::<Vec<_>>(),
        "fonts": d.fonts.iter().map(|f| json!({ "role": f.role, "family": f.family, "use": f.usage })).collect::<Vec<_>>(),
    })
}

fn own(raw: &Option<String>) -> Vec<Value> {
    ds::parse_own(raw.as_deref())
}

fn dump(list: &[Value]) -> String {
    Value::from(list.to_vec()).to_string()
}

/// The meta entry names: (own design systems, choice).
#[uniffi::export]
pub fn design_keys() -> Vec<String> {
    vec![ds::KEY.into(), ds::CHOICE_KEY.into()]
}

/// The account's own design systems, then the built-in ones it has none of the same id for.
#[uniffi::export]
pub fn design_list(own_raw: Option<String>) -> Vec<DesignSystem> {
    ds::all(&own(&own_raw)).iter().map(to_record).collect()
}

/// The choice, with `selected` only while that design system still exists.
#[uniffi::export]
pub fn design_choice(own_raw: Option<String>, choice_raw: Option<String>) -> DesignChoice {
    let c = ds::choice(choice_raw.as_deref(), &own(&own_raw));
    DesignChoice {
        selected: c["selected"].as_str().map(str::to_string),
        skipped: c["skipped"] == true,
    }
}

/// Select the design system new apps use (none: stop using one) and/or skip the
/// composer's question for good. Returns the choice's new text.
#[uniffi::export]
pub fn design_set_choice(
    own_raw: Option<String>,
    choice_raw: Option<String>,
    selected: Option<String>,
    skipped: Option<bool>,
) -> Result<String, CoreError> {
    ds::set_choice(
        choice_raw.as_deref(),
        &own(&own_raw),
        selected.as_deref(),
        skipped,
    )
    .map(|c| c.to_string())
    .map_err(failed)
}

/// Save a design system edited in the card. `old` is the id it had, so a renamed
/// one replaces itself; a built-in one saved under a new name is the account's
/// own copy. A renamed one that new apps use stays the one they use. Returns the
/// new text of both entries and the id it has now.
#[uniffi::export]
pub fn design_save(
    own_raw: Option<String>,
    choice_raw: Option<String>,
    old: Option<String>,
    spec: DesignSystem,
) -> Result<DesignSaved, CoreError> {
    let mut list = own(&own_raw);
    let id = ds::save(&mut list, old.as_deref(), &to_spec(&spec)).map_err(failed)?;
    let mut choice = choice_raw.clone().unwrap_or_default();
    if let Some(old) = old.filter(|o| *o != id) {
        let saved: Value = serde_json::from_str(&choice).unwrap_or_default();
        if saved["selected"] == old.as_str() {
            choice = json!({ "selected": id, "skipped": saved["skipped"] == true }).to_string();
        }
    }
    Ok(DesignSaved {
        store: DesignStore {
            own: dump(&list),
            choice,
        },
        id,
    })
}

#[derive(Clone, Debug, uniffi::Record)]
pub struct DesignSaved {
    pub store: DesignStore,
    pub id: String,
}

/// Delete one of the account's own design systems (a built-in one stays).
#[uniffi::export]
pub fn design_delete(own_raw: Option<String>, id: String) -> String {
    let mut list = own(&own_raw);
    list.retain(|d| d["id"] != id.as_str());
    dump(&list)
}

/// Make one of the account's own public (or private again). Returns the list's new text.
#[uniffi::export]
pub fn design_set_public(
    own_raw: Option<String>,
    id: String,
    is_public: bool,
) -> Result<String, CoreError> {
    let mut list = own(&own_raw);
    ds::set_public(&mut list, &id, is_public).map_err(failed)?;
    Ok(dump(&list))
}

/// Copy a built-in design system to the account's own under a new name, which nothing in
/// its list may have. Returns the list's new text and the copy's id.
#[uniffi::export]
pub fn design_copy_builtin(
    own_raw: Option<String>,
    choice_raw: Option<String>,
    id: String,
    name: String,
) -> Result<DesignSaved, CoreError> {
    let mut list = own(&own_raw);
    let id = ds::copy_builtin(&mut list, &id, &name).map_err(failed)?;
    Ok(DesignSaved {
        store: DesignStore {
            own: dump(&list),
            choice: choice_raw.unwrap_or_default(),
        },
        id,
    })
}

/// What the server answers for `GET /v1/public/design-systems`.
#[uniffi::export]
pub fn design_public_list(raw: String) -> Vec<DesignSystem> {
    serde_json::from_str::<Vec<Value>>(&raw)
        .unwrap_or_default()
        .iter()
        .map(to_record)
        .collect()
}

/// Use a design system someone else made public: the account gets its own copy, private
/// and free to change or share, and its new apps use that. Returns the new text of both
/// entries and the copy's id.
#[uniffi::export]
pub fn design_copy_public(
    own_raw: Option<String>,
    choice_raw: Option<String>,
    shared: DesignSystem,
) -> Result<DesignSaved, CoreError> {
    let mut list = own(&own_raw);
    let id = ds::copy_public(&mut list, &to_spec(&shared)).map_err(failed)?;
    let choice = ds::set_choice(choice_raw.as_deref(), &list, Some(&id), None).map_err(failed)?;
    Ok(DesignSaved {
        store: DesignStore {
            own: dump(&list),
            choice: choice.to_string(),
        },
        id,
    })
}

/// The selected design system's text for the system prompt (a section of its own),
/// or nothing when none is selected.
#[uniffi::export]
pub fn design_prompt_section(own_raw: Option<String>, choice_raw: Option<String>) -> String {
    ds::selected(choice_raw.as_deref(), &own(&own_raw))
        .map(|d| ds::design_section(&ds::design_system_text(&d)))
        .unwrap_or_default()
}

/// Run `create_design_system` or `get_design_system` for the model.
#[uniffi::export]
pub fn design_tool(own_raw: Option<String>, name: String, input: String) -> DesignToolResult {
    let input: Value = serde_json::from_str(&input).unwrap_or_default();
    let mut list = own(&own_raw);
    if name == tinker_core::tools::GET_DESIGN_SYSTEM {
        let (content, is_error) = ds::get_tool(&list, &input);
        return DesignToolResult {
            content,
            is_error,
            own: None,
            created: None,
        };
    }
    match ds::design_system_spec(&input) {
        Ok(d) if ds::is_builtin_design_system(&text(&d, "id")) => DesignToolResult {
            content: format!(
                "The name \"{}\" is reserved. Choose another name.",
                text(&d, "name")
            ),
            is_error: true,
            own: None,
            created: None,
        },
        Ok(d) => {
            let label = text(&d, "name");
            ds::keep(&mut list, &d);
            DesignToolResult {
                content: format!("The design system \"{label}\" is saved in the user's library. They can review, edit or delete it in the design systems list (/design-systems)."),
                is_error: false,
                own: Some(dump(&list)),
                created: Some(label),
            }
        }
        Err(e) => DesignToolResult {
            content: e,
            is_error: true,
            own: None,
            created: None,
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shares_and_copies() {
        let made = design_tool(
            None,
            "create_design_system".into(),
            r##"{"name":"Acme","colors":[{"name":"Ink","value":"#111111"}]}"##.into(),
        );
        let raw = design_set_public(made.own, "ds-acme".into(), true).unwrap();
        let acme = |raw: &str| {
            design_list(Some(raw.into()))
                .into_iter()
                .find(|d| d.id == "ds-acme")
                .unwrap()
        };
        assert!(acme(&raw).is_public);
        // Saved from the card, which knows nothing of the flag, it stays public.
        let mut edited = acme(&raw);
        edited.about = "Changed".into();
        edited.is_public = false;
        let saved = design_save(Some(raw), None, Some("ds-acme".into()), edited).unwrap();
        assert!(acme(&saved.store.own).is_public);
        assert!(
            !acme(&design_set_public(Some(saved.store.own), "ds-acme".into(), false).unwrap())
                .is_public
        );

        let list = design_public_list(
            r##"[{"id":"public-abc-nordic","name":"Nordic","owner_name":"Ann",
                  "colors":[{"name":"Ink","value":"#222222"}]}]"##
                .into(),
        );
        assert_eq!(list[0].owner.as_deref(), Some("Ann"));
        assert!(design_public_list("not json".into()).is_empty());
        let copied = design_copy_public(None, None, list[0].clone()).unwrap();
        assert_eq!(copied.id, "ds-nordic");
        let mine = design_list(Some(copied.store.own.clone()));
        assert!(mine
            .iter()
            .any(|d| d.id == "ds-nordic" && !d.is_public && d.owner.is_none()));
        let c = design_choice(Some(copied.store.own), Some(copied.store.choice));
        assert_eq!(c.selected.as_deref(), Some("ds-nordic"));
    }

    #[test]
    fn keeps_edits_and_chooses() {
        let all = design_list(None);
        assert!(all.iter().any(|d| d.builtin));
        let made = design_tool(
            None,
            "create_design_system".into(),
            r##"{"name":"Acme","colors":[{"name":"Ink","value":"#111111"}]}"##.into(),
        );
        let own_raw = made.own.clone();
        assert_eq!(made.created.as_deref(), Some("Acme"));
        let acme = design_list(own_raw.clone())
            .into_iter()
            .find(|d| d.id == "ds-acme")
            .unwrap();
        let picked =
            design_set_choice(own_raw.clone(), None, Some("ds-acme".into()), None).unwrap();
        assert!(design_prompt_section(own_raw.clone(), Some(picked.clone())).contains("Acme"));
        // Renaming the selected one keeps it selected.
        let mut renamed = acme.clone();
        renamed.name = "Acme Two".into();
        let saved = design_save(own_raw, Some(picked), Some("ds-acme".into()), renamed).unwrap();
        assert_eq!(saved.id, "ds-acme-two");
        let c = design_choice(Some(saved.store.own.clone()), Some(saved.store.choice));
        assert_eq!(c.selected.as_deref(), Some("ds-acme-two"));
        assert!(design_delete(Some(saved.store.own), saved.id).len() <= 2);
        assert!(
            design_tool(
                None,
                "get_design_system".into(),
                r#"{"name":"nope"}"#.into()
            )
            .is_error
        );
    }
}
