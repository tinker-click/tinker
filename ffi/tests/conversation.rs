//! A request through the whole engine, against a fake OpenAI-compatible
//! server: streamed text, a streamed `render_ui` call, the follow-up answer,
//! the statistics, and stopping a request.

use std::sync::{Arc, Mutex};
use tinker_ffi::{
    decide_lookup, Clarifier, ClarifierSaid, ConnectorTool, Conversation, LookupCandidate,
    LookupDecision, LookupListener, ModelSettings, PromptPartChoice, ToolOutcome, TurnListener,
    TurnRequest,
};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpListener,
};

#[derive(Clone, Default)]
struct Events(Arc<Mutex<Vec<String>>>);

impl Events {
    fn all(&self) -> Vec<String> {
        self.0.lock().unwrap().clone()
    }
}

impl TurnListener for Events {
    fn on_activity(&self, label: String) {
        self.0.lock().unwrap().push(format!("activity:{label}"));
    }
    fn on_delta(&self, text: String) {
        self.0.lock().unwrap().push(format!("delta:{text}"));
    }
    fn on_render(&self, title: String, html: String) {
        self.0
            .lock()
            .unwrap()
            .push(format!("render:{title}:{}", html.len()));
    }
    fn execute_tool(&self, name: String, _input: String) -> ToolOutcome {
        self.0.lock().unwrap().push(format!("tool:{name}"));
        ToolOutcome {
            content: "not here".into(),
            is_error: true,
        }
    }
    fn on_done(&self, text: String, rendered: bool) {
        self.0
            .lock()
            .unwrap()
            .push(format!("done:{rendered}:{text}"));
    }
    fn review_tools(
        &self,
        selected: Vec<String>,
        unselected: Vec<String>,
        said: std::collections::HashMap<String, ClarifierSaid>,
    ) -> Option<Vec<String>> {
        self.0.lock().unwrap().push(format!(
            "review:{}|{}",
            selected.join(","),
            unselected.join(",")
        ));
        let mut names: Vec<&String> = said.keys().collect();
        names.sort();
        for name in names {
            let s = &said[name];
            self.0
                .lock()
                .unwrap()
                .push(format!("said:{name}:{:?}:{}", s.p, s.note));
        }
        // Turn every tool on, the left-out ones too.
        Some(selected.into_iter().chain(unselected).collect())
    }
    fn review_parts(&self, parts: Vec<PromptPartChoice>) -> Option<Vec<u32>> {
        // Send the parts picked, but the last one, which is named for the test.
        let mut on: Vec<&PromptPartChoice> = parts.iter().filter(|p| p.selected).collect();
        let dropped = on.pop().expect("a part was picked");
        for p in &parts {
            if let Some(s) = &p.said {
                self.0
                    .lock()
                    .unwrap()
                    .push(format!("part-said:{}:{}", p.title, s.note));
            }
        }
        self.0.lock().unwrap().push(format!(
            "parts-dropped:{} {}",
            "#".repeat(dropped.level as usize),
            dropped.title
        ));
        Some(on.into_iter().map(|p| p.index).collect())
    }
}

fn sse(events: &[serde_json::Value]) -> String {
    let mut body: String = events.iter().map(|e| format!("data: {e}\n\n")).collect();
    body.push_str("data: [DONE]\n\n");
    body
}

fn delta(d: serde_json::Value, finish: Option<&str>) -> serde_json::Value {
    serde_json::json!({ "choices": [{ "index": 0, "delta": d, "finish_reason": finish }],
        "usage": if finish.is_some() { serde_json::json!({"prompt_tokens": 100, "completion_tokens": 10}) } else { serde_json::Value::Null } })
}

/// Answers each request with the next body; `delay` holds every answer back.
async fn fake_model(bodies: Vec<String>, delay: std::time::Duration) -> String {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        for body in bodies {
            let (mut sock, _) = listener.accept().await.unwrap();
            // Read the request: headers, then Content-Length bytes.
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            loop {
                let n = sock.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf);
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + len {
                        break;
                    }
                }
            }
            tokio::time::sleep(delay).await;
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: text/event-stream\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(body.as_bytes()).await;
        }
    });
    format!("http://{addr}/v1")
}

/// Answers each request with the next (content type, body), and keeps the
/// requests' bodies.
#[tokio::test]
async fn the_review_shows_the_left_out_tools_and_offers_those_turned_back_on() {
    let answer = serde_json::json!({ "model": "jev-test", "answers": {
        "route": { "type": "choice", "choice": "app", "confidence": 0.9, "probabilities": { "app": 0.9 } },
        "needs_themes": { "type": "noul", "noul": 0.02 },
        "needs_your_tools": { "type": "noul", "noul": 0.95 } } });
    let (jev, _) = recording(vec![("application/json", answer.to_string())]).await;
    let (model, sent) = recording(vec![said("A")]).await;
    let mut r = request("a page that shows my public IP address");
    r.tools = vec!["open_url".into(), "create_theme".into()];
    r.clarifier = Some(Arc::new(Clarifier::new(jev, "k".into(), "jev-test".into())));
    r.review_tools = true;
    let events = Events::default();
    let stats = Conversation::new()
        .send(settings(format!("{model}/v1")), r, Box::new(events.clone()))
        .await
        .unwrap();
    assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
    let review = events
        .all()
        .into_iter()
        .find(|e| e.starts_with("review:"))
        .expect("the review was asked");
    let (selected, unselected) = review["review:".len()..].split_once('|').unwrap();
    assert!(
        selected.contains("open_url") && !selected.contains("create_theme"),
        "{review}"
    );
    assert_eq!(unselected, "create_theme");
    // What the prompt clarifier said of each tool comes with it.
    let all = events.all();
    assert!(
        all.contains(&"said:create_theme:Some(0.02):not_needed".to_string()),
        "{all:?}"
    );
    assert!(
        all.contains(&"said:open_url:Some(0.95):needed".to_string()),
        "{all:?}"
    );
    // The listener turned it back on: it is offered, with its section.
    let body: serde_json::Value = serde_json::from_str(&sent.lock().unwrap()[0]).unwrap();
    let tools: Vec<&str> = body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(tools.contains(&"create_theme"), "{tools:?}");
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("# Themes"));
}

#[tokio::test]
async fn the_parts_review_leaves_out_the_parts_turned_off() {
    let (model, sent) = recording(vec![said("A")]).await;
    let mut r = request("a snake game");
    // The automatic prompt, without a prompt clarifier: the usual prompt's parts are picked.
    r.auto_prompt = true;
    r.review_parts = true;
    let events = Events::default();
    let stats = Conversation::new()
        .send(settings(format!("{model}/v1")), r, Box::new(events.clone()))
        .await
        .unwrap();
    assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
    let dropped = events
        .all()
        .into_iter()
        .find_map(|e| e.strip_prefix("parts-dropped:").map(String::from))
        .expect("the parts were reviewed");
    // Without a prompt clarifier, it gave no answer about any part.
    let notes: Vec<String> = events
        .all()
        .into_iter()
        .filter_map(|e| e.strip_prefix("part-said:").map(String::from))
        .collect();
    assert!(
        !notes.is_empty() && notes.iter().any(|n| n.ends_with(":unanswered")),
        "{notes:?}"
    );
    let body: serde_json::Value = serde_json::from_str(&sent.lock().unwrap()[0]).unwrap();
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(
        !system.lines().any(|l| l.trim_end() == dropped),
        "{dropped} is still sent"
    );
}

async fn recording(answers: Vec<(&'static str, String)>) -> (String, Arc<Mutex<Vec<String>>>) {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    let seen = Arc::new(Mutex::new(Vec::new()));
    let kept = seen.clone();
    tokio::spawn(async move {
        for (kind, body) in answers {
            let (mut sock, _) = listener.accept().await.unwrap();
            let mut buf = Vec::new();
            let mut chunk = [0u8; 8192];
            let sent = loop {
                let n = sock.read(&mut chunk).await.unwrap();
                buf.extend_from_slice(&chunk[..n]);
                let text = String::from_utf8_lossy(&buf).to_string();
                if let Some(end) = text.find("\r\n\r\n") {
                    let len = text[..end]
                        .lines()
                        .find_map(|l| {
                            l.to_ascii_lowercase()
                                .strip_prefix("content-length:")
                                .map(|v| v.trim().parse::<usize>().unwrap())
                        })
                        .unwrap_or(0);
                    if buf.len() >= end + 4 + len {
                        break text[end + 4..].to_string();
                    }
                }
            };
            kept.lock().unwrap().push(sent);
            let head = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n",
                body.len()
            );
            let _ = sock.write_all(head.as_bytes()).await;
            let _ = sock.write_all(body.as_bytes()).await;
        }
    });
    (format!("http://{addr}"), seen)
}

fn jev_route(choice: &str) -> (&'static str, String) {
    let answer = serde_json::json!({ "model": "jev-test", "answers": {
        "route": { "type": "choice", "choice": choice, "confidence": 0.9,
                   "probabilities": { choice: 0.9 } } } });
    ("application/json", answer.to_string())
}

fn said(text: &str) -> (&'static str, String) {
    let body = sse(&[
        delta(serde_json::json!({ "content": text }), None),
        delta(serde_json::json!({}), Some("stop")),
    ]);
    ("text/event-stream", body)
}

struct Checked(Arc<Mutex<u32>>);

impl LookupListener for Checked {
    fn on_check(&self) {
        *self.0.lock().unwrap() += 1;
    }
}

fn jev_fits(fits: &[f64]) -> (&'static str, String) {
    let answers: serde_json::Map<String, serde_json::Value> = fits
        .iter()
        .enumerate()
        .map(|(i, noul)| {
            (
                format!("fits_{i}"),
                serde_json::json!({ "type": "noul", "noul": noul }),
            )
        })
        .collect();
    let answer = serde_json::json!({ "model": "jev-test", "answers": answers });
    ("application/json", answer.to_string())
}

#[tokio::test]
async fn the_clarifier_alone_says_which_saved_apps_fit() {
    let (jev, asked) = recording(vec![
        jev_fits(&[0.9, 0.1]),
        jev_fits(&[0.9, 0.8]),
        jev_fits(&[0.1, 0.2]),
    ])
    .await;
    let clarifier = Arc::new(Clarifier::new(jev, "k".into(), "jev-test".into()));
    let checks = Arc::new(Mutex::new(0));
    let candidates = || {
        ["Counter", "Timer"]
            .map(|title| LookupCandidate {
                title: title.into(),
                prompt: format!("a {title}"),
                score: 0.3,
            })
            .into()
    };
    let mut decisions = Vec::new();
    for _ in 0..3 {
        decisions.push(
            decide_lookup(
                Some(clarifier.clone()),
                "a lap counter".into(),
                "en".into(),
                candidates(),
                false,
                Box::new(Checked(checks.clone())),
            )
            .await,
        );
    }
    assert_eq!(
        decisions,
        [
            LookupDecision::Open { index: 0 },
            LookupDecision::Choose {
                indexes: vec![0, 1]
            },
            LookupDecision::Nothing,
        ]
    );
    assert_eq!(*checks.lock().unwrap(), 3);
    let sent: serde_json::Value = serde_json::from_str(&asked.lock().unwrap()[0]).unwrap();
    assert_eq!(sent["state"]["request"], "a lap counter");
    assert!(sent["questions"]["fits_1"]["instructions"]
        .as_str()
        .unwrap()
        .contains("\"Timer\", built for: a Timer"));
}

#[tokio::test]
async fn the_message_box_always_builds_an_app_whatever_the_clarifier_says() {
    let (jev, asked) = recording(vec![
        jev_route("chat"),
        jev_route("chat"),
        jev_route("chat"),
        jev_route("chat"),
    ])
    .await;
    let (model, sent) = recording(vec![said("A"), said("B")]).await;
    let clarifier = Arc::new(Clarifier::new(jev, "k".into(), "jev-test".into()));
    let convo = Conversation::new();
    for text in ["what is a pomodoro", "how long is a break"] {
        let mut r = request(text);
        r.clarifier = Some(clarifier.clone());
        let stats = convo
            .send(
                settings(format!("{model}/v1")),
                r,
                Box::new(Events::default()),
            )
            .await
            .unwrap();
        assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
    }
    let sent: Vec<serde_json::Value> = sent
        .lock()
        .unwrap()
        .iter()
        .map(|b| serde_json::from_str(b).unwrap())
        .collect();
    for b in &sent {
        let system = b["messages"][0]["content"].as_str().unwrap();
        assert!(!system.contains("chat assistant"), "{system}");
        let tools: Vec<&str> = b["tools"]
            .as_array()
            .into_iter()
            .flatten()
            .map(|t| t["function"]["name"].as_str().unwrap())
            .collect();
        assert!(tools.contains(&"render_ui"), "{tools:?}");
    }
    // Jev is asked for the route once, with no "chat" among its choices.
    let first: serde_json::Value = serde_json::from_str(&asked.lock().unwrap()[0]).unwrap();
    assert_eq!(first["state"]["request"], "what is a pomodoro");
    let routes = first["questions"]["route"]["criteria"].as_object().unwrap();
    assert!(!routes.contains_key("chat"), "{routes:?}");
}

#[tokio::test]
async fn the_clarifier_leaves_out_the_tools_of_sections_a_request_does_not_need() {
    let answer = serde_json::json!({ "model": "jev-test", "answers": {
        "route": { "type": "choice", "choice": "app", "confidence": 0.9, "probabilities": { "app": 0.9 } },
        "needs_themes": { "type": "noul", "noul": 0.02 },
        "needs_your_tools": { "type": "noul", "noul": 0.95 } } });
    let (jev, _) = recording(vec![("application/json", answer.to_string())]).await;
    let (model, sent) = recording(vec![said("A")]).await;
    let mut r = request("a page that shows my public IP address");
    r.tools = vec!["open_url".into(), "create_theme".into()];
    r.clarifier = Some(Arc::new(Clarifier::new(jev, "k".into(), "jev-test".into())));
    let convo = Conversation::new();
    let stats = convo
        .send(
            settings(format!("{model}/v1")),
            r,
            Box::new(Events::default()),
        )
        .await
        .unwrap();
    assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
    let body: serde_json::Value = serde_json::from_str(&sent.lock().unwrap()[0]).unwrap();
    let tools: Vec<&str> = body["tools"]
        .as_array()
        .unwrap()
        .iter()
        .map(|t| t["function"]["name"].as_str().unwrap())
        .collect();
    assert!(
        tools.contains(&"open_url") && tools.contains(&"render_ui"),
        "{tools:?}"
    );
    assert!(!tools.contains(&"create_theme"), "{tools:?}");
    // The manual prompt mode leaves out the section about the tool too.
    let system = body["messages"][0]["content"].as_str().unwrap();
    assert!(system.contains("# Your tools"));
    assert!(!system.contains("# Themes"));
}

fn settings(base_url: String) -> ModelSettings {
    ModelSettings {
        provider: "custom".into(),
        base_url,
        api_key: None,
        model: "fake".into(),
        effort: String::new(),
        context_window: 0,
    }
}

fn request(text: &str) -> TurnRequest {
    TurnRequest {
        text: text.into(),
        theme: String::new(),
        language: "en".into(),
        device: "iPad".into(),
        windows: 0,
        tools: vec![],
        prompts_folder: std::env::temp_dir()
            .join("tinker-ffi-test-prompts")
            .to_string_lossy()
            .into(),
        auto_prompt: false,
        folders: vec![],
        scholar: false,
        design: String::new(),
        office: false,
        stats: false,
        connector_tools: vec![],
        connector_notes: String::new(),
        clarifier: None,
        references: Vec::new(),
        reference_tool: false,
        stub_images: false,
        images: Vec::new(),
        review_tools: false,
        review_parts: false,
    }
}

#[tokio::test]
async fn an_office_request_builds_an_openui_app() {
    let args = serde_json::json!({ "title": "Notes", "code": "root = Stack([])" }).to_string();
    let first = sse(&[
        delta(
            serde_json::json!({ "tool_calls": [{ "index": 0, "id": "c1", "type": "function", "function": { "name": "render_openui", "arguments": args } }] }),
            None,
        ),
        delta(serde_json::json!({}), Some("tool_calls")),
    ]);
    let second = sse(&[
        delta(serde_json::json!({ "content": "Done." }), None),
        delta(serde_json::json!({}), Some("stop")),
    ]);
    let url = fake_model(vec![first, second], std::time::Duration::ZERO).await;
    let events = Events::default();
    let mut office = request("a notes form");
    office.office = true;
    office.tools = vec!["render_openui".into()];
    let stats = Conversation::new()
        .send(settings(url), office, Box::new(events.clone()))
        .await
        .unwrap();
    assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
    assert_eq!(stats.system_prompt, "openui");
    assert_eq!(stats.renders, 1);
    assert!(events.all().iter().any(|e| e.starts_with("render:Notes:")));
}

#[tokio::test]
async fn builds_an_app_and_reports_what_it_cost() {
    let args =
        serde_json::json!({ "title": "Counter", "html": "<!doctype html><p>0</p>" }).to_string();
    let (a, b) = args.split_at(args.len() / 2);
    let first = sse(&[
        delta(serde_json::json!({ "content": "Building." }), None),
        delta(
            serde_json::json!({ "tool_calls": [{ "index": 0, "id": "c1", "type": "function", "function": { "name": "render_ui", "arguments": a } }] }),
            None,
        ),
        delta(
            serde_json::json!({ "tool_calls": [{ "index": 0, "function": { "arguments": b } }] }),
            None,
        ),
        delta(serde_json::json!({}), Some("tool_calls")),
    ]);
    let second = sse(&[
        delta(serde_json::json!({ "content": "Here it is." }), None),
        delta(serde_json::json!({}), Some("stop")),
    ]);
    let url = fake_model(vec![first, second], std::time::Duration::ZERO).await;

    let events = Events::default();
    let convo = Conversation::new();
    let stats = convo
        .send(
            settings(url),
            request("a counter"),
            Box::new(events.clone()),
        )
        .await
        .unwrap();

    assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
    assert_eq!((stats.steps, stats.tool_calls, stats.renders), (2, 1, 1));
    assert_eq!(stats.input_tokens, 200);
    assert!(stats.first_token_ms.is_some());
    let all = events.all();
    assert!(all.contains(&"delta:Building.".to_string()), "{all:?}");
    assert!(
        all.iter().any(|e| e.starts_with("render:Counter:")),
        "{all:?}"
    );
    assert_eq!(all.last().unwrap(), "done:true:Here it is.");
    assert!(!convo.is_empty().await);
}

#[tokio::test]
async fn the_model_can_call_a_connectors_tool() {
    let args = serde_json::json!({ "query": "milk" }).to_string();
    let first = sse(&[
        delta(
            serde_json::json!({ "tool_calls": [{ "index": 0, "id": "c1", "type": "function", "function": { "name": "notes_search", "arguments": args } }] }),
            None,
        ),
        delta(serde_json::json!({}), Some("tool_calls")),
    ]);
    let second = sse(&[
        delta(serde_json::json!({ "content": "Found it." }), None),
        delta(serde_json::json!({}), Some("stop")),
    ]);
    let url = fake_model(vec![first, second], std::time::Duration::ZERO).await;
    let events = Events::default();
    let mut ask = request("find my note about milk");
    ask.connector_tools = vec![ConnectorTool {
        name: "notes_search".into(),
        description: "Search the notes.".into(),
        schema:
            serde_json::json!({ "type": "object", "properties": { "query": { "type": "string" } } })
                .to_string(),
    }];
    ask.connector_notes = "- Notes (tools start with `notes_`).\n".into();
    let stats = Conversation::new()
        .send(settings(url), ask, Box::new(events.clone()))
        .await
        .unwrap();
    assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
    let all = events.all();
    assert!(all.contains(&"tool:notes_search".to_string()), "{all:?}");
    assert_eq!(all.last().unwrap(), "done:false:Found it.");
}

#[tokio::test]
async fn stopping_a_request_reports_it_cancelled() {
    let slow = sse(&[delta(
        serde_json::json!({ "content": "late" }),
        Some("stop"),
    )]);
    let url = fake_model(vec![slow], std::time::Duration::from_secs(5)).await;
    let convo = Arc::new(Conversation::new());
    let c = convo.clone();
    let stopper = tokio::spawn(async move {
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        c.cancel();
    });
    let stats = convo
        .send(settings(url), request("hello"), Box::new(Events::default()))
        .await
        .unwrap();
    stopper.await.unwrap();
    assert_eq!(stats.outcome, "cancelled");
}

#[tokio::test]
async fn a_failing_model_is_an_error_outcome_and_can_be_retried() {
    // Nothing listens on this port.
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}/v1", listener.local_addr().unwrap());
    drop(listener);
    let convo = Conversation::new();
    let stats = convo
        .send(settings(url), request("hello"), Box::new(Events::default()))
        .await
        .unwrap();
    assert_eq!(stats.outcome, "error");
    assert!(stats.error.is_some());
    // The failed request left no trace in the history.
    assert!(convo.is_empty().await);
}

#[tokio::test]
async fn app_pictures_can_go_to_the_model_as_placeholders() {
    let picture = format!("data:image/png;base64,{}", "A".repeat(4000));
    let html = format!("<!doctype html><img src=\"{picture}\">");
    for stub in [false, true] {
        let (model, sent) = recording(vec![said("Done.")]).await;
        let convo = Conversation::new();
        convo
            .seed_saved_app(7, "Photo".into(), html.clone(), "a photo".into(), vec![])
            .await;
        let mut req = request("make it bigger");
        req.stub_images = stub;
        let stats = convo
            .send(
                settings(format!("{model}/v1")),
                req,
                Box::new(Events::default()),
            )
            .await
            .unwrap();
        assert_eq!(stats.outcome, "ok", "{:?}", stats.error);
        let body = sent.lock().unwrap()[0].clone();
        assert_eq!(body.contains(&"A".repeat(4000)), !stub, "stub {stub}");
        assert_eq!(body.contains("tinker-img-"), stub, "stub {stub}");
    }
}

/// With OpenUI asked for but `render_openui` turned off (not in the app's tools), the request
/// gets `render_ui` alone; with it, `render_openui` alone: never both.
#[tokio::test]
async fn one_tool_shows_the_app() {
    for (listed, want, not) in [(false, "render_ui", "render_openui"), (true, "render_openui", "render_ui")] {
        let (model, sent) = recording(vec![said("A")]).await;
        let mut r = request("a notes form");
        r.office = true;
        if listed {
            r.tools = vec!["render_openui".into()];
        }
        Conversation::new()
            .send(settings(format!("{model}/v1")), r, Box::new(Events::default()))
            .await
            .unwrap();
        let body: serde_json::Value = serde_json::from_str(&sent.lock().unwrap()[0]).unwrap();
        let tools: Vec<String> = body["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["function"]["name"].as_str().unwrap_or_default().to_string())
            .collect();
        assert!(tools.iter().any(|t| t == want) && !tools.iter().any(|t| t == not), "{tools:?}");
    }
}
