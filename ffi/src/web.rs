//! The web for apps on iOS (`tinker.fetch`, `tinker.browse`) and for the model
//! (`http_request`, `open_url`): the shared engine's rules, after the app has
//! asked the user.

use crate::{failed, model::http, CoreError};
use serde_json::Value;
use tinker_core::image_fit;
use tinker_core::web::{self, HttpRequest};

/// What the approval prompt for a web request shows.
#[derive(Debug, PartialEq, Eq, uniffi::Record)]
pub struct WebRequestInfo {
    /// Lowercased: what "Always allow" remembers.
    pub host: String,
    /// `GET https://…`
    pub detail: String,
}

fn parse(input: &str) -> Result<HttpRequest, CoreError> {
    let v: Value =
        serde_json::from_str(input).map_err(|e| failed(format!("Bad arguments: {e}")))?;
    HttpRequest::parse(&v).map_err(failed)
}

/// Check a web request's arguments (JSON: `url`, `method`, `headers`, `body`, `encoding`).
#[uniffi::export]
pub fn web_request_info(input: String) -> Result<WebRequestInfo, CoreError> {
    let r = parse(&input)?;
    Ok(WebRequestInfo {
        host: r.host(),
        detail: r.detail(),
    })
}

/// Send a web request; answers JSON `{status, headers, body}`.
#[uniffi::export(async_runtime = "tokio")]
pub async fn web_request(input: String) -> Result<String, CoreError> {
    let r = parse(&input)?;
    let out = r.send(&http()).await.map_err(failed)?;
    Ok(out.to_string())
}

/// Send one of the model's web requests (`http_request`); answers JSON
/// `{status, headers, body}` as `web_request` does, except that a picture comes
/// back in base64 (`encoding: "base64"`), scaled down and re-encoded as a JPEG
/// when it is larger than `max_kb` (held between 10 and 150), as on the desktop
/// (`tinker_core::image_fit`). Such an answer should not be cut short.
#[uniffi::export(async_runtime = "tokio")]
pub async fn web_request_for_model(input: String, max_kb: u32) -> Result<String, CoreError> {
    let mut r = parse(&input)?;
    // In base64 whatever was asked, so a picture can be shrunk (`for_model` turns text back).
    let asked = std::mem::replace(&mut r.base64, true);
    let out = r.send(&http()).await.map_err(failed)?;
    let max = image_fit::clamp_web_image_kb(max_kb) as usize * 1024;
    let v = tokio::task::spawn_blocking(move || image_fit::for_model(out, max, asked))
        .await
        .map_err(|e| failed(format!("Could not read the answer: {e}")))?;
    Ok(v.to_string())
}

/// The size, in KB, a web picture is held to unless the user sets another (Settings).
#[uniffi::export]
pub fn web_image_kb_default() -> u32 {
    image_fit::WEB_IMAGE_KB_DEFAULT
}

/// What someone typed, as a web address (bare domains get `https://`; anything
/// else becomes a web search). Only http and https.
#[uniffi::export]
pub fn normalize_url(input: String) -> Result<String, CoreError> {
    web::normalize(&input)
        .map(|u| u.to_string())
        .map_err(failed)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn checks_requests_and_addresses() {
        let info = web_request_info(r#"{"url":"https://Example.com/a"}"#.into()).unwrap();
        assert_eq!(info.host, "example.com");
        assert_eq!(info.detail, "GET https://example.com/a");
        assert!(web_request_info(r#"{"url":"ftp://x"}"#.into()).is_err());
        assert_eq!(
            normalize_url("example.com".into()).unwrap(),
            "https://example.com/"
        );
        assert!(normalize_url("file:///etc".into()).is_err());
    }

    /// A one-answer server on this machine; its address.
    async fn serve(ctype: &'static str, body: Vec<u8>) -> String {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        tokio::spawn(async move {
            let (mut s, _) = listener.accept().await.unwrap();
            let mut buf = [0u8; 4096];
            let _ = s.read(&mut buf).await;
            let head = format!(
                "HTTP/1.1 200 OK\r\ncontent-type: {ctype}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n",
                body.len()
            );
            s.write_all(head.as_bytes()).await.unwrap();
            s.write_all(&body).await.unwrap();
        });
        format!("http://{addr}/x")
    }

    #[tokio::test]
    async fn model_requests_keep_text_and_send_pictures_in_base64() {
        let url = serve("text/plain", b"hello".to_vec()).await;
        let out = web_request_for_model(format!(r#"{{"url":"{url}"}}"#), 75)
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["body"], "hello");
        assert!(v.get("encoding").is_none());

        // Not a picture it can read, and over the limit: left out rather than cut.
        let url = serve("image/png", vec![7u8; 20_000]).await;
        let out = web_request_for_model(format!(r#"{{"url":"{url}"}}"#), 1)
            .await
            .unwrap();
        let v: Value = serde_json::from_str(&out).unwrap();
        assert_eq!(v["encoding"], "base64");
        assert_eq!(v["body"], "");
        assert!(v["image"]["note"].as_str().unwrap().contains("10 KB"));
    }
}
