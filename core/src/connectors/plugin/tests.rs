use super::compile::{host_matches, Scope};
use super::connector::PluginRef;
use super::discover::discover;
use super::model::{Body, HttpPlugin};
use super::request::{check_args, Ctx};
use super::*;
use crate::connectors::{Access, Connector, Kind, Values};
use serde_json::{json, Value};
use std::{collections::HashSet, path::Path};
use tokio::io::{AsyncReadExt, AsyncWriteExt};

const SAMPLE: &str = r#"
id = "acme"
name = "Acme Tickets"
description = "Tickets of the Acme help desk."
version = "1.0"
publisher = "Acme Corp"
guide = "the Acme help desk. Use acme_list to see open tickets."
allowed_hosts = ["127.0.0.1", "*.acme.example"]

[[fields]]
key = "base_url"
label = "Server"
required = true

[[fields]]
key = "token"
label = "API token"
kind = "password"
required = true

[test]
url = "{{base_url}}/ping"
headers = { Authorization = "Bearer {{token}}" }

[[tools]]
name = "list"
title = "Read tickets"
description = "List tickets."
params = [
  { name = "status", type = "string", enum = ["open", "closed"] },
  { name = "limit", type = "integer" },
]
[tools.http]
url = "{{base_url}}/tickets"
query = { status = "{{args.status}}", limit = "{{args.limit}}" }
headers = { Authorization = "Bearer {{token}}" }
result_path = "items"

[[tools]]
name = "create"
title = "Create a ticket"
description = "Create a ticket."
access = "change"
params = [
  { name = "title", type = "string", required = true },
  { name = "priority", type = "integer" },
]
[tools.http]
method = "POST"
url = "{{base_url}}/tickets"
headers = { Authorization = "Bearer {{token}}" }
body = { title = "{{args.title}}", priority = "{{args.priority}}", source = "tenkts" }
"#;

fn compile(s: &str) -> Result<HttpPlugin, String> {
    HttpPlugin::compile(s, "h".into(), Source::User, Path::new("x/connector.toml"))
}

fn values(base: &str) -> Values {
    [("base_url", base), ("token", "s3cret-token")]
        .into_iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect()
}

#[test]
fn compiles_and_describes_the_sample() {
    let p = compile(SAMPLE).unwrap();
    assert_eq!(p.tools[0].name, "acme_list");
    assert_eq!(p.tools[1].access, Access::Change);
    assert!(p.fields[1].secret());
    let list = &p.tools[0].schema;
    assert_eq!(
        list["properties"]["status"]["enum"],
        json!(["open", "closed"])
    );
    assert_eq!(p.tools[1].schema["required"], json!(["title"]));
}

fn broken(from: &str, to: &str) -> String {
    let s = SAMPLE.replacen(from, to, 1);
    assert_ne!(s, SAMPLE, "test edit did not apply: {from}");
    compile(&s).err().expect("manifest should be refused")
}

#[test]
fn refuses_bad_manifests() {
    assert!(broken("id = \"acme\"", "id = \"ac_me\"").contains("id must be"));
    assert!(broken("[\"127.0.0.1\", \"*.acme.example\"]", "[]").contains("allowed_hosts"));
    assert!(broken("\"127.0.0.1\"", "\"https://acme.example/x\"").contains("not a host name"));
    assert!(broken("\"127.0.0.1\"", "\"*.com\"").contains("top-level"));
    assert!(broken("{{args.status}}", "{{args.nope}}").contains("no parameter"));
    assert!(broken("{{token}}", "{{nofield}}").contains("neither a field"));
    assert!(broken("access = \"change\"\n", "").contains("access = \"change\" or \"send\""));
    assert!(broken("kind = \"password\"", "kind = \"secret\"").contains("kind"));
    assert!(broken("name = \"list\"", "name = \"create\"").contains("appears twice"));
    assert!(broken("title = \"Read tickets\"", "titel = \"Read tickets\"").contains("titel"));
    assert!(broken(
        "headers = { Authorization = \"Bearer {{token}}\" }\nresult_path",
        "headers = { Host = \"x\" }\nresult_path"
    )
    .contains("can't be set"));
}

#[test]
fn the_shipped_example_is_valid() {
    let text = include_str!("../../../../examples/connectors/helpdesk/connector.toml");
    let p = compile(text).unwrap();
    assert_eq!(p.tools.len(), 3);
    assert!(p.test.is_some());
}

#[test]
fn the_tutorial_example_is_valid_and_covers_every_feature() {
    let text = include_str!("../../../../examples/connectors/tutorial/connector.toml");
    let p = compile(text).unwrap();
    let kinds: Vec<Kind> = p.fields.iter().map(|f| f.kind).collect();
    for k in [
        Kind::Text,
        Kind::Number,
        Kind::Select,
        Kind::Bool,
        Kind::Password,
    ] {
        assert!(kinds.contains(&k), "no {k:?} field");
    }
    let access: Vec<Access> = p.tools.iter().map(|t| t.access).collect();
    for a in [Access::Read, Access::Change, Access::Send] {
        assert!(access.contains(&a));
    }
    let methods: HashSet<_> = p.tools.iter().map(|t| t.http.method.as_str()).collect();
    assert_eq!(
        methods,
        ["GET", "POST", "PUT", "DELETE"].into_iter().collect()
    );
    assert!(p
        .tools
        .iter()
        .any(|t| matches!(t.http.body, Some(Body::Form(_)))));
    assert!(p.tools.iter().any(|t| !t.http.result_path.is_empty()));
    assert!(p.test.is_some());
}

#[test]
fn host_rules() {
    assert!(host_matches("acme.example", "acme.example"));
    assert!(host_matches("*.acme.example", "tickets.acme.example"));
    assert!(host_matches("*.acme.example", "a.b.acme.example"));
    assert!(!host_matches("*.acme.example", "acme.example"));
    assert!(!host_matches("*.acme.example", "evilacme.example"));
    assert!(!host_matches("acme.example", "acme.example.evil.com"));

    let p = compile(SAMPLE).unwrap();
    let url = |s: &str| reqwest::Url::parse(s).unwrap();
    assert!(p.check_url(&url("https://tickets.acme.example/x")).is_ok());
    assert!(p.check_url(&url("http://127.0.0.1:8080/x")).is_ok());
    assert!(p.check_url(&url("http://tickets.acme.example/x")).is_err()); // plain http
    assert!(p.check_url(&url("https://evil.example/x")).is_err());
    assert!(p
        .check_url(&url("https://user:pw@tickets.acme.example/"))
        .is_err());
    assert!(p
        .check_url(&url("https://tickets.acme.example@evil.example/"))
        .is_err());
}

#[test]
fn checks_arguments() {
    let p = compile(SAMPLE).unwrap();
    let t = &p.tools[1];
    assert!(check_args(&t.params, &json!({ "title": "x", "priority": 2 })).is_ok());
    assert!(check_args(&t.params, &json!({}))
        .unwrap_err()
        .contains("Missing"));
    assert!(
        check_args(&t.params, &json!({ "title": "x", "priority": "high" }))
            .unwrap_err()
            .contains("integer")
    );
    assert!(check_args(&t.params, &json!({ "title": "x", "oops": 1 }))
        .unwrap_err()
        .contains("Unknown"));
    let l = &p.tools[0];
    assert!(check_args(&l.params, &json!({ "status": "weird" }))
        .unwrap_err()
        .contains("one of"));
    assert!(check_args(&l.params, &Value::Null).is_ok());
}

#[test]
fn json_body_keeps_types_and_drops_missing() {
    let p = compile(SAMPLE).unwrap();
    let t = &p.tools[1];
    let fields: HashSet<String> = p.fields.iter().map(|f| f.key.to_string()).collect();
    let scope = Scope {
        fields: &fields,
        params: &t.params,
    };
    let Some(Body::Json(body)) = &t.http.body else {
        panic!("json body")
    };
    let v = values("http://x");
    let args = json!({ "title": "Printer", "priority": 3 });
    let out = Ctx {
        values: &v,
        args: &args,
    }
    .json(body, &scope)
    .unwrap();
    assert_eq!(
        out,
        json!({ "title": "Printer", "priority": 3, "source": "tenkts" })
    );
    let args = json!({ "title": "Printer" });
    let out = Ctx {
        values: &v,
        args: &args,
    }
    .json(body, &scope)
    .unwrap();
    assert_eq!(out, json!({ "title": "Printer", "source": "tenkts" }));
}

/// One-shot HTTP server: records the request, answers with `reply`.
async fn serve(status: &str, reply: &str) -> (String, tokio::task::JoinHandle<String>) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    let (status, reply) = (status.to_string(), reply.to_string());
    let task = tokio::spawn(async move {
        let (mut s, _) = listener.accept().await.unwrap();
        let mut buf = vec![0u8; 8192];
        let n = s.read(&mut buf).await.unwrap();
        let resp = format!(
            "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{reply}",
            reply.len()
        );
        s.write_all(resp.as_bytes()).await.unwrap();
        String::from_utf8_lossy(&buf[..n]).into_owned()
    });
    (base, task)
}

#[tokio::test]
async fn calls_the_service() {
    let p: &'static HttpPlugin = Box::leak(Box::new(compile(SAMPLE).unwrap()));
    let c = PluginRef::new(p);

    // A read: query from the arguments, secret in the header, result_path applied.
    let (base, req) = serve("200 OK", r#"{"items":[{"id":1}],"total":1}"#).await;
    let out = c
        .call(
            "acme_list",
            &values(&base),
            &json!({ "status": "open", "limit": 5 }),
        )
        .await
        .unwrap();
    assert_eq!(out, json!({ "result": [{ "id": 1 }] }));
    let req = req.await.unwrap();
    assert!(
        req.starts_with("GET /tickets?limit=5&status=open ")
            || req.starts_with("GET /tickets?status=open&limit=5 "),
        "{req}"
    );
    assert!(req
        .to_ascii_lowercase()
        .contains("authorization: bearer s3cret-token"));

    // A write: JSON body.
    let (base, req) = serve("201 Created", r#"{"id":7}"#).await;
    let out = c
        .call(
            "acme_create",
            &values(&base),
            &json!({ "title": "Printer", "priority": 2 }),
        )
        .await
        .unwrap();
    assert_eq!(out, json!({ "id": 7 }));
    let req = req.await.unwrap();
    assert!(req.starts_with("POST /tickets "));
    assert!(req.contains(r#""priority":2"#) && req.contains(r#""title":"Printer""#));

    // The test request.
    let (base, _) = serve("200 OK", "{}").await;
    assert!(c.test(&values(&base)).await.unwrap().contains("answered"));
}

#[tokio::test]
async fn refuses_other_hosts_redirects_and_hides_secrets() {
    let p: &'static HttpPlugin = Box::leak(Box::new(compile(SAMPLE).unwrap()));
    let c = PluginRef::new(p);

    // A server address outside allowed_hosts is never contacted.
    let err = c
        .call("acme_list", &values("https://evil.example"), &json!({}))
        .await
        .unwrap_err();
    assert!(err.contains("not one of the hosts"), "{err}");

    // Redirects are not followed.
    let (base, _) = serve("302 Found", "").await;
    let err = c
        .call("acme_list", &values(&base), &json!({}))
        .await
        .unwrap_err();
    assert!(err.contains("redirect"), "{err}");

    // A server that echoes the token in its error does not leak it to the model.
    let (base, _) = serve("401 Unauthorized", r#"{"error":"bad token s3cret-token"}"#).await;
    let err = c
        .call("acme_list", &values(&base), &json!({}))
        .await
        .unwrap_err();
    assert!(
        err.contains("HTTP 401") && !err.contains("s3cret-token"),
        "{err}"
    );
}

#[test]
fn discovers_plugins_and_reports_problems() {
    let root =
        std::env::temp_dir().join(format!("tenkts-plugins-{}", uuid::Uuid::new_v4().simple()));
    let (machine, user) = (root.join("machine"), root.join("user"));
    let put = |dir: &Path, name: &str, text: &str| {
        std::fs::create_dir_all(dir.join(name)).unwrap();
        std::fs::write(dir.join(name).join(MANIFEST), text).unwrap();
    };
    put(&machine, "acme", SAMPLE);
    put(&user, "acme-copy", SAMPLE); // same id: the machine-wide one wins
    put(&user, "broken", "id = \"x\"");
    put(
        &user,
        "email",
        &SAMPLE.replace("id = \"acme\"", "id = \"email\""),
    );
    put(
        &user,
        "mine",
        &SAMPLE.replace("id = \"acme\"", "id = \"mine\""),
    );
    std::fs::create_dir_all(user.join("empty")).unwrap(); // no manifest: ignored

    let dirs = vec![(machine, Source::Machine), (user, Source::User)];
    let (found, problems) = discover(&dirs, &|id| id == "email");
    let ids: Vec<_> = found.iter().map(|p| (p.id(), p.0.meta.source)).collect();
    assert_eq!(ids, vec![("acme", Source::Machine), ("mine", Source::User)]);
    assert_eq!(problems.len(), 3, "{problems:?}");
    assert!(problems
        .iter()
        .any(|p| p.error.contains("already provided")));
    assert!(problems.iter().any(|p| p.error.contains("built-in")));
    assert!(problems.iter().any(|p| p.path.contains("broken")));

    // Scanning again reuses what was compiled.
    let (again, _) = discover(&dirs, &|id| id == "email");
    assert!(std::ptr::eq(again[0], found[0]));
    // A missing folder is not an error.
    assert!(discover(&[(root.join("nope"), Source::User)], &|_| false)
        .1
        .is_empty());
    let _ = std::fs::remove_dir_all(root);
}
