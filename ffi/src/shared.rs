//! Shared page data: what a published page lets its visitors send back, as the app's
//! `tinker-shared` block declares it (`tinker_core::shared`, read by the server too).

/// The app's declaration as JSON: `{"collections": {...}}`, `{"error": "..."}` when the
/// block is wrong, `None` when the app has none.
#[uniffi::export]
pub fn shared_manifest(html: String) -> Option<String> {
    tinker_core::shared::find(&html).map(|m| match m {
        Ok(m) => serde_json::json!({ "collections": m }).to_string(),
        Err(e) => serde_json::json!({ "error": e }).to_string(),
    })
}
