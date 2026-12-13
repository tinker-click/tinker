use super::imap_tools::{header_summary, html_body, imap_date};
use super::smtp::recipients;
use super::*;
use crate::connectors::{Connector, Values};
use serde_json::json;
use std::io::Write;

#[test]
fn formats_search_dates() {
    assert_eq!(imap_date("2025-03-07").unwrap(), "7-Mar-2025");
    assert!(imap_date("2025-13-01").is_err());
    assert!(imap_date("yesterday").is_err());
    assert!(imap_date("2025-1-1-1").is_err());
}

#[test]
fn validates_settings() {
    let mut v = Values::new();
    for (k, val) in [
        ("address", "a@example.com"),
        ("imap_host", "imap.example.com"),
        ("imap_security", "ssl"),
        ("smtp_host", "smtp.example.com"),
        ("smtp_security", "starttls"),
    ] {
        v.insert(k.into(), val.into());
    }
    assert!(Email.validate(&v).is_ok());
    v.insert("imap_security".into(), "none".into());
    assert!(Email.validate(&v).is_err(), "plain IMAP to a remote host");
    v.insert("imap_host".into(), "localhost".into());
    assert!(Email.validate(&v).is_ok(), "plain IMAP to this computer");
    v.insert("smtp_host".into(), "smtp.example.com:587".into());
    assert!(Email.validate(&v).is_err());
}

#[test]
fn summarises_headers() {
    let raw = b"From: Ann <ann@example.com>\r\nTo: bob@example.com\r\nSubject: Hello\r\nDate: Tue, 7 Mar 2025 10:00:00 +0000\r\nMessage-ID: <1@example.com>\r\n\r\n";
    let m = header_summary(raw);
    assert_eq!(m["subject"], "Hello");
    assert_eq!(m["from"][0]["address"], "ann@example.com");
    assert_eq!(m["from"][0]["name"], "Ann");
    assert_eq!(m["message_id"], "1@example.com");
}

/// A scripted IMAP server on this computer, enough for the tools to run
/// against over a real socket (unencrypted is allowed for localhost).
fn fake_imap() -> u16 {
    use std::io::{BufRead, BufReader};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let port = listener.local_addr().unwrap().port();
    std::thread::spawn(move || {
        for stream in listener.incoming().flatten() {
            std::thread::spawn(move || {
                let mut out = stream.try_clone().unwrap();
                out.write_all(b"* OK ready\r\n").unwrap();
                let hdr = |n: u32| {
                    format!(
                        "From: Ann <ann@example.com>\r\nTo: me@example.com\r\nSubject: Message {n}\r\nDate: Tue, 7 Mar 2025 10:0{n}:00 +0000\r\nMessage-ID: <{n}@example.com>\r\n\r\n"
                    )
                };
                let full = |n: u32| format!("{}Hello number {n}.\r\n", hdr(n));
                for line in BufReader::new(stream).lines().map_while(Result::ok) {
                    let (tag, cmd) = line.split_once(' ').unwrap_or((&line, ""));
                    let ok = |extra: &str| format!("{extra}{tag} OK done\r\n");
                    let reply = if cmd.starts_with("LOGIN") {
                        if cmd.contains("secret") {
                            ok("")
                        } else {
                            format!("{tag} NO bad login\r\n")
                        }
                    } else if cmd.starts_with("LIST") {
                        ok("* LIST (\\HasNoChildren) \"/\" \"INBOX\"\r\n")
                    } else if cmd.starts_with("EXAMINE") || cmd.starts_with("SELECT") {
                        ok("* 2 EXISTS\r\n* 0 RECENT\r\n* FLAGS (\\Seen)\r\n")
                    } else if cmd.starts_with("UID SEARCH") {
                        assert!(cmd.contains("ALL") || cmd.contains("FROM \"ann\""), "{cmd}");
                        ok("* SEARCH 1 2\r\n")
                    } else if cmd.starts_with("UID FETCH") && cmd.contains("BODY.PEEK[HEADER]") {
                        let one = |n: u32| {
                            let h = hdr(n);
                            let flags = if n == 1 { "\\Seen" } else { "" };
                            format!(
                                "* {n} FETCH (UID {n} FLAGS ({flags}) RFC822.SIZE 99 BODY[HEADER] {{{}}}\r\n{h})\r\n",
                                h.len()
                            )
                        };
                        ok(&format!("{}{}", one(2), one(1)))
                    } else if cmd.starts_with("UID FETCH") {
                        let m = full(1);
                        ok(&format!(
                            "* 1 FETCH (UID 1 FLAGS () BODY[] {{{}}}\r\n{m})\r\n",
                            m.len()
                        ))
                    } else if cmd.starts_with("UID STORE") {
                        assert!(cmd.contains("+FLAGS.SILENT (\\Seen)"), "{cmd}");
                        ok("")
                    } else if cmd.starts_with("LOGOUT") {
                        format!("* BYE bye\r\n{tag} OK done\r\n")
                    } else {
                        format!("{tag} BAD unknown\r\n")
                    };
                    out.write_all(reply.as_bytes()).unwrap();
                }
            });
        }
    });
    port
}

fn local_values(port: u16, password: &str) -> Values {
    [
        ("address", "me@example.com"),
        ("password", password),
        ("imap_host", "127.0.0.1"),
        ("imap_port", &port.to_string()),
        ("imap_security", "none"),
        ("smtp_host", "127.0.0.1"),
        ("smtp_port", "1"),
        ("smtp_security", "none"),
    ]
    .into_iter()
    .map(|(k, v)| (k.to_string(), v.to_string()))
    .collect()
}

#[test]
fn talks_imap_end_to_end() {
    let port = fake_imap();
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()
        .unwrap();
    rt.block_on(async {
        let v = local_values(port, "secret");
        let folders = Email
            .call("email_list_folders", &v, &json!({}))
            .await
            .unwrap();
        assert_eq!(folders["folders"][0]["name"], "INBOX");

        let list = Email
            .call("email_list_messages", &v, &json!({ "limit": 5 }))
            .await
            .unwrap();
        assert_eq!(list["total"], 2);
        assert_eq!(list["messages"][0]["uid"], 2, "newest first");
        assert_eq!(list["messages"][0]["subject"], "Message 2");
        assert_eq!(list["messages"][0]["seen"], false);
        assert_eq!(list["messages"][1]["seen"], true);
        assert_eq!(list["messages"][1]["from"][0]["address"], "ann@example.com");

        let found = Email
            .call("email_search", &v, &json!({ "from": "ann" }))
            .await
            .unwrap();
        assert_eq!(found["messages"].as_array().unwrap().len(), 2);

        let msg = Email
            .call("email_read_message", &v, &json!({ "uid": 1 }))
            .await
            .unwrap();
        assert!(msg["body"].as_str().unwrap().contains("Hello number 1."));
        assert_eq!(msg["subject"], "Message 1");

        Email
            .call("email_mark", &v, &json!({ "uid": 1, "seen": true }))
            .await
            .unwrap();
        assert!(Email
            .call("email_mark", &v, &json!({ "uid": 1 }))
            .await
            .is_err());
        assert!(Email
            .call("email_read_message", &v, &json!({}))
            .await
            .is_err());

        let bad = local_values(port, "wrong");
        let err = Email
            .call("email_list_folders", &bad, &json!({}))
            .await
            .unwrap_err();
        assert!(err.contains("Login failed"), "{err}");
    });
}

#[test]
fn cleans_html_and_embeds_inline_pictures() {
    // 1x1 transparent PNG
    let png = "iVBORw0KGgoAAAANSUhEUgAAAAEAAAABCAYAAAAfFcSJAAAADUlEQVR42mNkYPhfDwAChwGA60e6kgAAAABJRU5ErkJggg==";
    let raw = format!(
        "From: a@example.com\r\nSubject: Hi\r\nMIME-Version: 1.0\r\nContent-Type: multipart/related; boundary=B\r\n\r\n\
--B\r\nContent-Type: text/html; charset=utf-8\r\n\r\n\
<html><body onload=\"x()\"><p style=\"color:red\">Hello <b>world</b></p><script>alert(1)</script>\
<img src=\"cid:logo1\"><img src=\"https://tracker.example/p.gif\"><a href=\"javascript:alert(1)\">x</a>\
<iframe src=\"https://evil.example\"></iframe></body></html>\r\n\
--B\r\nContent-Type: image/png\r\nContent-ID: <logo1>\r\nContent-Transfer-Encoding: base64\r\n\r\n{png}\r\n--B--\r\n"
    );
    let msg = mail_parser::MessageParser::default()
        .parse(raw.as_bytes())
        .unwrap();
    let (html, remote) = html_body(&msg);
    let html = html.expect("has html");
    assert!(html.contains("<b>world</b>") && html.contains("color:red"));
    assert!(!html.contains("script") && !html.contains("onload") && !html.contains("iframe"));
    assert!(!html.contains("javascript:") && !html.contains("tracker.example"));
    assert!(html.contains("src=\"data:image/png;base64,"), "{html}");
    assert_eq!(remote, 1);

    // Text-only mail has no HTML part.
    let plain = mail_parser::MessageParser::default()
        .parse(&b"From: a@example.com\r\nSubject: t\r\n\r\njust text\r\n"[..])
        .unwrap();
    assert_eq!(html_body(&plain).0, None);
}

#[test]
fn rejects_bad_recipients() {
    assert!(recipients(&json!({ "to": ["not an address"] }), "to").is_err());
    assert_eq!(
        recipients(&json!({ "to": ["a@b.co"] }), "to")
            .unwrap()
            .len(),
        1
    );
}
