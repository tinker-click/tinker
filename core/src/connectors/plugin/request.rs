//! Running a tool: filling in its web request, sending it and reading the answer.

use super::compile::{host_matches, is_loopback, parse_template, scalar_text, Scope};
use super::model::{Body, Http, HttpPlugin, Param, Piece, Template, ToolDef};
use crate::connectors::Values;
use serde_json::{json, Map, Value};
use std::{sync::OnceLock, time::Duration};

const MAX_RESPONSE_BYTES: usize = 2_000_000;

const MAX_TEXT_RESULT: usize = 200_000;

const TIMEOUT: Duration = Duration::from_secs(30);

fn client() -> &'static reqwest::Client {
    static CLIENT: OnceLock<reqwest::Client> = OnceLock::new();
    CLIENT.get_or_init(|| {
        reqwest::Client::builder()
            .user_agent(concat!("TenKts/", env!("CARGO_PKG_VERSION")))
            .connect_timeout(Duration::from_secs(15))
            .timeout(TIMEOUT)
            // A redirect could leave the hosts the user approved.
            .redirect(reqwest::redirect::Policy::none())
            .build()
            .expect("http client")
    })
}

/// Everything but unreserved characters, for an argument inside a url.
const ENCODE: &percent_encoding::AsciiSet = &percent_encoding::NON_ALPHANUMERIC
    .remove(b'-')
    .remove(b'.')
    .remove(b'_')
    .remove(b'~');

pub(super) struct Ctx<'a> {
    pub(super) values: &'a Values,
    pub(super) args: &'a Value,
}

impl Ctx<'_> {
    fn arg(&self, name: &str) -> Option<&Value> {
        self.args.get(name).filter(|v| !v.is_null())
    }

    /// The text of one placeholder; `None` for an optional argument not given.
    fn piece(&self, p: &Piece, encode: bool) -> Option<String> {
        match p {
            Piece::Lit(s) => Some(s.clone()),
            Piece::Field(k) => Some(self.values.get(k).cloned().unwrap_or_default()),
            Piece::Arg(a) => {
                let s = scalar_text(self.arg(a)?)?;
                Some(if encode {
                    percent_encoding::utf8_percent_encode(&s, ENCODE).to_string()
                } else {
                    s
                })
            }
        }
    }

    fn text(&self, t: &Template, encode: bool) -> Option<String> {
        t.iter().map(|p| self.piece(p, encode)).collect()
    }

    /// A JSON body: a string that is exactly one `{{args.x}}` keeps the
    /// argument's type, and anything that refers to an argument not given is
    /// left out.
    pub(super) fn json(&self, v: &Value, scope: &Scope) -> Option<Value> {
        match v {
            Value::String(s) => {
                let t = parse_template(s, scope).ok()?;
                if let [Piece::Arg(a)] = t.as_slice() {
                    return self.arg(a).cloned();
                }
                self.text(&t, false).map(Value::String)
            }
            Value::Array(a) => Some(Value::Array(
                a.iter().filter_map(|v| self.json(v, scope)).collect(),
            )),
            Value::Object(m) => Some(Value::Object(
                m.iter()
                    .filter_map(|(k, v)| Some((k.clone(), self.json(v, scope)?)))
                    .collect(),
            )),
            other => Some(other.clone()),
        }
    }
}

pub(super) fn check_args(params: &[Param], args: &Value) -> Result<(), String> {
    let empty = Map::new();
    let obj = match args {
        Value::Object(o) => o,
        Value::Null => &empty,
        _ => return Err("Tool arguments must be an object.".into()),
    };
    for key in obj.keys() {
        if !params.iter().any(|p| &p.name == key) {
            let known: Vec<&str> = params.iter().map(|p| p.name.as_str()).collect();
            return Err(format!(
                "Unknown argument `{key}`. This tool takes: {}.",
                if known.is_empty() {
                    "none".into()
                } else {
                    known.join(", ")
                }
            ));
        }
    }
    for p in params {
        match obj.get(&p.name).filter(|v| !v.is_null()) {
            None if p.required => return Err(format!("Missing argument `{}`.", p.name)),
            None => {}
            Some(v) => {
                if !p.ty.accepts(v) {
                    return Err(format!("Argument `{}` must be a {}.", p.name, p.ty.name()));
                }
                if let (false, Some(s)) = (p.options.is_empty(), v.as_str()) {
                    if !p.options.iter().any(|o| o == s) {
                        return Err(format!(
                            "Argument `{}` must be one of: {}.",
                            p.name,
                            p.options.join(", ")
                        ));
                    }
                }
            }
        }
    }
    Ok(())
}

fn snippet(s: &str) -> String {
    let s: String = s
        .chars()
        .filter(|c| !c.is_control() || *c == ' ')
        .take(300)
        .collect();
    s.trim().to_string()
}

impl HttpPlugin {
    pub(super) fn tool(&self, name: &str) -> Option<&ToolDef> {
        self.tools.iter().find(|t| t.name == name)
    }

    pub(super) fn check_url(&self, url: &reqwest::Url) -> Result<(), String> {
        if !url.username().is_empty() || url.password().is_some() {
            return Err("The address must not contain a user name or password.".into());
        }
        let host = url
            .host_str()
            .ok_or("The address has no host.")?
            .to_ascii_lowercase();
        let host = host.trim_end_matches('.');
        match url.scheme() {
            "https" => {}
            "http" if is_loopback(host) => {}
            _ => {
                return Err(format!(
                    "{host}: only https is allowed (http only for this computer)."
                ))
            }
        }
        if !self.hosts.iter().any(|p| host_matches(p, host)) {
            return Err(format!(
                "{host} is not one of the hosts this connector may call ({}). Check the server address in /connectors.",
                self.hosts.join(", ")
            ));
        }
        Ok(())
    }

    pub(super) async fn request(
        &self,
        http: &Http,
        scope: &Scope<'_>,
        values: &Values,
        args: &Value,
    ) -> Result<Value, String> {
        let ctx = Ctx { values, args };
        let url_text = ctx
            .text(&http.url, true)
            .ok_or("The address is incomplete.")?;
        let mut url = reqwest::Url::parse(url_text.trim()).map_err(|e| {
            format!(
                "The address `{}` is not valid: {e}. Check the settings in /connectors.",
                url_text.trim()
            )
        })?;
        self.check_url(&url)?;

        let pairs: Vec<(String, String)> = http
            .query
            .iter()
            .filter_map(|(k, t)| Some((k.clone(), ctx.text(t, false)?)))
            .collect();
        if !pairs.is_empty() {
            url.query_pairs_mut().extend_pairs(&pairs);
        }

        let mut rb = client().request(http.method.clone(), url);
        for (k, t) in &http.headers {
            if let Some(v) = ctx.text(t, false) {
                let value = reqwest::header::HeaderValue::from_str(&v)
                    .map_err(|_| format!("The value for header `{k}` is not valid."))?;
                rb = rb.header(k.as_str(), value);
            }
        }
        match &http.body {
            Some(Body::Json(v)) => rb = rb.json(&ctx.json(v, scope).unwrap_or(json!({}))),
            Some(Body::Form(items)) => {
                let form: Vec<(String, String)> = items
                    .iter()
                    .filter_map(|(k, t)| Some((k.clone(), ctx.text(t, false)?)))
                    .collect();
                rb = rb.form(&form);
            }
            None => {}
        }

        let resp = rb.send().await.map_err(|e| e.without_url().to_string())?;
        let status = resp.status();
        let bytes = resp
            .bytes()
            .await
            .map_err(|e| e.without_url().to_string())?;
        if bytes.len() > MAX_RESPONSE_BYTES {
            return Err(format!("The answer is too large ({} bytes).", bytes.len()));
        }
        if status.is_redirection() {
            return Err(format!(
                "The server answered with a redirect (HTTP {}), which is not followed.",
                status.as_u16()
            ));
        }
        if !status.is_success() {
            return Err(format!(
                "{} answered HTTP {}: {}",
                self.name,
                status.as_u16(),
                snippet(&String::from_utf8_lossy(&bytes))
            ));
        }
        if bytes.is_empty() {
            return Ok(json!({ "status": status.as_u16() }));
        }
        let mut value = match serde_json::from_slice::<Value>(&bytes) {
            Ok(v) => v,
            Err(_) => {
                let t = String::from_utf8_lossy(&bytes);
                json!({ "text": t.chars().take(MAX_TEXT_RESULT).collect::<String>() })
            }
        };
        for step in &http.result_path {
            let next = match &value {
                Value::Object(m) => m.get(step).cloned(),
                Value::Array(a) => step.parse::<usize>().ok().and_then(|i| a.get(i).cloned()),
                _ => None,
            };
            value =
                next.ok_or_else(|| format!("The answer has no `{}`.", http.result_path.join(".")))?;
        }
        Ok(if value.is_object() {
            value
        } else {
            json!({ "result": value })
        })
    }

    /// Hide secrets that a server or the network layer may echo back.
    pub(super) fn redact(&self, mut e: String, values: &Values) -> String {
        for f in self.fields.iter().filter(|f| f.secret()) {
            if let Some(v) = values.get(f.key).filter(|v| v.len() >= 4) {
                e = e.replace(v.as_str(), "•••");
            }
        }
        e
    }
}
