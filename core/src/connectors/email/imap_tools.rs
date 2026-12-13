//! The IMAP tools: folders, listing, searching, reading and flagging messages.

use super::tls::Io;
use mail_parser::MimeHeaders;
use serde_json::{json, Value};

const DEFAULT_LIMIT: usize = 25;

const MAX_LIMIT: usize = 100;

const DEFAULT_BODY_CHARS: usize = 20_000;

pub(super) type Session = imap::Session<Box<dyn Io>>;

pub(super) fn imap_err(e: imap::Error) -> String {
    e.to_string()
}

fn folder_arg(args: &Value) -> Result<String, String> {
    let f = args["folder"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
        .unwrap_or("INBOX");
    if f.chars().any(|c| c.is_control()) {
        return Err("Bad folder name.".into());
    }
    Ok(f.to_string())
}

fn limit_arg(args: &Value) -> usize {
    args["limit"]
        .as_u64()
        .map_or(DEFAULT_LIMIT, |n| (n as usize).clamp(1, MAX_LIMIT))
}

fn uid_arg(args: &Value) -> Result<u32, String> {
    args["uid"]
        .as_u64()
        .and_then(|n| u32::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or_else(|| {
            "Give the message `uid` (a positive number from the message list).".to_string()
        })
}

pub(super) fn list_folders(s: &mut Session) -> Result<Value, String> {
    let names = s.list(Some(""), Some("*")).map_err(imap_err)?;
    let mut out: Vec<Value> = names
        .iter()
        .filter(|n| {
            !n.attributes()
                .iter()
                .any(|a| matches!(a, imap::types::NameAttribute::NoSelect))
        })
        .map(|n| json!({ "name": n.name(), "delimiter": n.delimiter() }))
        .collect();
    out.sort_by(|a, b| a["name"].as_str().cmp(&b["name"].as_str()));
    Ok(json!({ "folders": out }))
}

pub(super) fn list_messages(s: &mut Session, args: &Value) -> Result<Value, String> {
    let folder = folder_arg(args)?;
    let mailbox = s.examine(&folder).map_err(imap_err)?;
    let query = if args["unread_only"].as_bool() == Some(true) {
        "UNSEEN"
    } else {
        "ALL"
    };
    let offset = args["offset"].as_u64().unwrap_or(0) as usize;
    summaries(s, &folder, mailbox.exists, query, offset, limit_arg(args))
}

pub(super) fn search(s: &mut Session, args: &Value) -> Result<Value, String> {
    let folder = folder_arg(args)?;
    let mailbox = s.examine(&folder).map_err(imap_err)?;
    let mut parts: Vec<String> = Vec::new();
    let mut unicode = false;
    let mut quoted = |key: &str, word: &str| -> Result<(), String> {
        let Some(text) = args[key].as_str().map(str::trim).filter(|t| !t.is_empty()) else {
            return Ok(());
        };
        if text.chars().any(|c| c == '\r' || c == '\n' || c == '\0') {
            return Err(format!(
                "`{key}` contains characters that can't be searched."
            ));
        }
        unicode |= !text.is_ascii();
        parts.push(format!(
            "{word} \"{}\"",
            text.replace('\\', "\\\\").replace('"', "\\\"")
        ));
        Ok(())
    };
    quoted("text", "TEXT")?;
    quoted("from", "FROM")?;
    quoted("to", "TO")?;
    quoted("subject", "SUBJECT")?;
    for (key, word) in [("since", "SINCE"), ("before", "BEFORE")] {
        if let Some(d) = args[key].as_str().filter(|d| !d.trim().is_empty()) {
            parts.push(format!("{word} {}", imap_date(d.trim())?));
        }
    }
    if args["unread_only"].as_bool() == Some(true) {
        parts.push("UNSEEN".into());
    }
    if args["flagged_only"].as_bool() == Some(true) {
        parts.push("FLAGGED".into());
    }
    if parts.is_empty() {
        parts.push("ALL".into());
    }
    let mut query = parts.join(" ");
    if unicode {
        query = format!("CHARSET UTF-8 {query}");
    }
    summaries(s, &folder, mailbox.exists, &query, 0, limit_arg(args))
}

/// `2025-03-07` → `7-Mar-2025`
pub(super) fn imap_date(s: &str) -> Result<String, String> {
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let bad = || format!("`{s}` is not a date; use YYYY-MM-DD.");
    let mut it = s.split('-');
    let (y, m, d) = (it.next(), it.next(), it.next());
    let (Some(y), Some(m), Some(d), None) = (y, m, d, it.next()) else {
        return Err(bad());
    };
    let (y, m, d): (u32, usize, u32) = (
        y.parse().map_err(|_| bad())?,
        m.parse().map_err(|_| bad())?,
        d.parse().map_err(|_| bad())?,
    );
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) || !(1900..=2200).contains(&y) {
        return Err(bad());
    }
    Ok(format!("{d}-{}-{y}", MONTHS[m - 1]))
}

pub(super) fn summaries(
    s: &mut Session,
    folder: &str,
    exists: u32,
    query: &str,
    offset: usize,
    limit: usize,
) -> Result<Value, String> {
    if exists == 0 {
        return Ok(json!({ "folder": folder, "total": 0, "messages": [] }));
    }
    let mut uids: Vec<u32> = s.uid_search(query).map_err(imap_err)?.into_iter().collect();
    uids.sort_unstable_by(|a, b| b.cmp(a));
    let total = uids.len();
    let page: Vec<u32> = uids.into_iter().skip(offset).take(limit).collect();
    if page.is_empty() {
        return Ok(json!({ "folder": folder, "total": total, "messages": [] }));
    }
    let set = page
        .iter()
        .map(u32::to_string)
        .collect::<Vec<_>>()
        .join(",");
    let fetched = s
        .uid_fetch(&set, "(UID FLAGS RFC822.SIZE BODY.PEEK[HEADER])")
        .map_err(imap_err)?;
    let mut messages: Vec<(u32, Value)> = fetched
        .iter()
        .filter_map(|f| {
            let uid = f.uid?;
            let mut m = header_summary(f.header().unwrap_or_default());
            m["uid"] = json!(uid);
            m["size"] = json!(f.size);
            apply_flags(&mut m, f.flags());
            Some((uid, m))
        })
        .collect();
    messages.sort_unstable_by_key(|m| std::cmp::Reverse(m.0));
    Ok(json!({
        "folder": folder,
        "total": total,
        "messages": messages.into_iter().map(|(_, m)| m).collect::<Vec<_>>(),
    }))
}

fn apply_flags(m: &mut Value, flags: &[imap::types::Flag<'_>]) {
    use imap::types::Flag;
    m["seen"] = json!(flags.iter().any(|f| matches!(f, Flag::Seen)));
    m["flagged"] = json!(flags.iter().any(|f| matches!(f, Flag::Flagged)));
    m["answered"] = json!(flags.iter().any(|f| matches!(f, Flag::Answered)));
}

fn addresses(a: Option<&mail_parser::Address<'_>>) -> Vec<Value> {
    a.map(|a| {
        a.iter()
            .map(
                |x| json!({ "name": x.name().unwrap_or(""), "address": x.address().unwrap_or("") }),
            )
            .collect()
    })
    .unwrap_or_default()
}

pub(super) fn header_summary(raw: &[u8]) -> Value {
    let Some(msg) = mail_parser::MessageParser::default().parse(raw) else {
        return json!({ "subject": "", "from": [], "to": [], "date": null });
    };
    json!({
        "subject": msg.subject().unwrap_or(""),
        "from": addresses(msg.from()),
        "to": addresses(msg.to()),
        "cc": addresses(msg.cc()),
        "date": msg.date().map(|d| d.to_rfc3339()),
        "message_id": msg.message_id(),
    })
}

pub(super) fn read_message(s: &mut Session, args: &Value) -> Result<Value, String> {
    let folder = folder_arg(args)?;
    let uid = uid_arg(args)?;
    let max = args["max_chars"]
        .as_u64()
        .map_or(DEFAULT_BODY_CHARS, |n| (n as usize).clamp(200, 200_000));
    s.examine(&folder).map_err(imap_err)?;
    let fetched = s
        .uid_fetch(uid.to_string(), "(UID FLAGS BODY.PEEK[])")
        .map_err(imap_err)?;
    let f = fetched
        .iter()
        .next()
        .ok_or("No message with that uid in this folder.")?;
    let raw = f.body().ok_or("The server returned no message body.")?;
    let msg = mail_parser::MessageParser::default()
        .parse(raw)
        .ok_or("The message could not be read.")?;
    let body = msg.body_text(0).map(|b| b.into_owned()).unwrap_or_default();
    let truncated = body.chars().count() > max;
    let body: String = body.chars().take(max).collect();
    let attachments: Vec<Value> = msg
        .attachments()
        .map(|p| {
            json!({
                "filename": p.attachment_name().unwrap_or("(unnamed)"),
                "content_type": p.content_type().map(|c| match c.subtype() {
                    Some(sub) => format!("{}/{}", c.ctype(), sub),
                    None => c.ctype().to_string(),
                }),
                "size": p.len(),
            })
        })
        .collect();
    let (html, remote_images) = html_body(&msg);
    let mut out = header_summary(raw);
    out["uid"] = json!(uid);
    out["folder"] = json!(folder);
    out["body_html"] = json!(html);
    out["remote_images_blocked"] = json!(remote_images);
    out["body"] = json!(body);
    out["truncated"] = json!(truncated);
    out["attachments"] = json!(attachments);
    apply_flags(&mut out, f.flags());
    Ok(out)
}

const MAX_HTML_BYTES: usize = 1_500_000;

const MAX_INLINE_IMAGE: usize = 3 * 1024 * 1024;

const MAX_INLINE_TOTAL: usize = 10 * 1024 * 1024;

/// The message's HTML part, made safe to show: scripts, forms, frames and
/// event handlers are removed, `cid:` pictures that came with the message are
/// embedded as `data:` URLs, and pictures on the web are dropped (the count is
/// returned so the page can say so). `None` when there is no HTML part.
pub(super) fn html_body(msg: &mail_parser::Message<'_>) -> (Option<String>, usize) {
    use mail_parser::PartType;
    let has_html = msg
        .html_body
        .first()
        .and_then(|i| msg.parts.get(*i as usize))
        .is_some_and(|p| matches!(p.body, PartType::Html(_)));
    let Some(mut html) = msg
        .body_html(0)
        .map(|h| h.into_owned())
        .filter(|_| has_html)
    else {
        return (None, 0);
    };
    if html.len() > MAX_HTML_BYTES {
        return (None, 0);
    }
    let mut total = 0;
    for part in &msg.parts {
        let Some(cid) = part.content_id() else {
            continue;
        };
        let Some(ct) = part.content_type() else {
            continue;
        };
        let mime = match ct.subtype() {
            Some(sub) => format!("{}/{}", ct.ctype(), sub),
            None => continue,
        };
        // SVG can carry scripts; only plain raster formats are embedded.
        if !matches!(
            mime.as_str(),
            "image/png" | "image/jpeg" | "image/gif" | "image/webp"
        ) {
            continue;
        }
        let data = part.contents();
        if data.len() > MAX_INLINE_IMAGE || total + data.len() > MAX_INLINE_TOTAL {
            continue;
        }
        total += data.len();
        use base64::Engine;
        let url = format!(
            "data:{mime};base64,{}",
            base64::engine::general_purpose::STANDARD.encode(data)
        );
        html = html.replace(&format!("cid:{cid}"), &url);
    }
    let remote = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    let counter = remote.clone();
    let generic = [
        "style",
        "class",
        "align",
        "valign",
        "bgcolor",
        "width",
        "height",
        "colspan",
        "rowspan",
        "cellpadding",
        "cellspacing",
        "border",
        "dir",
        "lang",
    ];
    let clean = ammonia::Builder::default()
        .add_generic_attributes(generic)
        .add_url_schemes(["data"])
        .link_rel(Some("noopener noreferrer nofollow"))
        .attribute_filter(move |element, attr, value| {
            if element == "img" && attr == "src" && !value.starts_with("data:") {
                counter.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return None;
            }
            // Only embedded raster pictures may use data: URLs.
            if value.starts_with("data:") && !value.starts_with("data:image/") {
                return None;
            }
            Some(value.into())
        })
        .clean(&html)
        .to_string();
    (
        Some(clean),
        remote.load(std::sync::atomic::Ordering::Relaxed),
    )
}

pub(super) fn mark(s: &mut Session, args: &Value) -> Result<Value, String> {
    let folder = folder_arg(args)?;
    let uid = uid_arg(args)?;
    let (seen, flagged) = (args["seen"].as_bool(), args["flagged"].as_bool());
    if seen.is_none() && flagged.is_none() {
        return Err("Give `seen` and/or `flagged`.".into());
    }
    s.select(&folder).map_err(imap_err)?;
    for (flag, on) in [("\\Seen", seen), ("\\Flagged", flagged)] {
        if let Some(on) = on {
            let sign = if on { '+' } else { '-' };
            s.uid_store(uid.to_string(), format!("{sign}FLAGS.SILENT ({flag})"))
                .map_err(imap_err)?;
        }
    }
    Ok(json!({ "ok": true, "uid": uid, "folder": folder }))
}
