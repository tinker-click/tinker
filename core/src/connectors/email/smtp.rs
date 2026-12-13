//! Sending email over SMTP.

use super::config::Cfg;
use lettre::{
    message::{header::ContentType, Mailbox, MessageBuilder},
    AsyncTransport, Message,
};
use serde_json::{json, Value};

const MAX_RECIPIENTS: usize = 50;

pub(super) fn recipients(args: &Value, key: &str) -> Result<Vec<Mailbox>, String> {
    let Some(list) = args[key].as_array() else {
        return Ok(vec![]);
    };
    list.iter()
        .map(|v| {
            let s = v.as_str().unwrap_or("").trim();
            s.parse::<Mailbox>()
                .map_err(|_| format!("`{s}` is not a valid email address."))
        })
        .collect()
}

pub(super) async fn send(cfg: &Cfg, args: &Value) -> Result<Value, String> {
    let to = recipients(args, "to")?;
    let cc = recipients(args, "cc")?;
    let bcc = recipients(args, "bcc")?;
    if to.is_empty() {
        return Err("Give at least one recipient in `to`.".into());
    }
    if to.len() + cc.len() + bcc.len() > MAX_RECIPIENTS {
        return Err(format!("At most {MAX_RECIPIENTS} recipients."));
    }
    let subject = args["subject"].as_str().unwrap_or("").trim();
    if subject.is_empty() || subject.contains(['\r', '\n']) {
        return Err("Give a one-line `subject`.".into());
    }
    let body = args["body"].as_str().ok_or("Give the message `body`.")?;
    let from = cfg
        .address
        .parse()
        .map(|a| Mailbox::new(Some(cfg.display_name.clone()).filter(|n| !n.is_empty()), a))
        .map_err(|_| "Your own email address is not valid; fix it in /connectors.".to_string())?;
    let mut b: MessageBuilder = Message::builder().from(from).subject(subject);
    for m in to.iter().cloned() {
        b = b.to(m);
    }
    for m in cc.iter().cloned() {
        b = b.cc(m);
    }
    for m in bcc.iter().cloned() {
        b = b.bcc(m);
    }
    if let Some(id) = args["in_reply_to"]
        .as_str()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        b = b.in_reply_to(id.to_string()).references(id.to_string());
    }
    let message = b
        .header(ContentType::TEXT_PLAIN)
        .body(body.to_string())
        .map_err(|e| e.to_string())?;
    cfg.smtp_transport()?
        .send(message)
        .await
        .map_err(|e| format!("Sending failed: {e}"))?;
    Ok(json!({ "sent": true, "to": to.iter().map(|m| m.email.to_string()).collect::<Vec<_>>() }))
}
