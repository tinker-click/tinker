//! The agent loop, shared by every host: stream a model turn, run its tool
//! calls through the host, feed the results back, and repeat until the model
//! ends its turn.
//!
//! The host owns the conversation and everything around the loop: finding a
//! saved app first, approvals, what each tool does, showing and saving apps,
//! and statistics. It is called back through `Host`.

use crate::{
    llm::{
        context,
        stubs::{self, Stubs},
        Block, Client, Message, Request, Role, StopReason, StreamEvent, ToolSpec, Usage,
    },
    tools::{extract_html, RENDER_OPENUI, RENDER_UI, SPLIT_UI},
};
use serde_json::{json, Value};
use std::borrow::Cow;
use std::future::Future;

/// At most this many model calls per request, unless the host says otherwise.
pub const MAX_STEPS: usize = 30;

pub const MAX_TOKENS: u32 = 64_000;

/// Receives the model's reply as it streams.
pub trait StreamSink: Send {
    fn event(&mut self, ev: StreamEvent<'_>);
}

/// What the loop needs from the app it runs in.
pub trait Host: Send {
    /// The conversation history, and where streamed events go. They come
    /// together so both can be borrowed during a model call.
    fn parts(&mut self) -> (&mut Vec<Message>, &mut dyn StreamSink);

    /// A model call is about to start.
    fn step_started(&mut self) {}

    /// What a model call cost.
    fn usage(&mut self, _usage: Usage) {}

    /// The model asked for `count` tool calls; `execute_tool` follows for each.
    fn tools_started(&mut self, _count: usize) {}

    /// Run one tool call. Returns the text for the model and whether it is an error.
    fn execute_tool(
        &mut self,
        name: &str,
        input: &Value,
    ) -> impl Future<Output = (String, bool)> + Send;

    /// The tool calls of this step are done. Returns whether something new is
    /// now on screen.
    fn tools_finished(&mut self) -> bool {
        false
    }

    /// Tools added during this step (`grants`: the model asked for them), for
    /// the next model calls. Asked after `tools_finished`.
    fn granted_tools(&mut self) -> Vec<ToolSpec> {
        Vec::new()
    }

    /// Long pictures written into an app's code are sent to the model as short
    /// placeholders and put back in what it writes (`llm::stubs`). Set in `/settings`.
    fn stub_images(&self) -> bool {
        false
    }

    /// The model answered with HTML in its text instead of calling `render_ui`.
    /// Returns whether the host showed it.
    fn render_html(&mut self, _html: String) -> bool {
        false
    }

    /// The turn ended with this text (it may be empty). `rendered`: an
    /// interface was shown during the turn.
    fn done(&mut self, text: &str, rendered: bool);
}

/// Process one user message. `text` is what the model gets (the request and
/// any context); it joins the history first. On an error the history is left
/// as it was before, when nothing was added since, so the request can be retried.
pub async fn run<H: Host>(
    host: &mut H,
    client: &Client,
    system: &str,
    tools: &[ToolSpec],
    text: String,
) -> Result<(), String> {
    run_with_images(host, client, system, tools, text, Vec::new(), MAX_STEPS).await
}

/// `run`, with pictures the user attached to the message and its own limit on model calls.
pub async fn run_with_images<H: Host>(
    host: &mut H,
    client: &Client,
    system: &str,
    tools: &[ToolSpec],
    text: String,
    images: Vec<Image>,
    max_steps: usize,
) -> Result<(), String> {
    let history_len = host.parts().0.len();
    push_user(host.parts().0, text, images);
    let mut rendered = false;
    let window = client.context_window();
    let stub = host.stub_images();
    let system: Cow<str> = if stub {
        format!("{system}\n\n{}", stubs::NOTE).into()
    } else {
        system.into()
    };
    let system = system.as_ref();
    // The tools grow when the model is given more during the request (`Host::granted_tools`).
    let mut tools: Vec<ToolSpec> = tools.to_vec();
    let mut fixed = context::fixed_tokens(system, &tools);

    for _ in 0..max_steps {
        host.step_started();
        // What is sent is cut to fit the model's window; if the model still
        // refuses it as too long, it is tried once more cut harder.
        let mut squeeze = false;
        // The history keeps the pictures; only the copy sent leaves them out.
        let mut pictures = Stubs::default();
        let result = loop {
            let (messages, sink) = host.parts();
            let packed;
            let messages: &[Message] = if stub {
                packed = pictures.pack_messages(messages);
                &packed
            } else {
                messages
            };
            let fit = context::fit(window, fixed, messages, MAX_TOKENS, squeeze);
            let req = Request {
                system,
                messages: &fit.messages,
                tools: &tools,
                max_tokens: fit.max_tokens,
                quick: false,
            };
            let mut on = |ev: StreamEvent<'_>| sink.event(ev);
            match client.stream(&req, &mut on).await {
                Err(e) if context::overflowed(&e.to_string(), fit.tokens, window) => {
                    if squeeze {
                        break Err(context::TOO_LONG.to_string());
                    }
                    squeeze = true;
                }
                other => break other.map_err(|e| e.to_string()),
            }
        };
        let mut resp = match result {
            Ok(r) => r,
            Err(e) => {
                rewind(host, history_len);
                return Err(e);
            }
        };

        host.usage(resp.usage);
        if let StopReason::Refusal(why) = &resp.stop {
            rewind(host, history_len);
            let why = if why.is_empty() {
                String::new()
            } else {
                format!(" ({why})")
            };
            return Err(format!("The model declined this request{why}."));
        }

        if stub {
            pictures.unpack_blocks(&mut resp.content);
        }
        let msg = Message {
            role: Role::Assistant,
            content: resp.content,
        };
        let tool_uses = msg.tool_uses();
        let mut final_text = msg.text();
        host.parts().0.push(msg);

        if tool_uses.is_empty() {
            if !rendered {
                if let Some((html, rest)) = extract_html(&final_text) {
                    if host.render_html(html) {
                        rendered = true;
                        final_text = rest;
                    }
                }
            }
            match &resp.stop {
                StopReason::MaxTokens => final_text
                    .push_str("\n\n(The response hit the output limit and was cut short.)"),
                StopReason::Other(reason) => {
                    final_text.push_str(&format!("\n\n(Stopped: {reason}.)"))
                }
                _ => {}
            }
            host.done(final_text.trim(), rendered);
            return Ok(());
        }

        host.tools_started(tool_uses.len());
        let mut results = Vec::with_capacity(tool_uses.len());
        for (id, name, input) in tool_uses {
            let (content, is_error) = host.execute_tool(&name, &input).await;
            results.push(Block::ToolResult {
                tool_use_id: id,
                content,
                is_error,
            });
        }
        rendered |= host.tools_finished();
        host.parts().0.push(Message {
            role: Role::User,
            content: results,
        });
        let more = host.granted_tools();
        if !more.is_empty() {
            for m in more {
                if !tools.iter().any(|t| t.name == m.name) {
                    tools.push(m);
                }
            }
            fixed = context::fixed_tokens(system, &tools);
        }
    }
    Err("Stopped after too many steps.".into())
}

/// Drop the user message this request added, if nothing came after it.
fn rewind<H: Host>(host: &mut H, history_len: usize) {
    let messages = host.parts().0;
    if messages.len() == history_len + 1 {
        messages.truncate(history_len);
    }
}

/// Make the history valid after an interrupted turn: every tool call needs a result.
pub fn repair(messages: &mut Vec<Message>) {
    let Some(last) = messages.last() else {
        return;
    };
    if last.role != Role::Assistant {
        return;
    }
    let results: Vec<Block> = last
        .tool_uses()
        .into_iter()
        .map(|(id, _, _)| Block::ToolResult {
            tool_use_id: id,
            content: "Cancelled by the user.".into(),
            is_error: true,
        })
        .collect();
    if !results.is_empty() {
        messages.push(Message {
            role: Role::User,
            content: results,
        });
    }
}

/// Append user text, merging into a trailing user message so roles alternate.
pub fn push_user_text(messages: &mut Vec<Message>, text: String) {
    push_user(messages, text, Vec::new());
}

/// Like `push_user_text`, with the attached pictures ahead of the text, each
/// after a line naming it (so a name in the text is known to be that picture).
pub fn push_user(messages: &mut Vec<Message>, text: String, images: Vec<Image>) {
    let mut blocks: Vec<Block> = Vec::new();
    for i in images {
        if let Some(label) = picture_label(&i) {
            blocks.push(Block::Text { text: label });
        }
        blocks.push(Block::Image {
            media_type: i.media_type,
            data: i.data,
        });
    }
    blocks.push(Block::Text { text });
    match messages.last_mut() {
        Some(m) if m.role == Role::User => m.content.extend(blocks),
        _ => messages.push(Message {
            role: Role::User,
            content: blocks,
        }),
    }
}

/// At most this many pictures go with one message.
pub const MAX_IMAGES: usize = 8;

/// The most base64 characters one picture may have (the page scales them down first).
pub const MAX_IMAGE_CHARS: usize = 6_000_000;

/// A picture attached to the message box, already scaled by the page: base64 data.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Image {
    pub media_type: String,
    pub data: String,
    /// The name its chip shows (what the user calls it).
    #[serde(default)]
    pub name: Option<String>,
    /// The name of the stored file it came from, when it is one.
    #[serde(default)]
    pub stored: Option<String>,
}

/// The line put before an attached picture: its name, that it is the picture
/// itself, and where its file is, so the model does not look for it on disk.
fn picture_label(i: &Image) -> Option<String> {
    let clean = |s: &str| s.replace('"', "'");
    let name = i.name.as_deref().map(str::trim).filter(|n| !n.is_empty())?;
    let mut out = format!(
        "(The user attached the picture \"{}\", shown next; look at it here, it is not a file on disk.",
        clean(name)
    );
    if let Some(stored) = i.stored.as_deref().map(str::trim).filter(|n| !n.is_empty()) {
        out.push_str(&format!(
            " It is also in the user's stored files as \"{}\": use vfile_list and vfile_read if the file itself is needed, not the shared folders.",
            clean(stored)
        ));
    }
    out.push(')');
    Some(out)
}

/// Refuse pictures the model's API would: too many, too large, or not a type it reads.
pub fn check_images(images: &[Image]) -> Result<(), String> {
    if images.len() > MAX_IMAGES {
        return Err(format!("At most {MAX_IMAGES} pictures fit in one message."));
    }
    for i in images {
        if !["image/jpeg", "image/png", "image/gif", "image/webp"].contains(&i.media_type.as_str())
        {
            return Err(format!(
                "Pictures of type {} are not supported.",
                i.media_type
            ));
        }
        if i.data.is_empty() || i.data.len() > MAX_IMAGE_CHARS {
            return Err("A picture is empty or too large.".into());
        }
    }
    Ok(())
}

/// The history for a saved app the user opened in window `index` beside the
/// app on screen (the desktop's `/w`, the iOS app's Open Beside), as if the
/// model had opened it: the request, a `split_ui` call with its result
/// (`note` describes the screen) and a short summary. `stem` makes the
/// tool-use id unique.
pub fn record_opened_window(
    messages: &mut Vec<Message>,
    prompt: &str,
    stem: &str,
    index: usize,
    title: &str,
    html: &str,
    note: &str,
) {
    let id = format!("toolu_{stem}_{index}");
    push_user_text(messages, prompt.to_string());
    messages.push(Message {
        role: Role::Assistant,
        content: vec![Block::ToolUse {
            id: id.clone(),
            name: SPLIT_UI.into(),
            input: json!({ "title": title, "html": html, "window": index }),
        }],
    });
    messages.push(Message {
        role: Role::User,
        content: vec![Block::ToolResult {
            tool_use_id: id,
            content: format!(
                "Window {index} is on screen (a saved app, opened from the user's library). {note}"
            ),
            is_error: false,
        }],
    });
    messages.push(Message {
        role: Role::Assistant,
        content: vec![Block::Text {
            text: format!("Opened \"{title}\" in window {index}."),
        }],
    });
}

/// What the model gets after the user's text when the app on screen reported
/// errors (empty without any).
pub fn error_context(errors: &[String]) -> String {
    if errors.is_empty() {
        return String::new();
    }
    format!(
        "\n\n(The current interface reported these errors: {})",
        errors.join(" | ")
    )
}

/// At most this many characters of each attached document reach the model.
pub const MAX_DOCUMENT_CHARS: usize = 200_000;

/// A document dropped on the message box, already turned into text.
#[derive(Debug, Clone, serde::Deserialize)]
pub struct Document {
    pub name: String,
    pub text: String,
}

/// What the model gets after the user's text when documents are attached
/// (empty without any).
pub fn documents_context(docs: &[Document]) -> String {
    let mut out = String::new();
    for doc in docs {
        let name = doc.name.replace('"', "'");
        let text = doc.text.trim();
        let mut body: String = text.chars().take(MAX_DOCUMENT_CHARS).collect();
        if body.len() < text.len() {
            body.push_str("\n[… the rest of the document was left out]");
        }
        out.push_str(&format!(
            "\n\n<document name=\"{name}\">\n{body}\n</document>"
        ));
    }
    if out.is_empty() {
        return out;
    }
    format!("\n\n(The user attached these documents.){out}")
}

/// The openui-lang program of the app in window 0, read from the history:
/// the last `render_openui` with its patches merged in, or `None` when the
/// last thing shown there was HTML (`render_ui`, or a saved app opened with
/// `apps_open`). Calls without a result yet, or that failed, don't count.
pub fn openui_on_screen(messages: &[Message]) -> Option<String> {
    let failed = |id: &str| {
        messages
            .iter()
            .flat_map(|m| &m.content)
            .find_map(|b| match b {
                Block::ToolResult {
                    tool_use_id,
                    is_error,
                    ..
                } if tool_use_id == id => Some(*is_error),
                _ => None,
            })
    };
    let mut program: Option<String> = None;
    for block in messages.iter().flat_map(|m| &m.content) {
        let Block::ToolUse { id, name, input } = block else {
            continue;
        };
        if failed(id) != Some(false) {
            continue;
        }
        match name.as_str() {
            RENDER_OPENUI => {
                let code = input["code"].as_str().unwrap_or_default();
                let patch = input["patch"].as_bool().unwrap_or(false);
                program = crate::openui::program(code, patch, program.as_deref()).ok();
            }
            RENDER_UI => program = None,
            "apps_open" if input["window"].as_i64().unwrap_or(0) == 0 => program = None,
            _ => {}
        }
    }
    program
}

/// One window of a screen shown again: (title, html).
pub type Shown<'a> = (&'a str, &'a str);

/// Seed the history as if a screen had just been rendered, so follow-up
/// messages can refine it: the request, the `render_ui` call (`render_openui`
/// for an OpenUI app; and a `split_ui`
/// call for each extra window), their results and a short summary.
///
/// `stem` makes the tool-use ids unique; `source` tells the model where the
/// screen came from ("reopened from …"); `summary` is the assistant's line.
pub fn seed_screen(
    messages: &mut Vec<Message>,
    prompt: &str,
    stem: &str,
    source: &str,
    summary: &str,
    main: Shown<'_>,
    extra: &[Shown<'_>],
) {
    let tool_use_id = format!("toolu_{stem}");
    // An OpenUI app is shown again the way it was made, so follow-ups patch its program.
    let (name, input) = match crate::openui::extract(main.1) {
        Some(code) => (RENDER_OPENUI, json!({ "title": main.0, "code": code })),
        None => (RENDER_UI, json!({ "title": main.0, "html": main.1 })),
    };
    let mut calls = vec![Block::ToolUse {
        id: tool_use_id.clone(),
        name: name.into(),
        input,
    }];
    let mut results = vec![Block::ToolResult {
        tool_use_id,
        content: format!("The interface is now on screen ({source})."),
        is_error: false,
    }];
    for (n, (title, html)) in extra.iter().enumerate() {
        let index = n + 1;
        let id = format!("toolu_{stem}_split_{index}");
        calls.push(Block::ToolUse {
            id: id.clone(),
            name: SPLIT_UI.into(),
            input: json!({ "title": title, "html": html, "window": index }),
        });
        results.push(Block::ToolResult {
            tool_use_id: id,
            content: format!("Window {index} is on screen beside it ({source})."),
            is_error: false,
        });
    }
    push_user_text(messages, prompt.to_string());
    messages.push(Message {
        role: Role::Assistant,
        content: calls,
    });
    messages.push(Message {
        role: Role::User,
        content: results,
    });
    messages.push(Message {
        role: Role::Assistant,
        content: vec![Block::Text {
            text: summary.into(),
        }],
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn pictures_are_checked_and_sent_ahead_of_the_text() {
        let pic = |t: &str, d: &str| Image {
            media_type: t.into(),
            data: d.into(),
            name: None,
            stored: None,
        };
        assert!(check_images(&[pic("image/jpeg", "QUJD")]).is_ok());
        assert!(check_images(&[pic("image/tiff", "QUJD")]).is_err());
        assert!(check_images(&[pic("image/png", "")]).is_err());
        assert!(check_images(&vec![pic("image/png", "QUJD"); MAX_IMAGES + 1]).is_err());
        let mut m = Vec::new();
        push_user(&mut m, "hi".into(), vec![pic("image/png", "QUJD")]);
        assert!(matches!(m[0].content[0], Block::Image { .. }));
        assert!(matches!(m[0].content[1], Block::Text { .. }));
    }

    #[test]
    fn named_pictures_are_labelled_with_where_they_are() {
        let pic = |name: Option<&str>, stored: Option<&str>| Image {
            media_type: "image/png".into(),
            data: "QUJD".into(),
            name: name.map(Into::into),
            stored: stored.map(Into::into),
        };
        let mut m = Vec::new();
        push_user(
            &mut m,
            "what is in cat.png?".into(),
            vec![
                pic(Some("cat.png"), Some("cat.png")),
                pic(Some("image.png"), None),
                pic(None, None),
            ],
        );
        let c = &m[0].content;
        assert_eq!(c.len(), 6);
        let Block::Text { text } = &c[0] else {
            panic!("{c:?}")
        };
        assert!(
            text.contains("\"cat.png\"") && text.contains("vfile_read"),
            "{text}"
        );
        assert!(matches!(c[1], Block::Image { .. }));
        let Block::Text { text } = &c[2] else {
            panic!("{c:?}")
        };
        assert!(
            text.contains("\"image.png\"") && !text.contains("vfile"),
            "{text}"
        );
        assert!(matches!(c[3], Block::Image { .. }));
        assert!(matches!(c[4], Block::Image { .. }));
        assert!(matches!(c[5], Block::Text { .. }));
    }

    #[test]
    fn documents_context_wraps_and_cuts() {
        assert_eq!(documents_context(&[]), "");
        let doc = |name: &str, text: String| Document {
            name: name.into(),
            text,
        };
        let out = documents_context(&[doc("a \"b\".docx", " Hello ".into())]);
        assert!(out.contains("<document name=\"a 'b'.docx\">\nHello\n</document>"));
        let long = documents_context(&[doc("x.docx", "é".repeat(MAX_DOCUMENT_CHARS + 5))]);
        assert!(long.contains("the rest of the document was left out"));
        assert_eq!(long.matches('é').count(), MAX_DOCUMENT_CHARS);
    }

    #[test]
    fn repair_closes_dangling_tool_calls() {
        let mut m = Vec::new();
        push_user_text(&mut m, "hi".into());
        m.push(Message {
            role: Role::Assistant,
            content: vec![Block::ToolUse {
                id: "t1".into(),
                name: "list_dir".into(),
                input: json!({}),
            }],
        });
        repair(&mut m);
        push_user_text(&mut m, "again".into());
        assert_eq!(m.len(), 3);
        assert!(
            matches!(m[2].content[0], Block::ToolResult { ref tool_use_id, .. } if tool_use_id == "t1")
        );
        assert!(matches!(m[2].content[1], Block::Text { .. }));
    }

    #[test]
    fn seeds_a_screen_with_its_windows() {
        let mut m = Vec::new();
        seed_screen(
            &mut m,
            "clock",
            "library_7",
            "reopened",
            "Reopened.",
            ("Clock", "<p>c</p>"),
            &[("Notes", "<p>n</p>")],
        );
        assert_eq!(m.len(), 4);
        let calls = m[1].tool_uses();
        assert_eq!(calls[0].0, "toolu_library_7");
        assert_eq!(calls[1].1, SPLIT_UI);
        assert_eq!(calls[1].2["window"], 1);
        assert_eq!(m[3].text(), "Reopened.");
        assert_eq!(error_context(&[]), "");
        assert!(error_context(&["a".into(), "b".into()]).ends_with("errors: a | b)"));
    }

    #[test]
    fn seeds_an_openui_app_with_its_program() {
        let mut m = Vec::new();
        let html = crate::openui::wrap("Todos", "root = Stack([])");
        let main = ("Todos", html.as_str());
        seed_screen(&mut m, "todos", "library_8", "reopened", "", main, &[]);
        let calls = m[1].tool_uses();
        assert_eq!(calls[0].1, RENDER_OPENUI);
        assert_eq!(calls[0].2["code"], "root = Stack([])");
        assert_eq!(openui_on_screen(&m).as_deref(), Some("root = Stack([])"));
    }

    #[test]
    fn follows_the_openui_program_on_screen() {
        let call = |id: &str, name: &str, input: Value, error: Option<bool>| {
            let mut out = vec![Message {
                role: Role::Assistant,
                content: vec![Block::ToolUse {
                    id: id.into(),
                    name: name.into(),
                    input,
                }],
            }];
            if let Some(is_error) = error {
                out.push(Message {
                    role: Role::User,
                    content: vec![Block::ToolResult {
                        tool_use_id: id.into(),
                        content: String::new(),
                        is_error,
                    }],
                });
            }
            out
        };
        let patch = |code: &str| json!({ "code": code, "patch": true });
        let first = json!({ "code": "root = Stack([x])" });
        let mut m = call("a", RENDER_OPENUI, first, Some(false));
        m.extend(call("b", RENDER_OPENUI, patch("x = 1"), Some(false)));
        // A failed patch and one still running change nothing.
        m.extend(call("c", RENDER_OPENUI, patch("x = 2"), Some(true)));
        m.extend(call("d", RENDER_OPENUI, patch("x = 3"), None));
        let on_screen = openui_on_screen(&m);
        assert_eq!(on_screen.as_deref(), Some("root = Stack([x])\nx = 1"));
        m.extend(call("e", RENDER_UI, json!({ "html": "<p>" }), Some(false)));
        assert_eq!(openui_on_screen(&m), None);
    }
}
