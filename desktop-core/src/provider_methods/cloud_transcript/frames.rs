//! The live stream's server-sent events (`ready`, `events`, `resync`,
//! `end`), read incrementally from bytes.

use super::window::Key;
use serde_json::Value;

/// The most one frame may hold. Cloud splits a large advance over several.
const MAX_FRAME: usize = 8 * 1024 * 1024;

#[derive(Clone, Debug, PartialEq)]
pub(super) enum Frame {
    /// The stream is open: what is stored from here on will arrive on it.
    Ready,
    Events {
        events: Vec<Value>,
        removed: Vec<Key>,
        /// Only on the last frame of an advance.
        cursor: Option<String>,
    },
    /// The held transcript no longer fits; load it again.
    Resync,
    End {
        renew: bool,
        cursor: Option<String>,
    },
}

/// The stream sent something that is not a frame, or one over the limit.
#[derive(Debug, PartialEq)]
pub(super) struct Malformed;

#[derive(Default)]
pub(super) struct Parser {
    line: Vec<u8>,
    data: Vec<u8>,
    event: String,
    after_cr: bool,
}

impl Parser {
    /// Reads `bytes`, adding each frame they complete to `out`.
    pub(super) fn push(&mut self, bytes: &[u8], out: &mut Vec<Frame>) -> Result<(), Malformed> {
        for &byte in bytes {
            let ends_crlf = std::mem::take(&mut self.after_cr) && byte == b'\n';
            if ends_crlf {
                continue;
            }
            if byte == b'\r' || byte == b'\n' {
                self.after_cr = byte == b'\r';
                out.extend(self.end_line()?);
                continue;
            }
            if self.line.len() + self.data.len() >= MAX_FRAME {
                return Err(Malformed);
            }
            self.line.push(byte);
        }
        Ok(())
    }

    fn end_line(&mut self) -> Result<Option<Frame>, Malformed> {
        let line = std::mem::take(&mut self.line);
        if line.is_empty() {
            let event = std::mem::take(&mut self.event);
            let data = std::mem::take(&mut self.data);
            return if data.is_empty() {
                Ok(None)
            } else {
                frame(&event, &data)
            };
        }
        let line = std::str::from_utf8(&line).map_err(|_| Malformed)?;
        // A comment (a keep-alive) has an empty field name.
        let (field, value) = line.split_once(':').unwrap_or((line, ""));
        let value = value.strip_prefix(' ').unwrap_or(value);
        match field {
            "event" => self.event = value.to_string(),
            "data" => {
                if !self.data.is_empty() {
                    self.data.push(b'\n');
                }
                self.data.extend_from_slice(value.as_bytes());
            }
            _ => {}
        }
        Ok(None)
    }
}

/// A frame by its event name; one this build does not know is skipped.
fn frame(event: &str, data: &[u8]) -> Result<Option<Frame>, Malformed> {
    if !matches!(event, "ready" | "events" | "resync" | "end") {
        return Ok(None);
    }
    let data: Value = serde_json::from_slice(data).map_err(|_| Malformed)?;
    let cursor = data["cursor"].as_str().map(str::to_string);
    Ok(Some(match event {
        "ready" => Frame::Ready,
        "resync" => Frame::Resync,
        "end" => Frame::End {
            renew: data["reason"] == "renew",
            cursor,
        },
        _ => Frame::Events {
            events: data["events"].as_array().ok_or(Malformed)?.clone(),
            // A removal that cannot be read would leave a deleted line shown.
            removed: data["removed"]
                .as_array()
                .ok_or(Malformed)?
                .iter()
                .map(|key| Key::of(key).ok_or(Malformed))
                .collect::<Result<_, _>>()?,
            cursor,
        },
    }))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn parse(bytes: &[u8], step: usize) -> Result<Vec<Frame>, Malformed> {
        let (mut parser, mut out) = (Parser::default(), Vec::new());
        for chunk in bytes.chunks(step) {
            parser.push(chunk, &mut out)?;
        }
        Ok(out)
    }

    #[test]
    fn every_frame_is_read_however_the_bytes_are_split() {
        let key = json!({"machineId": "m", "source": "claude", "kind": "k", "eventId": "e0"});
        let stream = format!(
            ": hi\n\nevent: ready\ndata: {{\"sessionId\":\"s\",\"source\":\"claude\",\"complete\":true}}\n\n\
             event: events\r\ndata: {{\"events\":[{{\"eventId\":\"é\"}}],\"removed\":[{key}],\"cursor\":\"c1\",\"storedAt\":null}}\r\n\r\n\
             :\n\nevent: later\ndata: not json\n\n\
             event: resync\ndata: {{\"reason\":\"source_removed\"}}\n\n\
             event: end\ndata: {{\"reason\":\"renew\",\"cursor\":\"c2\"}}\n\n\
             event: end\ndata: {{\"reason\":\"closed\"}}\n\n"
        );
        let expected = vec![
            Frame::Ready,
            Frame::Events {
                events: vec![json!({"eventId": "é"})],
                removed: vec![Key::of(&key).unwrap()],
                cursor: Some("c1".into()),
            },
            Frame::Resync,
            Frame::End {
                renew: true,
                cursor: Some("c2".into()),
            },
            Frame::End {
                renew: false,
                cursor: None,
            },
        ];
        for step in [1, 2, 7, stream.len()] {
            assert_eq!(parse(stream.as_bytes(), step).unwrap(), expected, "{step}");
        }
    }

    #[test]
    fn a_frame_cut_short_is_not_delivered() {
        assert_eq!(parse(b"event: resync\ndata: {}\n", 5), Ok(vec![]));
    }

    #[test]
    fn what_cannot_be_read_is_malformed() {
        for bad in [
            "event: events\ndata: {\n\n",
            "event: events\ndata: {\"events\":[]}\n\n",
            "event: events\ndata: {\"events\":[],\"removed\":[{\"eventId\":\"e\"}]}\n\n",
        ] {
            assert_eq!(parse(bad.as_bytes(), 9), Err(Malformed), "{bad}");
        }
        assert_eq!(parse(&vec![b'x'; MAX_FRAME + 1], 4096), Err(Malformed));
    }
}
