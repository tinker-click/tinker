//! Minimal Server-Sent Events parser (enough for LLM streaming APIs).

#[derive(Debug, PartialEq, Eq)]
pub struct SseEvent {
    pub event: String,
    pub data: String,
}

#[derive(Default)]
pub struct SseParser {
    buf: Vec<u8>,
}

impl SseParser {
    pub fn push(&mut self, chunk: &[u8]) -> Vec<SseEvent> {
        self.buf
            .extend(chunk.iter().copied().filter(|b| *b != b'\r'));
        let mut out = Vec::new();
        while let Some(pos) = self.buf.windows(2).position(|w| w == b"\n\n") {
            let raw: Vec<u8> = self.buf.drain(..pos + 2).collect();
            let text = String::from_utf8_lossy(&raw);
            let mut ev = SseEvent {
                event: String::new(),
                data: String::new(),
            };
            for line in text.lines() {
                if let Some(v) = line.strip_prefix("event:") {
                    ev.event = v.trim().to_string();
                } else if let Some(v) = line.strip_prefix("data:") {
                    if !ev.data.is_empty() {
                        ev.data.push('\n');
                    }
                    ev.data.push_str(v.strip_prefix(' ').unwrap_or(v));
                }
            }
            if !ev.data.is_empty() || !ev.event.is_empty() {
                out.push(ev);
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_events_split_across_chunks() {
        let mut p = SseParser::default();
        assert!(p.push(b"event: ping\r\ndata: {\"a\"").is_empty());
        let evs = p.push(b":1}\r\n\r\ndata: [DONE]\n\n");
        assert_eq!(
            evs,
            vec![
                SseEvent {
                    event: "ping".into(),
                    data: "{\"a\":1}".into()
                },
                SseEvent {
                    event: "".into(),
                    data: "[DONE]".into()
                },
            ]
        );
    }

    #[test]
    fn skips_keep_alive_comments() {
        let mut p = SseParser::default();
        let evs = p.push(b": OPENROUTER PROCESSING\n\ndata: {}\n\n");
        assert_eq!(evs.len(), 1);
        assert_eq!(evs[0].data, "{}");
    }

    #[test]
    fn keeps_multibyte_chars_split_across_chunks() {
        let mut p = SseParser::default();
        let bytes = "data: olá\n\n".as_bytes();
        let (a, b) = bytes.split_at(8);
        assert!(p.push(a).is_empty());
        assert_eq!(p.push(b)[0].data, "olá");
    }
}
