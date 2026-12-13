//! Pictures written into an app's code left out of what the model reads.
//!
//! An app can carry its pictures as `data:image/…;base64,…`. Read back on every
//! step and written out again on every edit, they fill the context while the
//! model cannot see them anyway. When this is on (`/settings`, Assistant), each
//! long one is sent as a short placeholder, `data:image/png;base64,tinker-img-…`,
//! and the placeholders the model writes are turned back into the pictures
//! before anything runs or is shown.
//!
//! The history keeps the real pictures, so nothing needs saving: the
//! placeholders are worked out again from it for every request, and the same
//! picture always gets the same one (which keeps prompt caching working).

use super::{Block, Message};
use serde_json::Value;
use std::borrow::Cow;
use std::collections::HashMap;
use std::hash::{Hash, Hasher};

/// Base64 shorter than this stays as it is: a placeholder would save little.
const MIN_CHARS: usize = 1_000;
const TAG: &str = "tinker-img-";
const ID_LEN: usize = 12;
/// What a placeholder the model made up becomes: a transparent pixel.
const BLANK: &str =
    "data:image/gif;base64,R0lGODlhAQABAIAAAAAAAP///yH5BAEAAAAALAAAAAABAAEAAAIBRAA7";

/// Added to the system prompt when pictures are left out.
pub const NOTE: &str = "Pictures written into an app's code are shown to you as placeholders, \
such as `data:image/png;base64,tinker-img-0123456789ab`. Each one stands for a real picture the \
user sees. To keep a picture, copy its placeholder exactly (it may be moved or reused); to remove \
the picture, leave the placeholder out. Never make up a placeholder.";

/// The pictures of one request, by placeholder id.
#[derive(Default)]
pub struct Stubs {
    pictures: HashMap<String, String>,
}

fn is_mime(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'.' | b'+' | b'-')
}

fn is_base64(c: u8) -> bool {
    c.is_ascii_alphanumeric() || matches!(c, b'+' | b'/' | b'=')
}

fn id_of(data: &str) -> String {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    data.hash(&mut h);
    let a = h.finish();
    data.len().hash(&mut h);
    format!("{a:016x}{:016x}", h.finish())[..ID_LEN].to_string()
}

/// The `data:image/<mime>;base64,` prefix that ends at `end` in `s`, as its start.
fn prefix_before(s: &str, end: usize) -> Option<usize> {
    let head = s[..end].strip_suffix(";base64,")?;
    let start = head.rfind("data:image/")?;
    let mime = &head[start + "data:image/".len()..];
    (!mime.is_empty() && mime.bytes().all(is_mime)).then_some(start)
}

impl Stubs {
    /// `s` with each long picture replaced by its placeholder.
    pub fn pack<'a>(&mut self, s: &'a str) -> Cow<'a, str> {
        if !s.contains("data:image/") {
            return Cow::Borrowed(s);
        }
        let b = s.as_bytes();
        let mut out = String::with_capacity(s.len().min(64 * 1024));
        let mut copied = 0;
        let mut from = 0;
        while let Some(i) = s[from..].find("data:image/") {
            let start = from + i;
            let mut j = start + "data:image/".len();
            while j < b.len() && is_mime(b[j]) {
                j += 1;
            }
            from = j;
            if j == start + "data:image/".len() || !s[j..].starts_with(";base64,") {
                continue;
            }
            let body = j + ";base64,".len();
            let mut k = body;
            while k < b.len() && is_base64(b[k]) {
                k += 1;
            }
            from = k;
            if k - body < MIN_CHARS {
                continue;
            }
            let id = id_of(&s[body..k]);
            self.pictures
                .entry(id.clone())
                .or_insert_with(|| s[start..k].to_string());
            out.push_str(&s[copied..body]);
            out.push_str(TAG);
            out.push_str(&id);
            copied = k;
        }
        if copied == 0 {
            return Cow::Borrowed(s);
        }
        out.push_str(&s[copied..]);
        Cow::Owned(out)
    }

    /// `s` with each placeholder (with or without its `data:` prefix) turned
    /// back into its picture; one that stands for no picture becomes a blank one.
    pub fn unpack<'a>(&self, s: &'a str) -> Cow<'a, str> {
        if !s.contains(TAG) {
            return Cow::Borrowed(s);
        }
        let mut out = String::with_capacity(s.len());
        let mut copied = 0;
        let mut from = 0;
        while let Some(i) = s[from..].find(TAG) {
            let at = from + i;
            let id_start = at + TAG.len();
            let id_end = id_start
                + s[id_start..]
                    .bytes()
                    .take_while(|c| c.is_ascii_hexdigit())
                    .count();
            from = id_end.max(id_start);
            if id_end == id_start {
                continue;
            }
            let picture = self
                .pictures
                .get(&s[id_start..id_end])
                .map_or(BLANK, String::as_str);
            let start = prefix_before(s, at).filter(|&p| p >= copied).unwrap_or(at);
            out.push_str(&s[copied..start]);
            out.push_str(picture);
            copied = id_end;
        }
        if copied == 0 {
            return Cow::Borrowed(s);
        }
        out.push_str(&s[copied..]);
        Cow::Owned(out)
    }

    fn pack_value(&mut self, v: &Value) -> Value {
        match v {
            Value::String(s) => Value::String(self.pack(s).into_owned()),
            Value::Array(a) => Value::Array(a.iter().map(|x| self.pack_value(x)).collect()),
            Value::Object(o) => Value::Object(
                o.iter()
                    .map(|(k, x)| (k.clone(), self.pack_value(x)))
                    .collect(),
            ),
            other => other.clone(),
        }
    }

    fn unpack_value(&self, v: &mut Value) {
        match v {
            Value::String(s) => {
                if let Cow::Owned(n) = self.unpack(s) {
                    *s = n;
                }
            }
            Value::Array(a) => a.iter_mut().for_each(|x| self.unpack_value(x)),
            Value::Object(o) => o.values_mut().for_each(|x| self.unpack_value(x)),
            _ => {}
        }
    }

    /// A copy of `messages` with the pictures left out, remembering them.
    pub fn pack_messages(&mut self, messages: &[Message]) -> Vec<Message> {
        messages
            .iter()
            .map(|m| Message {
                role: m.role,
                content: m
                    .content
                    .iter()
                    .map(|b| match b {
                        Block::Text { text } => Block::Text {
                            text: self.pack(text).into_owned(),
                        },
                        Block::ToolUse { id, name, input } => Block::ToolUse {
                            id: id.clone(),
                            name: name.clone(),
                            input: self.pack_value(input),
                        },
                        Block::ToolResult {
                            tool_use_id,
                            content,
                            is_error,
                        } => Block::ToolResult {
                            tool_use_id: tool_use_id.clone(),
                            content: self.pack(content).into_owned(),
                            is_error: *is_error,
                        },
                        other => other.clone(),
                    })
                    .collect(),
            })
            .collect()
    }

    /// The model's reply with its placeholders turned back into pictures.
    pub fn unpack_blocks(&self, blocks: &mut [Block]) {
        for b in blocks {
            match b {
                Block::Text { text } => {
                    if let Cow::Owned(n) = self.unpack(text) {
                        *text = n;
                    }
                }
                Block::ToolUse { input, .. } => self.unpack_value(input),
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::llm::Role;
    use serde_json::json;

    fn picture(fill: char) -> String {
        format!(
            "data:image/png;base64,{}",
            fill.to_string().repeat(MIN_CHARS + 10)
        )
    }

    #[test]
    fn long_pictures_become_placeholders_and_come_back() {
        let pic = picture('A');
        let html = format!("<img src=\"{pic}\"><div style=\"background:url({pic})\"></div>");
        let mut s = Stubs::default();
        let packed = s.pack(&html).into_owned();
        assert!(packed.len() < 200, "{packed}");
        assert_eq!(packed.matches(TAG).count(), 2);
        assert!(packed.contains("src=\"data:image/png;base64,tinker-img-"));
        assert_eq!(s.unpack(&packed), html);
    }

    #[test]
    fn short_pictures_and_plain_text_are_left_alone() {
        let mut s = Stubs::default();
        let small = "<img src=\"data:image/png;base64,QUJD\"> data:image/ x";
        assert!(matches!(s.pack(small), Cow::Borrowed(_)));
        assert!(matches!(s.unpack("no placeholders"), Cow::Borrowed(_)));
    }

    #[test]
    fn the_same_picture_gets_the_same_placeholder() {
        let (mut a, mut b) = (Stubs::default(), Stubs::default());
        let one = a.pack(&picture('A')).into_owned();
        assert_eq!(one, b.pack(&picture('A')).into_owned());
        assert_ne!(one, a.pack(&picture('B')).into_owned());
    }

    #[test]
    fn a_bare_or_made_up_placeholder_still_gives_a_picture() {
        let mut s = Stubs::default();
        let packed = s.pack(&picture('A')).into_owned();
        let id = &packed[packed.find(TAG).unwrap()..];
        // The model dropped the prefix: the picture comes back whole.
        assert_eq!(
            s.unpack(&format!("src=\"{id}\"")),
            format!("src=\"{}\"", picture('A'))
        );
        // One it made up: a blank picture, prefix and all.
        let made_up = "src=\"data:image/png;base64,tinker-img-ffffffffffff\"";
        assert_eq!(s.unpack(made_up), format!("src=\"{BLANK}\""));
    }

    #[test]
    fn messages_round_trip_through_tool_calls() {
        let html = format!("<img src=\"{}\">", picture('C'));
        let history = vec![Message {
            role: Role::Assistant,
            content: vec![Block::ToolUse {
                id: "t".into(),
                name: "render_ui".into(),
                input: json!({ "title": "x", "html": html }),
            }],
        }];
        let mut s = Stubs::default();
        let sent = s.pack_messages(&history);
        let Block::ToolUse { input, .. } = &sent[0].content[0] else {
            panic!()
        };
        let packed = input["html"].as_str().unwrap().to_string();
        assert!(packed.contains(TAG));
        // The model writes the app again with the placeholder.
        let mut reply = vec![Block::ToolUse {
            id: "u".into(),
            name: "render_ui".into(),
            input: json!({ "title": "y", "html": format!("<h1>Hi</h1>{packed}") }),
        }];
        s.unpack_blocks(&mut reply);
        let Block::ToolUse { input, .. } = &reply[0] else {
            panic!()
        };
        assert_eq!(input["html"], format!("<h1>Hi</h1>{html}"));
    }
}
