//! Custom themes the model designs (`create_theme`), as on the desktop
//! (`tinker_core::theme`): the call is checked and normalised, and the
//! iOS app gets the `--tk-*` tokens running apps use.

use crate::{failed, CoreError};
use serde_json::Value;
use std::collections::HashMap;
use tinker_core::theme;

/// Check a `create_theme` input (JSON) and return the theme to keep (JSON).
/// A `logo_url` is not fetched here: the app downloads it and passes the
/// bytes to `logo_data_uri`.
#[uniffi::export]
pub fn check_theme(input: String) -> Result<String, CoreError> {
    let input: Value = serde_json::from_str(&input)
        .map_err(|e| failed(format!("The input was not valid JSON: {e}")))?;
    theme::theme_spec(&input)
        .map(|v| v.to_string())
        .map_err(failed)
}

/// A logo image (PNG, JPEG, WebP, GIF or a safe SVG) as a `data:` URI.
#[uniffi::export]
pub fn logo_data_uri(bytes: Vec<u8>) -> Result<String, CoreError> {
    theme::image_data_uri(&bytes).map_err(failed)
}

/// The `--tk-*` tokens of a kept theme for the light or dark appearance.
#[uniffi::export]
pub fn custom_theme_tokens(spec: String, dark: bool) -> HashMap<String, String> {
    let spec: Value = serde_json::from_str(&spec).unwrap_or(Value::Null);
    theme::tokens(&spec, dark).into_iter().collect()
}
