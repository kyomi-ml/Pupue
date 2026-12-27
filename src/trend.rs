//! Whole-session counters, ported from `core/runtime/trend.py`.
//!
//! `Trend` turns the cumulative capture histogram and replay counters into
//! bounded one-minute summaries. Bucket width doubles as the session grows so
//! a multi-hour run still fits next to the 90-sample replay in a 64 KiB session
//! file. All arithmetic is done on the journal worker; no per-frame work and no
//! extra files are involved.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use serde_json::Value;

/// Stage counters copied from capture attribution (same order as Python).
pub const STAGES: [&str; 4] = ["capture", "detector", "before_capture", "between_ticks"];
/// Exact set of fields accepted in a serialized trend point.
pub const FIELDS: [&str; 19] = [
    "start_s",
    "end_s",
    "active_s",
    "limit",
    "fps",
    "p95_ms",
    "p99_ms",
    "gaps",
    "peak_ms",
    "render_slow",
    "cpu",
    "system_cpu",
    "private_mib",
    "handles",
    "stalls",
    "capture",
    "detector",
    "before_capture",
    "between_ticks",
];
/// Maximum number of completed buckets before adjacent pairs are merged.
pub const MAX_BUCKETS: usize = 64;
const NULLABLE: [&str; 7] = [
    "fps",
    "p95_ms",
    "p99_ms",
    "cpu",
    "system_cpu",
    "private_mib",
    "handles",
];

/// One replay sample, as recorded by the journal worker.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct TrendPoint {
    pub ms: u64,
    pub frames: u64,
    pub paused: bool,
    pub gaps: u64,
    pub stalls: u64,
    pub gap_ms: f64,
}

/// Live capture state the trend needs from the trigger.
pub struct TrendSource<'a> {
    /// The cumulative 2001-bin frame-gap histogram (never mutated here).
    pub intervals: &'a [u64],
    /// Selected capture cap, not the temporary relief cap.
    pub capture_hz: u32,
    /// Whether the colour trigger is on.
    pub trigger_on: bool,
    /// Cumulative attribution counters in [`STAGES`] order.
    pub slow_counts: [u64; 4],
    /// On the final sample only: the panel's slow-render counter, when known.
    pub render_slow: Option<u64>,
}

/// Serialized trend point. Field set and types match `trend.valid`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TrendSummary {
    pub start_s: f64,
    pub end_s: f64,
    pub active_s: f64,
    pub limit: u32,
    pub fps: Option<f64>,
    pub p95_ms: Option<f64>,
    pub p99_ms: Option<f64>,
    pub peak_ms: f64,
    pub cpu: Option<f64>,
    pub system_cpu: Option<f64>,
    pub private_mib: Option<f64>,
    pub handles: Option<u64>,
    pub gaps: u64,
    pub stalls: u64,
    pub render_slow: u64,
    pub capture: u64,
    pub detector: u64,
    pub before_capture: u64,
    pub between_ticks: u64,
}

fn round_to(value: f64, places: i32) -> f64 {
    let scale = 10f64.powi(places);
    (value * scale).round() / scale
}

/// Validate optional local history before displaying a saved session.
///
/// A saved file is untrusted input: keys must match exactly, nullable fields may
/// be null, all other values must be finite non-negative numbers below 2^53,
/// windows must not go backwards or overlap, and `active_s` may not exceed the
/// window span (plus 2 ms of rounding tolerance).
pub fn valid(points: &Value) -> bool {
    let Some(items) = points.as_array() else {
        return false;
    };
    if items.is_empty() || items.len() > MAX_BUCKETS + 1 {
        return false;
    }
    let mut previous_end = 0.0f64;
    for item in items {
        let Some(object) = item.as_object() else {
            return false;
        };
        if object.len() != FIELDS.len() || !FIELDS.iter().all(|key| object.contains_key(*key)) {
            return false;
        }
        for (key, value) in object {
            if value.is_null() {
                if NULLABLE.contains(&key.as_str()) {
                    continue;
                }
                return false;
            }
            match value.as_f64() {
                Some(number)
                    if number.is_finite() && (0.0..9007199254740992.0).contains(&number) => {}
                _ => return false,
            }
        }
        let number = |key: &str| object.get(key).and_then(Value::as_f64).unwrap_or(f64::NAN);
        let start_s = number("start_s");
        let end_s = number("end_s");
        let active_s = number("active_s");
        if start_s < previous_end || end_s <= start_s || active_s > end_s - start_s + 0.002 {
            return false;
        }
        previous_end = end_s;
    }
    true
}

/// Nearest-rank P95/P99 from a `bucket_0.1ms -> count` histogram.
fn percentiles(hist: &BTreeMap<usize, u64>) -> (Option<f64>, Option<f64>) {
    let total: u64 = hist.values().sum();
    if total == 0 {
        return (None, None);
    }
    let mut count: u64 = 0;
    let mut p95: Option<f64> = None;
    for (bucket, n) in hist {
        count += *n;
        if p95.is_none() && count * 100 >= 95 * total {
            p95 = Some(*bucket as f64 / 10.0);
        }
        if count * 100 >= 99 * total {
            return (p95, Some(*bucket as f64 / 10.0));
        }
    }
    (p95, None)
}

#[derive(Debug, Clone)]
struct Window {
    start: u64,
    end: u64,
    /// `None` = not yet known, `Some(0)` = mixed rates (not comparable).
    limit: Option<u32>,
    frames: u64,
    /// Active milliseconds.
    active: u64,
    peak: f64,
    memory: Option<f64>,
    handles: Option<u64>,
    totals: BTreeMap<String, f64>,
    hist: BTreeMap<usize, u64>,
}

impl Window {
    fn new(start: u64) -> Self {
        Window {
            start,
            end: start,
            limit: None,
            frames: 0,
            active: 0,
            peak: 0.0,
            memory: None,
            handles: None,
            totals: BTreeMap::new(),
            hist: BTreeMap::new(),
        }
    }

    /// Combine raw counts; never average FPS or percentiles.
    fn extend(&mut self, other: &Window) {
        self.end = other.end;
        match self.limit {
            None => self.limit = other.limit,
            Some(current) => {
                if let Some(other_limit) = other.limit {
                    if current != other_limit {
                        self.limit = Some(0);
                    }
                }
            }
        }
        self.frames += other.frames;
        self.active += other.active;
        self.peak = self.peak.max(other.peak);
        for (key, value) in &other.totals {
            *self.totals.entry(key.clone()).or_insert(0.0) += *value;
        }
        for (bucket, count) in &other.hist {
            *self.hist.entry(*bucket).or_insert(0) += *count;
        }
        self.memory = other.memory;
        self.handles = other.handles;
    }

    fn total(&self, key: &str) -> f64 {
        self.totals.get(key).copied().unwrap_or(0.0)
    }

    fn total_u64(&self, key: &str) -> u64 {
        self.total(key).max(0.0).round() as u64
    }

    /// `avg(key)` in Python: `None` when no sample of `key` was taken.
    fn average(&self, key: &str) -> Option<f64> {
        let n = self.total(&format!("{key}_n"));
        if n > 0.0 {
            Some(round_to(self.total(key) / n, 2))
        } else {
            None
        }
    }

    fn summary(&self) -> TrendSummary {
        let limit = self.limit.unwrap_or(0);
        let comparable = limit != 0 && self.active > 0;
        let (p95, p99) = if comparable {
            percentiles(&self.hist)
        } else {
            (None, None)
        };
        let fps = if comparable {
            Some(round_to(
                1000.0 * self.frames as f64 / self.active as f64,
                2,
            ))
        } else {
            None
        };
        let hist_peak = self
            .hist
            .keys()
            .next_back()
            .map_or(0.0, |bucket| *bucket as f64 / 10.0);
        TrendSummary {
            start_s: self.start as f64 / 1000.0,
            end_s: self.end as f64 / 1000.0,
            active_s: self.active as f64 / 1000.0,
            limit,
            fps,
            p95_ms: p95,
            p99_ms: p99,
            peak_ms: round_to(self.peak.max(hist_peak), 2),
            cpu: self.average("cpu"),
            system_cpu: self.average("system_cpu"),
            private_mib: self.memory,
            handles: self.handles,
            gaps: self.total_u64("gaps"),
            stalls: self.total_u64("stalls"),
            render_slow: self.total_u64("render_slow"),
            capture: self.total_u64("capture"),
            detector: self.total_u64("detector"),
            before_capture: self.total_u64("before_capture"),
            between_ticks: self.total_u64("between_ticks"),
        }
    }
}

/// One-minute buckets, doubling resolution in time as the session grows.
#[derive(Debug, Clone)]
pub struct Trend {
    width: u64,
    completed: Vec<Window>,
    rows: Vec<TrendSummary>,
    window: Option<Window>,
    published: u64,
    last_published_gaps: u64,
    /// Published summaries: completed rows plus the current partial window.
    pub points: Vec<TrendSummary>,
    // Previous-sample state.
    active: bool,
    rate: u32,
    frames: u64,
    counts: BTreeMap<String, u64>,
    peak: f64,
    base: Vec<u64>,
}

impl Default for Trend {
    fn default() -> Self {
        Self::new()
    }
}

impl Trend {
    pub fn new() -> Self {
        Trend {
            width: 60_000,
            completed: Vec::new(),
            rows: Vec::new(),
            window: None,
            published: 0,
            last_published_gaps: 0,
            points: Vec::new(),
            active: false,
            rate: 0,
            frames: 0,
            counts: BTreeMap::new(),
            peak: 0.0,
            base: Vec::new(),
        }
    }

    /// Feed one sampled point. `final_` closes the current partial window.
    ///
    /// Samples straddling a pause, disabled capture or rate change are dropped;
    /// zero-frame time in a running session is still counted so a stall is not
    /// hidden. The caller's histogram is only read, never modified.
    pub fn observe(
        &mut self,
        point: &TrendPoint,
        src: &TrendSource<'_>,
        perf: &Value,
        final_: bool,
    ) {
        let ms = point.ms;
        let frames = point.frames;
        let active = !point.paused && src.trigger_on;
        let rate = src.capture_hz;
        let mut counters: BTreeMap<String, u64> = BTreeMap::new();
        for (name, value) in STAGES.iter().zip(src.slow_counts.iter()) {
            counters.insert((*name).to_string(), *value);
        }
        counters.insert("gaps".into(), point.gaps);
        counters.insert("stalls".into(), point.stalls);
        let render = if final_ { src.render_slow } else { None };
        let render_slow = render.unwrap_or_else(|| {
            perf.get("render_slow")
                .and_then(Value::as_f64)
                .filter(|value| value.is_finite() && *value >= 0.0)
                .map_or(0, |value| value.round() as u64)
        });
        counters.insert("render_slow".into(), render_slow);

        let had_window = self.window.is_some();
        if !had_window {
            self.window = Some(Window::new(ms));
            self.base = src.intervals.to_vec();
            self.published = ms;
        } else {
            let previous_end = self.window.as_ref().unwrap().end;
            let elapsed = match ms.checked_sub(previous_end) {
                Some(elapsed) => elapsed,
                None => return,
            };
            let previous_active = self.active;
            let window = self.window.as_mut().unwrap();
            if self.rate != rate {
                window.limit = Some(0);
            } else if active && previous_active {
                match window.limit {
                    None => window.limit = Some(rate),
                    Some(limit) if limit != rate => window.limit = Some(0),
                    _ => {}
                }
                window.active += elapsed;
                window.frames += frames.saturating_sub(self.frames);
            }
            window.end = ms;
            for (key, count) in &counters {
                let previous = self.counts.get(key).copied().unwrap_or(0);
                *window.totals.entry(key.clone()).or_insert(0.0) +=
                    count.saturating_sub(previous) as f64;
            }
            if point.gap_ms > self.peak {
                window.peak = window.peak.max(point.gap_ms);
            }
            if !final_ {
                if let Some(recent) = perf.get("recent_peak_ms").and_then(Value::as_f64) {
                    if recent.is_finite() {
                        window.peak = window.peak.max(recent);
                    }
                }
                for (key, value) in [
                    (
                        "cpu",
                        perf.get("cpu")
                            .and_then(|cpu| cpu.get("total"))
                            .and_then(Value::as_f64),
                    ),
                    ("system_cpu", perf.get("system_cpu").and_then(Value::as_f64)),
                ] {
                    if let Some(value) = value.filter(|value| value.is_finite()) {
                        *window.totals.entry(key.to_string()).or_insert(0.0) += value;
                        *window.totals.entry(format!("{key}_n")).or_insert(0.0) += 1.0;
                    }
                }
            }
            if let Some(memory) = perf.get("memory") {
                if let Some(bytes) = memory.get("private_bytes").and_then(Value::as_f64) {
                    if bytes.is_finite() {
                        window.memory = Some(round_to(bytes / 1_048_576.0, 2));
                    }
                }
                if let Some(handles) = memory.get("handles") {
                    if let Some(value) = handles.as_u64() {
                        window.handles = Some(value);
                    } else if let Some(value) = handles.as_f64() {
                        if value.is_finite() && value >= 0.0 {
                            window.handles = Some(value.round() as u64);
                        }
                    }
                }
            }
        }
        self.active = active;
        self.rate = rate;
        self.frames = frames;
        self.counts = counters;
        self.peak = point.gap_ms;

        if !had_window {
            return;
        }
        let (window_end, window_start, close) = {
            let window = self.window.as_ref().unwrap();
            (
                window.end,
                window.start,
                window.end > window.start && window.end - window.start >= self.width,
            )
        };
        if window_end <= window_start {
            return;
        }
        if !(close
            || final_
            || self.points.is_empty()
            || ms / 15_000 > self.published / 15_000
            || point.gaps > self.last_published_gaps)
        {
            return;
        }

        let hist = src.intervals.to_vec();
        {
            let window = self.window.as_mut().unwrap();
            let mut buckets = BTreeMap::new();
            for (index, count) in hist.iter().enumerate() {
                let base = self.base.get(index).copied().unwrap_or(0);
                if *count > base {
                    buckets.insert(index, *count - base);
                }
            }
            window.hist = buckets;
        }
        self.published = ms;
        self.last_published_gaps = point.gaps;
        if close {
            let finished = self.window.take().unwrap();
            self.rows.push(finished.summary());
            self.completed.push(finished);
            self.base = hist;
            self.window = Some(Window::new(ms));
            if self.completed.len() == MAX_BUCKETS {
                let blocks = std::mem::take(&mut self.completed);
                let mut merged: Vec<Window> = Vec::with_capacity(blocks.len() / 2);
                let mut iter = blocks.into_iter();
                while let (Some(mut a), Some(b)) = (iter.next(), iter.next()) {
                    a.extend(&b);
                    merged.push(a);
                }
                self.completed = merged;
                self.rows = self.completed.iter().map(Window::summary).collect();
                self.width *= 2;
            }
            self.points = self.rows.clone();
        } else {
            let summary = self.window.as_ref().unwrap().summary();
            let mut points = self.rows.clone();
            points.push(summary);
            self.points = points;
        }
    }
}

/// Python-style `:g` formatting with a decimal comma and an em dash for `None`.
pub fn fmt_number(number: Option<f64>) -> String {
    let Some(value) = number else {
        return "—".to_string();
    };
    if value == 0.0 {
        return "0".to_string();
    }
    if !value.is_finite() {
        return value.to_string().replace('.', ",");
    }
    let exponent = value.abs().log10().floor() as i32;
    let mut text = if !(-4..6).contains(&exponent) {
        // Rare for the bounded counters; keep a compact exponent form.
        let raw = format!("{:e}", value);
        let (mantissa, exp) = raw.split_once('e').unwrap_or((&raw, "0"));
        let mantissa = mantissa.trim_end_matches('0').trim_end_matches('.');
        let exp: i32 = exp.parse().unwrap_or(0);
        format!("{}e{:+03}", mantissa, exp)
    } else {
        let decimals = (5 - exponent).max(0) as usize;
        let mut text = format!("{value:.decimals$}");
        if text.contains('.') {
            while text.ends_with('0') {
                text.pop();
            }
            if text.ends_with('.') {
                text.pop();
            }
        }
        text
    };
    text = text.replace('.', ",");
    text
}

/// `m:ss` session-time label.
pub fn fmt_time(seconds: f64) -> String {
    let whole = seconds.max(0.0) as u64;
    format!("{}:{:02}", whole / 60, whole % 60)
}

/// Readable rows for the diagnostics page (same labels as Python).
pub fn rows(points: &[TrendSummary]) -> Vec<(String, String, Option<&'static str>)> {
    if points.is_empty() {
        return Vec::new();
    }
    let last = points.last().unwrap();
    let gaps: u64 = points.iter().map(|p| p.gaps).sum();
    let mut result: Vec<(String, String, Option<&'static str>)> = vec![(
        "История".into(),
        format!("{} · интервалы >100 мс × {}", fmt_time(last.end_s), gaps),
        Some("brand"),
    )];
    let mut usable: Vec<&TrendSummary> = points
        .iter()
        .filter(|p| p.active_s >= 45.0 && p.fps.is_some())
        .collect();
    if let Some(last_usable) = usable.last() {
        let limit = last_usable.limit;
        usable.retain(|p| p.limit == limit);
    }
    if usable.len() >= 2 {
        let first = usable.first().unwrap();
        let end = usable.last().unwrap();
        for (label, p) in [("Первый замер", *first), ("Последний", *end)] {
            result.push((
                label.into(),
                format!(
                    "{}–{} · {} FPS · P99 {} мс",
                    fmt_time(p.start_s),
                    fmt_time(p.end_s),
                    fmt_number(p.fps),
                    fmt_number(p.p99_ms)
                ),
                None,
            ));
        }
        if first.private_mib.is_some() && end.private_mib.is_some() {
            result.push((
                "Память за период".into(),
                format!(
                    "{} → {} МиБ · дескрипторы {} → {}",
                    fmt_number(first.private_mib),
                    fmt_number(end.private_mib),
                    fmt_number(first.handles.map(|v| v as f64)),
                    fmt_number(end.handles.map(|v| v as f64))
                ),
                None,
            ));
        }
    } else {
        result.push((
            "Сравнение".into(),
            "Нужны два замера от 45 с при одном лимите".into(),
            Some("muted"),
        ));
    }
    let worst = points
        .iter()
        .max_by(|a, b| {
            a.peak_ms
                .partial_cmp(&b.peak_ms)
                .unwrap_or(std::cmp::Ordering::Equal)
        })
        .unwrap();
    if worst.peak_ms > 100.0 {
        result.push((
            "Пик интервала".into(),
            format!(
                "{} мс · {}–{} от старта",
                fmt_number(Some(worst.peak_ms)),
                fmt_time(worst.start_s),
                fmt_time(worst.end_s)
            ),
            Some("warn"),
        ));
    }
    result
}

type ReportColumn = (&'static str, fn(&TrendSummary) -> String);

/// Human-readable table for saved diagnostics reports.
pub fn report_lines(points: &[TrendSummary]) -> Vec<String> {
    let columns: [ReportColumn; 12] = [
        ("active_s", |p| fmt_number(Some(p.active_s))),
        ("limit", |p| fmt_number(Some(p.limit as f64))),
        ("fps", |p| fmt_number(p.fps)),
        ("p95_ms", |p| fmt_number(p.p95_ms)),
        ("p99_ms", |p| fmt_number(p.p99_ms)),
        ("peak_ms", |p| fmt_number(Some(p.peak_ms))),
        ("gaps", |p| fmt_number(Some(p.gaps as f64))),
        ("render_slow", |p| fmt_number(Some(p.render_slow as f64))),
        ("cpu", |p| fmt_number(p.cpu)),
        ("system_cpu", |p| fmt_number(p.system_cpu)),
        ("private_mib", |p| fmt_number(p.private_mib)),
        ("handles", |p| fmt_number(p.handles.map(|v| v as f64))),
    ];
    let mut lines = vec![
        String::new(),
        "Динамика сеанса · время от запуска в минутах и секундах".to_string(),
        "Период | Активно, с | Лимит | FPS | P95, мс | P99, мс | Пик, мс | Кадр >100 мс | Панель >100 мс | CPU Silune, % ядра | CPU ПК, % | МиБ | Дескрипторы".to_string(),
    ];
    for point in points {
        let span = format!("{}–{}", fmt_time(point.start_s), fmt_time(point.end_s));
        let mut cells = vec![span];
        for (_, format) in &columns {
            cells.push(format(point));
        }
        lines.push(cells.join(" | "));
    }
    lines.push("Память и дескрипторы приведены на конец периода. Прочерк означает отсутствие сравнимых данных.".to_string());
    lines.push("Лимит 0 означает паузу, отсутствие захвата или смену частоты. Верхняя граница шкалы P95 и P99 равна 200 мс.".to_string());
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    /// Replicates tests/test_session_trend.py::_Recording with a virtual clock.
    struct Recording {
        trend: Trend,
        intervals: Vec<u64>,
        capture_hz: u32,
        trigger_on: bool,
        slow_counts: [u64; 4],
        perf: Value,
        point: TrendPoint,
    }

    impl Recording {
        fn new() -> Self {
            let mut rec = Recording {
                trend: Trend::new(),
                intervals: vec![0; 2001],
                capture_hz: 60,
                trigger_on: true,
                slow_counts: [0; 4],
                perf: json!({"cpu": {"total": 2.0}, "memory": {"private_bytes": 251 * 1024 * 1024, "handles": 200}, "render_slow": 0, "system_cpu": 5.0}),
                point: TrendPoint {
                    ms: 0,
                    frames: 0,
                    paused: false,
                    gaps: 0,
                    stalls: 0,
                    gap_ms: 0.0,
                },
            };
            rec.observe(false);
            rec
        }

        fn observe(&mut self, final_: bool) {
            let source = TrendSource {
                intervals: &self.intervals,
                capture_hz: self.capture_hz,
                trigger_on: self.trigger_on,
                slow_counts: self.slow_counts,
                render_slow: None,
            };
            let point = self.point;
            self.trend.observe(&point, &source, &self.perf, final_);
        }

        fn step(
            &mut self,
            bins: &[(usize, u64)],
            paused: bool,
            enabled: bool,
            slow: u64,
            final_: bool,
        ) {
            self.trigger_on = enabled;
            self.point.ms += 1000;
            self.point.paused = paused;
            if let Some(render) = self.perf.get_mut("render_slow") {
                *render = json!(render.as_u64().unwrap_or(0) + slow);
            }
            if enabled && !paused {
                for (index, n) in bins {
                    self.intervals[*index] += *n;
                    self.point.frames += *n;
                    self.point.gap_ms = self.point.gap_ms.max((*index as f64 / 10.0).round());
                    if *index > 1000 {
                        self.point.gaps += *n;
                        self.slow_counts[0] += *n;
                    }
                }
            }
            self.observe(final_);
        }
    }

    #[test]
    fn minute_windows_use_nearest_rank_percentiles_and_isolated_histograms() {
        let mut record = Recording::new();
        for i in 0..60 {
            record.step(
                &[(167, 56), (200, 3), (350, 1)],
                false,
                true,
                u64::from(i == 23),
                false,
            );
        }
        for _ in 0..60 {
            record.step(&[(170, 60)], false, true, 0, false);
        }
        let points = record.trend.points.clone();
        assert!(points.len() >= 2);
        let (first, second) = (&points[0], &points[1]);
        assert_eq!(
            (first.start_s, first.end_s, second.end_s),
            (0.0, 60.0, 120.0)
        );
        assert_eq!(
            (first.active_s, first.limit, first.fps),
            (60.0, 60, Some(60.0))
        );
        assert_eq!((first.p95_ms, first.p99_ms), (Some(20.0), Some(35.0)));
        assert_eq!((second.p95_ms, second.p99_ms), (Some(17.0), Some(17.0)));
        assert_eq!((first.render_slow, second.render_slow), (1, 0));
        assert_eq!(
            (
                first.cpu,
                first.system_cpu,
                first.private_mib,
                first.handles
            ),
            (Some(2.0), Some(5.0), Some(251.0), Some(200))
        );
        assert_eq!(
            record.intervals.iter().sum::<u64>(),
            7200,
            "producer histogram intact"
        );
        record.step(&[(167, 59), (1200, 1)], false, true, 0, true);
        let last = record.trend.points.last().unwrap();
        assert_eq!((last.start_s, last.end_s, last.gaps), (120.0, 121.0, 1));
    }

    #[test]
    fn paused_and_disabled_time_is_excluded_and_rates_are_never_mixed() {
        let mut record = Recording::new();
        for i in 0..60 {
            record.step(
                &[(167, 60)],
                (10..20).contains(&i),
                !(30..40).contains(&i),
                0,
                false,
            );
        }
        let first = &record.trend.points[0];
        assert!(
            first.active_s >= 38.0 && first.active_s <= 40.0,
            "active_s={}",
            first.active_s
        );
        assert_eq!(first.fps, Some(60.0));
        for _ in 0..60 {
            record.step(&[(167, 60)], true, true, 0, false);
        }
        let idle = &record.trend.points[1];
        assert_eq!(
            (idle.active_s, idle.fps, idle.p95_ms, idle.p99_ms),
            (0.0, None, None, None)
        );
        for i in 0..60 {
            if i == 30 {
                record.capture_hz = 30;
            }
            let bins: &[(usize, u64)] = if i >= 30 { &[(333, 30)] } else { &[(167, 60)] };
            record.step(bins, false, true, 0, false);
        }
        let mixed = &record.trend.points[2];
        assert_eq!((mixed.limit, mixed.fps), (0, None));
        for _ in 0..60 {
            record.step(&[(333, 30)], false, true, 0, false);
        }
        let pure = &record.trend.points[3];
        assert_eq!((pure.limit, pure.fps), (30, Some(30.0)));
    }

    #[test]
    fn long_session_rollups_conserve_counts_and_stay_bounded() {
        let mut record = Recording::new();
        let duration: u64 = 4 * 3600 + 17;
        let mut largest = 0usize;
        for second in 1..=duration {
            let index = if (second - 1) % 240 < 60 { 220 } else { 167 };
            let bins: Vec<(usize, u64)> = if second % 67 == 0 {
                vec![(index, 59), (1200, 1)]
            } else {
                vec![(index, 60)]
            };
            record.step(
                &bins,
                false,
                true,
                u64::from(second % 97 == 0),
                second == duration,
            );
            if second % 60 == 0 {
                largest = largest.max(record.trend.points.len());
            }
        }
        let points = record.trend.points.clone();
        assert!(
            largest.max(points.len()) <= 65,
            "bounded over four simulated hours: {}",
            points.len()
        );
        assert_eq!(
            (points[0].start_s, points.last().unwrap().end_s),
            (0.0, duration as f64)
        );
        assert!(
            points.windows(2).all(|w| w[0].end_s == w[1].start_s),
            "no holes or overlaps"
        );
        assert_eq!(
            points.iter().map(|p| p.active_s).sum::<f64>(),
            duration as f64
        );
        assert_eq!(points.iter().map(|p| p.gaps).sum::<u64>(), duration / 67);
        assert_eq!(
            points.iter().map(|p| p.render_slow).sum::<u64>(),
            duration / 97
        );
        assert_eq!(
            (points[0].p95_ms, points[0].p99_ms),
            (Some(22.0), Some(22.0))
        );
        assert!(points.iter().all(|p| p.fps == Some(60.0)));
        let encoded = serde_json::to_string(&points).unwrap();
        assert!(
            encoded.len() < 36 * 1024,
            "trend leaves room for 90 full samples in a 64 KiB journal: {} bytes",
            encoded.len()
        );
    }

    fn valid_point() -> Value {
        let summary = TrendSummary {
            start_s: 0.0,
            end_s: 60.0,
            active_s: 60.0,
            limit: 60,
            fps: Some(60.0),
            p95_ms: Some(20.0),
            p99_ms: Some(35.0),
            peak_ms: 35.0,
            cpu: Some(2.0),
            system_cpu: Some(5.0),
            private_mib: Some(251.0),
            handles: Some(200),
            gaps: 1,
            stalls: 0,
            render_slow: 1,
            capture: 1,
            detector: 0,
            before_capture: 0,
            between_ticks: 0,
        };
        serde_json::to_value(summary).unwrap()
    }

    #[test]
    fn valid_accepts_the_canonical_shape_and_rejects_tampering() {
        let point = valid_point();
        assert!(valid(&json!([point])), "canonical point is valid");
        let mut two = point.clone();
        two["start_s"] = json!(60.0);
        two["end_s"] = json!(120.0);
        assert!(valid(&json!([point, two])), "contiguous windows are valid");
        assert!(!valid(&json!([])));
        assert!(!valid(&json!({"not": "a list"})));
        let mut bad = point.clone();
        bad["fps"] = json!("unsafe");
        assert!(!valid(&json!([bad])), "string fps");
        let mut bad = point.clone();
        bad["unknown"] = json!(18);
        assert!(!valid(&json!([bad])), "unknown field");
        let mut bad = point.clone();
        bad.as_object_mut().unwrap().remove("gaps");
        assert!(!valid(&json!([bad])), "missing field");
        let mut bad = point.clone();
        bad["cpu"] = json!(-1.0);
        assert!(!valid(&json!([bad])), "negative counter");
        let mut bad = point.clone();
        bad["handles"] = json!(9007199254740992u64);
        assert!(!valid(&json!([bad])), "value at 2^53");
        let mut bad = point.clone();
        bad["gaps"] = json!(true);
        assert!(!valid(&json!([bad])), "bool is not a number");
        let mut bad = point.clone();
        bad["cpu"] = Value::Null;
        assert!(valid(&json!([bad])), "nullable fields may be null");
        let mut bad = point.clone();
        bad["gaps"] = Value::Null;
        assert!(!valid(&json!([bad])), "gaps may not be null");
        assert!(!valid(&json!(vec![point.clone(); 66])), "too many points");
        assert!(
            !valid(&json!([point.clone(), point.clone()])),
            "overlapping windows"
        );
        let mut backwards = point.clone();
        backwards["start_s"] = json!(-1.0);
        assert!(!valid(&json!([backwards])), "negative start");
        let mut overlap = point.clone();
        overlap["start_s"] = json!(59.0);
        overlap["end_s"] = json!(120.0);
        assert!(
            !valid(&json!([point, overlap])),
            "start before previous end"
        );
        let mut active = point.clone();
        active["active_s"] = json!(60.5);
        assert!(!valid(&json!([active])), "active exceeds span");
    }

    #[allow(clippy::too_many_arguments)]
    fn summary(
        start_s: f64,
        end_s: f64,
        active_s: f64,
        limit: u32,
        fps: Option<f64>,
        private_mib: Option<f64>,
        peak: f64,
        gaps: u64,
    ) -> TrendSummary {
        TrendSummary {
            start_s,
            end_s,
            active_s,
            limit,
            fps,
            p95_ms: Some(20.0),
            p99_ms: Some(25.0),
            peak_ms: peak,
            cpu: Some(3.0),
            system_cpu: Some(30.0),
            private_mib,
            handles: Some(120),
            gaps,
            stalls: 0,
            render_slow: 0,
            capture: 0,
            detector: 0,
            before_capture: 0,
            between_ticks: 0,
        }
    }

    #[test]
    fn rows_compare_only_usable_windows_with_the_same_limit() {
        assert!(rows(&[]).is_empty());
        let points = vec![
            summary(0.0, 60.0, 60.0, 60, Some(60.0), Some(200.0), 40.0, 0),
            summary(60.0, 120.0, 50.0, 60, Some(59.5), Some(210.0), 120.0, 2),
        ];
        let rendered = rows(&points);
        let joined = rendered
            .iter()
            .map(|(a, b, _)| format!("{a}: {b}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            joined.contains("История: 2:00 · интервалы >100 мс × 2"),
            "{joined}"
        );
        assert!(
            joined.contains("Первый замер: 0:00–1:00 · 60 FPS · P99 25 мс"),
            "{joined}"
        );
        assert!(
            joined.contains("Последний: 1:00–2:00 · 59,5 FPS · P99 25 мс"),
            "{joined}"
        );
        assert!(
            joined.contains("Память за период: 200 → 210 МиБ · дескрипторы 120 → 120"),
            "{joined}"
        );
        assert!(
            joined.contains("Пик интервала: 120 мс · 1:00–2:00 от старта"),
            "{joined}"
        );
    }

    #[test]
    fn rows_explain_when_no_comparison_is_possible() {
        let points = vec![summary(0.0, 30.0, 30.0, 60, Some(60.0), None, 20.0, 0)];
        let rendered = rows(&points);
        assert_eq!(rendered[1].1, "Нужны два замера от 45 с при одном лимите");
        assert_eq!(rendered[1].2, Some("muted"));
        assert_eq!(rendered.len(), 2, "no peak row below the threshold");
        let mixed = vec![
            summary(0.0, 60.0, 60.0, 60, Some(60.0), None, 10.0, 0),
            summary(60.0, 120.0, 60.0, 30, Some(30.0), None, 10.0, 0),
            summary(120.0, 180.0, 60.0, 30, Some(30.0), None, 10.0, 0),
        ];
        let joined = rows(&mixed)
            .iter()
            .map(|(a, b, _)| format!("{a}: {b}"))
            .collect::<Vec<_>>()
            .join("\n");
        assert!(
            joined.contains("Первый замер: 1:00–2:00 · 30 FPS"),
            "mixed limits are dropped: {joined}"
        );
        assert!(
            joined.contains("Последний: 2:00–3:00 · 30 FPS"),
            "the last usable cap wins: {joined}"
        );
        assert!(
            !joined.contains("0:00–1:00 · 60 FPS"),
            "a different cap is never compared: {joined}"
        );
    }

    #[test]
    fn report_lines_include_the_readable_table() {
        let points = vec![summary(
            0.0,
            60.0,
            60.0,
            60,
            Some(60.0),
            Some(200.0),
            40.0,
            1,
        )];
        let lines = report_lines(&points);
        assert_eq!(lines[0], "");
        assert_eq!(
            lines[1],
            "Динамика сеанса · время от запуска в минутах и секундах"
        );
        assert!(lines[2].starts_with("Период | Активно, с | Лимит | FPS"));
        assert_eq!(
            lines[3],
            "0:00–1:00 | 60 | 60 | 60 | 20 | 25 | 40 | 1 | 0 | 3 | 30 | 200 | 120"
        );
        assert!(lines.last().unwrap().starts_with("Лимит 0 означает"));
    }

    #[test]
    fn number_and_time_formatting_match_python() {
        assert_eq!(fmt_number(None), "—");
        assert_eq!(fmt_number(Some(60.0)), "60");
        assert_eq!(fmt_number(Some(59.5)), "59,5");
        assert_eq!(fmt_number(Some(201.0)), "201");
        assert_eq!(fmt_number(Some(0.0)), "0");
        assert_eq!(fmt_number(Some(16.67)), "16,67");
        assert_eq!(fmt_time(0.0), "0:00");
        assert_eq!(fmt_time(125.0), "2:05");
        assert_eq!(fmt_time(14417.0), "240:17");
    }
}
