//! The web, as apps and the model reach it: turning what someone typed into an
//! address, and making a web request (after the host has asked the user).

use base64::Engine;
use reqwest::Url;
use serde_json::{json, Map, Value};
use std::time::Duration;

const SEARCH: &str = "https://duckduckgo.com/?q=";

/// The most a web request may answer with.
const MAX_HTTP_BYTES: usize = 20 * 1024 * 1024;

/// Turn what someone typed into a URL: add `https://` to bare domains and
/// treat anything that doesn't look like an address as a web search.
pub fn normalize(input: &str) -> Result<Url, String> {
    let s = input.trim();
    if s.is_empty() {
        return Err("Enter an address or a search.".into());
    }
    if let Ok(url) = Url::parse(s) {
        if matches!(url.scheme(), "http" | "https") {
            return Ok(url);
        }
        // "localhost:3000" parses with scheme "localhost"; real other schemes are refused.
        if !s.starts_with("localhost") && s.contains("://") {
            return Err("Only http and https addresses can be opened.".into());
        }
    }
    let looks_like_host = !s.contains(char::is_whitespace)
        && (s.contains('.') || s.starts_with("localhost"))
        && !s.ends_with('.');
    let candidate = if looks_like_host {
        let scheme = if s.starts_with("localhost") || s.starts_with("127.") {
            "http"
        } else {
            "https"
        };
        format!("{scheme}://{s}")
    } else {
        let q: String = url_encode(s);
        format!("{SEARCH}{q}")
    };
    Url::parse(&candidate).map_err(|e| format!("Not a valid address: {e}"))
}

fn url_encode(s: &str) -> String {
    percent_encoding::utf8_percent_encode(s, percent_encoding::NON_ALPHANUMERIC).to_string()
}

/// A web request asked for by an app (`tinker.fetch`) or by the model (`http_request`).
#[derive(Clone, Debug, PartialEq)]
pub struct HttpRequest {
    pub url: Url,
    pub method: String,
    pub headers: Map<String, Value>,
    pub body: Option<String>,
    /// Answer with the body in base64 (`encoding: "base64"`), for binary data.
    pub base64: bool,
}

impl HttpRequest {
    /// From the call's arguments: `url`, and optionally `method`, `headers`, `body`, `encoding`.
    pub fn parse(input: &Value) -> Result<Self, String> {
        let url = input["url"]
            .as_str()
            .filter(|u| !u.trim().is_empty())
            .ok_or("Missing `url`.")?;
        let url = Url::parse(url.trim()).map_err(|e| format!("Bad url: {e}"))?;
        if !matches!(url.scheme(), "http" | "https") {
            return Err("Only http and https URLs are allowed.".into());
        }
        let text = |k: &str| input[k].as_str().map(str::to_string);
        Ok(HttpRequest {
            url,
            method: text("method")
                .unwrap_or_else(|| "GET".into())
                .to_uppercase(),
            headers: input["headers"].as_object().cloned().unwrap_or_default(),
            body: text("body"),
            base64: input["encoding"].as_str() == Some("base64"),
        })
    }

    /// The host it goes to, lowercased: what "Always allow" remembers.
    pub fn host(&self) -> String {
        self.url.host_str().unwrap_or_default().to_lowercase()
    }

    /// What the approval prompt shows.
    pub fn detail(&self) -> String {
        format!("{} {}", self.method, self.url)
    }

    /// Send it. Answers `{status, headers, body}`.
    pub async fn send(&self, http: &reqwest::Client) -> Result<Value, String> {
        let method =
            reqwest::Method::from_bytes(self.method.as_bytes()).map_err(|e| e.to_string())?;
        let mut rb = http
            .request(method, self.url.clone())
            .timeout(Duration::from_secs(60));
        for (k, v) in &self.headers {
            if let Some(v) = v.as_str() {
                rb = rb.header(k.as_str(), v);
            }
        }
        if let Some(b) = &self.body {
            rb = rb.body(b.clone());
        }
        let resp = rb.send().await.map_err(|e| e.to_string())?;
        let status = resp.status().as_u16();
        let resp_headers: Map<String, Value> = resp
            .headers()
            .iter()
            .filter_map(|(k, v)| Some((k.to_string(), Value::String(v.to_str().ok()?.to_string()))))
            .collect();
        let bytes = resp.bytes().await.map_err(|e| e.to_string())?;
        if bytes.len() > MAX_HTTP_BYTES {
            return Err(format!("Response is too large ({} bytes).", bytes.len()));
        }
        let body = if self.base64 {
            base64::engine::general_purpose::STANDARD.encode(&bytes)
        } else {
            String::from_utf8_lossy(&bytes).into_owned()
        };
        Ok(json!({ "status": status, "headers": resp_headers, "body": body }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_what_people_type() {
        assert_eq!(
            normalize("www.gepsoft.com").unwrap().as_str(),
            "https://www.gepsoft.com/"
        );
        assert_eq!(
            normalize("https://example.com/a?b=1").unwrap().as_str(),
            "https://example.com/a?b=1"
        );
        assert_eq!(
            normalize("localhost:3000").unwrap().as_str(),
            "http://localhost:3000/"
        );
        assert!(normalize("rust tauri webview")
            .unwrap()
            .as_str()
            .starts_with(SEARCH));
        assert!(normalize("weather").unwrap().as_str().starts_with(SEARCH));
        assert!(normalize("file:///C:/secret.txt").is_err());
        assert!(normalize("javascript://alert(1)").is_err());
        assert!(normalize("  ").is_err());
    }

    #[test]
    fn parses_web_requests() {
        let r = HttpRequest::parse(
            &json!({"url": "https://API.example.com/x", "method": "post", "encoding": "base64"}),
        )
        .unwrap();
        assert_eq!(
            (r.method.as_str(), r.base64, r.host()),
            ("POST", true, "api.example.com".to_string())
        );
        assert_eq!(r.detail(), "POST https://api.example.com/x");
        assert!(HttpRequest::parse(&json!({"url": "file:///etc/passwd"})).is_err());
        assert!(HttpRequest::parse(&json!({})).is_err());
    }
}
