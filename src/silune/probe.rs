//! A probe records a single observation. It never grants a live controller session.
use crate::{config::Config, hidlink::RawHidLink};
use serde::Serialize;
use serde_json::{json, Value};

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "snake_case")]
pub(super) enum ProbeError {
    NotFound,
    NoReply,
}

#[derive(Clone, Copy, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Observation {
    at_ms: i64,
    ok: bool,
    firmware: Option<u8>,
    protocol: Option<u8>,
    mouse: Option<bool>,
    error: Option<ProbeError>,
}

pub(super) type ResultFrame = Result<(u8, u8, Option<bool>), ProbeError>;

pub(super) fn observe(config: &Config) -> ResultFrame {
    let link = RawHidLink::new(config);
    if !link.connect() {
        return Err(ProbeError::NotFound);
    }
    let hello = link.handshake();
    let stats = if hello.ok { link.read_stats(650) } else { None };
    link.close();
    let frame = stats.ok_or(ProbeError::NoReply)?.frame;
    Ok((frame.firmware, frame.proto, frame.mouse_ready))
}

impl Observation {
    fn new(result: ResultFrame, at_ms: i64) -> Self {
        let frame = result.ok();
        Self {
            at_ms,
            ok: frame.is_some(),
            firmware: frame.map(|v| v.0),
            protocol: frame.map(|v| v.1),
            mouse: frame.and_then(|v| v.2),
            error: result.err(),
        }
    }
}

#[derive(Default)]
pub(super) struct ProbeHistory(Option<Observation>);
impl ProbeHistory {
    pub(super) fn snapshot(&self) -> Value {
        json!({
            "standalone": true, "checked": self.0.is_some(), "connected": false,
            "trigger": false, "paused": true, "lastProbe": self.0
        })
    }

    pub(super) fn record(&mut self, result: ResultFrame, at_ms: i64) -> Value {
        let observation = Observation::new(result, at_ms);
        self.0 = Some(observation);
        let mut reply = json!(observation);
        reply["state"] = self.snapshot();
        reply
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn remembers_most_recent_probe_without_marking_it_live() {
        let mut history = ProbeHistory::default();
        assert_eq!(history.snapshot()["checked"], false);
        let seen = history.record(Ok((8, 5, Some(true))), 1000);
        assert_eq!(seen["ok"], true);
        assert_eq!(seen["mouse"], true);
        assert_eq!(seen["state"], history.snapshot());
        assert_eq!(seen["state"]["checked"], true);
        assert_eq!(seen["state"]["connected"], false);
        assert_eq!(seen["state"]["lastProbe"]["atMs"], 1000);
        assert_eq!(seen["state"]["lastProbe"]["firmware"], 8);

        let failure = history.record(Err(ProbeError::NoReply), 2000);
        assert_eq!(failure["error"], "no_reply");
        assert_eq!(failure["state"], history.snapshot());
        assert_eq!(failure["state"]["lastProbe"]["ok"], false);
        assert_eq!(failure["state"]["lastProbe"]["atMs"], 2000);
        assert!(failure["state"]["lastProbe"]["firmware"].is_null());

        let unknown_mouse = history.record(Ok((7, 5, None)), 3000);
        assert!(unknown_mouse["mouse"].is_null());
        assert!(unknown_mouse["error"].is_null());
    }
}
