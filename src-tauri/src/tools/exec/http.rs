//! Web requests (the request itself is the shared engine's).

use serde_json::{Map, Value};
use tinker_core::web::HttpRequest;

pub async fn request(
    http: &reqwest::Client,
    url: &reqwest::Url,
    method: &str,
    headers: &Map<String, Value>,
    body: Option<&str>,
    base64: bool,
) -> Result<Value, String> {
    HttpRequest {
        url: url.clone(),
        method: method.to_string(),
        headers: headers.clone(),
        body: body.map(str::to_string),
        base64,
    }
    .send(http)
    .await
}
