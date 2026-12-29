//! Decode the WebView envelope before selecting a queue. The regular worker
//! owns domain validation. Window messages never reach that worker.
use serde::Deserialize;
use serde_json::Value;

const MAX_MESSAGE_BYTES: usize = 128 * 1024;
const MAX_SAFE_INTEGER: u64 = (1 << 53) - 1;

#[derive(Deserialize)]
#[serde(tag = "window", rename_all = "camelCase", deny_unknown_fields)]
enum Frame {
    Close,
    Minimize,
    Full,
    Escape,
    Resize { edge: u8 },
}

impl Frame {
    fn message(self) -> Option<(usize, isize)> {
        Some(match self {
            Self::Close => (0, 0),
            Self::Minimize => (1, 0),
            Self::Full => (2, 0),
            Self::Escape => (6, 0),
            Self::Resize { edge } if (1..=8).contains(&edge) => (7, edge.into()),
            Self::Resize { .. } => return None,
        })
    }
}

pub(super) enum Message {
    Frame(usize, isize),
    Request { seq: u64, data: Value },
}

pub(super) fn decode(text: &str) -> Option<Message> {
    if text.len() > MAX_MESSAGE_BYTES {
        return None;
    }
    let data: Value = serde_json::from_str(text).ok()?;
    if data.get("window").is_some() {
        if data.get("action").is_some() || data.get("seq").is_some() {
            return None;
        }
        let frame = Frame::deserialize(&data).ok()?;
        let (op, edge) = frame.message()?;
        return Some(Message::Frame(op, edge));
    }
    let seq = data["seq"].as_u64()?;
    let action = data["action"].as_str()?;
    if !(1..=MAX_SAFE_INTEGER).contains(&seq)
        || action.is_empty()
        || action.len() > 64
        || !action.is_ascii()
    {
        return None;
    }
    Some(Message::Request { seq, data })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn frame_fields_are_checked_before_posting_native_messages() {
        for (msg, op, edge) in [
            (r#"{"window":"minimize"}"#, 1, 0),
            (r#"{"window":"full"}"#, 2, 0),
            (r#"{"window":"escape"}"#, 6, 0),
            (r#"{"window":"resize","edge":8}"#, 7, 8),
        ] {
            assert!(matches!(decode(msg), Some(Message::Frame(x,y)) if x == op && y == edge));
        }
        for bad in [
            r#"{"window":"mini"}"#,
            r#"{"window":"mini","edge":"nano"}"#,
            r#"{"window":"compactSize","edge":"mini"}"#,
            r#"{"window":"pin"}"#,
            r#"{"window":"resize","edge":9}"#,
            r#"{"window":"resize","edge":"left"}"#,
            r#"{"window":"mini","edge":"huge"}"#,
            r#"{"window":"compactSize"}"#,
            r#"{"window":"close","action":"init","seq":1}"#,
            r#"{"action":"devices","seq":0}"#,
            r#"{"action":"devices","seq":9007199254740992}"#,
        ] {
            assert!(decode(bad).is_none());
        }
    }
    #[test]
    fn workspace_requests_fit_and_oversized_messages_are_refused() {
        let request = |size| {
            serde_json::json!({"action":"workspaceSave","seq":42,"record":"a".repeat(size)})
                .to_string()
        };
        assert!(matches!(
            decode(&request(32768)),
            Some(Message::Request { seq: 42, .. })
        ));
        assert!(decode(&request(MAX_MESSAGE_BYTES)).is_none());
    }
}
