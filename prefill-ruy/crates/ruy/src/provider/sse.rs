/// A single decoded Server-Sent Events (SSE) frame.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SseEvent {
    pub event: Option<String>,
    pub data: String,
}

/// Incremental UTF-8-safe SSE frame parser.
///
/// Buffers raw bytes until an ASCII newline (`\n`) arrives so multi-byte UTF-8
/// characters split across TCP chunks are never corrupted.
#[derive(Debug, Default)]
pub struct SseParser {
    buf: Vec<u8>,
    event: Option<String>,
    data_lines: Vec<String>,
}

impl SseParser {
    pub fn new() -> Self {
        Self::default()
    }

    /// Feeds raw bytes from the HTTP stream and returns any complete events.
    pub fn push(&mut self, bytes: &[u8]) -> Vec<SseEvent> {
        self.buf.extend_from_slice(bytes);
        let mut events = Vec::new();

        while let Some(nl_pos) = self.buf.iter().position(|&b| b == b'\n') {
            let mut raw_line: Vec<u8> = self.buf.drain(..=nl_pos).collect();
            raw_line.pop(); // remove '\n'
            if raw_line.last() == Some(&b'\r') {
                raw_line.pop(); // remove '\r'
            }
            let line = String::from_utf8_lossy(&raw_line);
            self.process_line(&line, &mut events);
        }

        events
    }

    /// Flushes any trailing line/frame at EOF.
    pub fn finish(&mut self) -> Option<SseEvent> {
        let mut events = Vec::new();
        if !self.buf.is_empty() {
            let mut raw_line = std::mem::take(&mut self.buf);
            if raw_line.last() == Some(&b'\r') {
                raw_line.pop();
            }
            let line = String::from_utf8_lossy(&raw_line);
            self.process_line(&line, &mut events);
        }
        if let Some(ev) = self.dispatch() {
            events.push(ev);
        }
        events.into_iter().next()
    }

    fn process_line(&mut self, line: &str, out: &mut Vec<SseEvent>) {
        if line.is_empty() {
            if let Some(ev) = self.dispatch() {
                out.push(ev);
            }
            return;
        }
        if line.starts_with(':') {
            return;
        }
        let (field, raw_value) = match line.split_once(':') {
            Some((f, v)) => (f, v),
            None => (line, ""),
        };
        let value = raw_value.strip_prefix(' ').unwrap_or(raw_value);
        match field {
            "event" => self.event = Some(value.to_string()),
            "data" => self.data_lines.push(value.to_string()),
            _ => {}
        }
    }

    fn dispatch(&mut self) -> Option<SseEvent> {
        let event = self.event.take();
        if self.data_lines.is_empty() {
            return None;
        }
        let data = std::mem::take(&mut self.data_lines).join("\n");
        if data.is_empty() {
            return None;
        }
        Some(SseEvent { event, data })
    }
}

#[cfg(test)]
mod tests {
    use super::{SseEvent, SseParser};

    #[test]
    fn handles_split_utf8_byte_by_byte() {
        let payload = "event: delta\ndata: hi 🚀 café\n\n";
        let mut parser = SseParser::new();
        let mut events = Vec::new();
        for b in payload.as_bytes() {
            events.extend(parser.push(std::slice::from_ref(b)));
        }
        assert_eq!(
            events,
            vec![SseEvent {
                event: Some("delta".to_string()),
                data: "hi 🚀 café".to_string(),
            }]
        );
    }

    #[test]
    fn handles_crlf_and_lf_interchangeably() {
        let mut parser = SseParser::new();
        let events = parser.push(b"event: a\r\ndata: first\r\n\r\ndata: second\n\n");
        assert_eq!(
            events,
            vec![
                SseEvent {
                    event: Some("a".to_string()),
                    data: "first".to_string(),
                },
                SseEvent {
                    event: None,
                    data: "second".to_string(),
                },
            ]
        );
    }

    #[test]
    fn joins_multiline_data_and_ignores_comments() {
        let mut parser = SseParser::new();
        let raw = b": keep-alive\n\nevent: msg\n: comment\ndata: line1\ndata: line2\nid: 7\n\n";
        let events = parser.push(raw);
        assert_eq!(
            events,
            vec![SseEvent {
                event: Some("msg".to_string()),
                data: "line1\nline2".to_string(),
            }]
        );
    }

    #[test]
    fn parses_done_marker_and_flushes_at_eof() {
        let mut parser = SseParser::new();
        assert!(parser.push(b"data: [DONE]").is_empty());
        assert_eq!(
            parser.finish(),
            Some(SseEvent {
                event: None,
                data: "[DONE]".to_string(),
            })
        );
        assert_eq!(parser.finish(), None);
    }
}
