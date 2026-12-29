//! Device-independent Lab history. Only bounded summaries, normalized
//! coordinates, numeric setup data and a known stop reason are accepted.
//! Device paths, labels and screen coordinates never belong in the file.
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use std::io::Read;
use std::path::Path;
use windows::Win32::Foundation::RECT;
mod export;
pub(super) use export::write as export_report;

const FILE: &str = "lab-reports.json";
const MAX_BYTES: usize = 100_000;
const MAX_REPORTS: usize = 12;
const COUNT: u32 = 1_000_000;
const MAX_MS: u32 = 60_000;
const INVALID: &str = "Проверьте данные Silune Lab.";

// Only an enumerated display is a valid destination. Coordinates and arbitrary
// window sizes are never accepted from the document.
pub(super) fn display_target(
    request: &Value,
    monitors: &[crate::screen::DisplayRecord],
) -> Option<RECT> {
    let index = usize::try_from(request["index"].as_u64()?)
        .ok()?
        .checked_sub(1)?;
    let m = monitors.get(index)?;
    if m.width() <= 0
        || m.height() <= 0
        || request["width"].as_i64()? != i64::from(m.width())
        || request["height"].as_i64()? != i64::from(m.height())
    {
        return None;
    }
    Some(RECT {
        left: m.left,
        top: m.top,
        right: m.right,
        bottom: m.bottom,
    })
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Conditions {
    slot: u8,
    target: u32,
    screen: [u32; 2],
    viewport: [u32; 2],
    scale: u16,
    zoom: u16,
    full: bool,
    ended: End,
    active_ms: u32,
    repeats: [u32; 5],
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(rename_all = "lowercase")]
enum End {
    Timeout,
    Stopped,
    Focus,
    Switch,
    Changed,
}

#[derive(Deserialize, Serialize, PartialEq)]
#[serde(deny_unknown_fields)]
struct Report {
    created: u64,
    duration: u32,
    moves: u32,
    tied: u32,
    gaps: u32,
    #[serde(deserialize_with = "Option::deserialize")]
    hz: Option<f64>,
    intervals: [Option<f64>; 4],
    bins: [u32; 7],
    buttons: [[u32; 4]; 5],
    wheel: [u32; 4],
    trace: Vec<[u32; 3]>,
    // Absent on 6.x reports. Reject explicit nulls and unknown fields.
    #[serde(
        default,
        skip_serializing_if = "Option::is_none",
        deserialize_with = "conditions"
    )]
    conditions: Option<Conditions>,
}

fn conditions<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<Conditions>, D::Error> {
    Conditions::deserialize(d).map(Some)
}

impl Report {
    fn valid(&self) -> bool {
        self.created <= 8_640_000_000_000_000
            && (1..=MAX_MS).contains(&self.duration)
            && self.moves <= COUNT
            && self.tied <= COUNT
            && self.gaps == self.bins[6]
            && self.hz.is_none_or(|v| v > 0. && v <= COUNT as f64)
            && self.intervals.iter().flatten().all(|&v| v > 0. && v <= 50.)
            && self.bins.iter().chain(&self.wheel).all(|&n| n <= COUNT)
            && self.buttons.iter().all(|&[n, rapid, hold, longest]| {
                n <= COUNT && rapid <= COUNT && hold <= MAX_MS && longest <= MAX_MS
            })
            && self.trace.len() <= 240
            && self
                .trace
                .iter()
                .all(|&[t, x, y]| t <= self.duration && x <= 1000 && y <= 1000)
            && self.trace.windows(2).all(|p| p[0][0] <= p[1][0])
            && self.conditions.as_ref().is_none_or(|c| {
                (1..=8).contains(&c.slot)
                    && matches!(c.target, 10000 | 15000 | 30000 | 60000)
                    && c.target >= self.duration
                    && (c.ended != End::Timeout || c.target == self.duration)
                    && c.active_ms <= self.duration
                    && (1..=1000).contains(&c.scale)
                    && (1..=1000).contains(&c.zoom)
                    && c.screen
                        .iter()
                        .chain(&c.viewport)
                        .all(|n| (1..=100_000).contains(n))
                    && c.repeats.iter().zip(self.buttons).all(|(&n, b)| n <= b[1])
            })
    }
}

fn validate(reports: &[Report]) -> Result<(), String> {
    if reports.len() > MAX_REPORTS
        || reports.iter().enumerate().any(|(i, report)| {
            !report.valid() || reports[..i].iter().any(|old| old.created == report.created)
        })
    {
        return Err(INVALID.into());
    }
    Ok(())
}

pub(super) fn load(dir: &Path) -> Result<Value, String> {
    let file = match std::fs::File::open(dir.join(FILE)) {
        Ok(file) => file,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(json!([])),
        Err(_) => return Err("Не удалось открыть историю Silune Lab.".into()),
    };
    let mut bytes = Vec::new();
    file.take(MAX_BYTES as u64 + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| "Не удалось прочитать историю Silune Lab.")?;
    if bytes.len() > MAX_BYTES {
        return Err(INVALID.into());
    }
    let reports: Vec<Report> = serde_json::from_slice(&bytes).map_err(|_| INVALID)?;
    validate(&reports)?;
    Ok(json!(reports))
}

pub(super) fn save(dir: &Path, values: &Value, expected: Option<&Value>) -> Result<Value, String> {
    let reports = Vec::<Report>::deserialize(values).map_err(|_| INVALID)?;
    validate(&reports)?;
    let bytes = serde_json::to_vec(&reports).map_err(|_| INVALID)?;
    if bytes.len() > MAX_BYTES {
        return Err(INVALID.into());
    }
    // Older reports may use either 1.0 or 1 for the same measurement.
    let expected = Vec::<Report>::deserialize(expected.ok_or(INVALID)?).map_err(|_| INVALID)?;
    validate(&expected)?;
    let _lock = crate::config::ProfileLock::acquire(&dir.join(FILE))
        .map_err(|_| "История Silune Lab занята.")?;
    if Vec::<Report>::deserialize(&load(dir)?).map_err(|_| INVALID)? != expected {
        return Err("История Silune Lab изменилась. Обновите список.".into());
    }
    crate::config::replace_file(&dir.join(FILE), &bytes)
        .map_err(|_| "Не удалось сохранить историю Silune Lab.")?;
    Ok(json!({"saved":reports.len()}))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn monitor_selection_uses_current_bounds_and_rejects_stale_geometry() {
        let monitors = [crate::screen::DisplayRecord {
            left: -1920,
            top: 20,
            right: 0,
            bottom: 1100,
            flags: 0,
            name: String::new(),
        }];
        let mut req = json!({"index":1,"width":1920,"height":1080});
        let rect = display_target(&req, &monitors).unwrap();
        assert_eq!(
            (rect.left, rect.top, rect.right, rect.bottom),
            (-1920, 20, 0, 1100)
        );
        for value in [json!(-1), json!(0), json!(2), json!(1.5)] {
            req["index"] = value;
            assert!(display_target(&req, &monitors).is_none());
        }
        req["index"] = json!(1);
        req["width"] = json!(1080);
        assert!(display_target(&req, &monitors).is_none());
    }
    fn report() -> Value {
        json!({
            "created": 1500, "duration": 1000, "moves": 2, "tied": 0, "gaps": 0, "hz": 1000.0,
            "intervals": [1.0,1.0,1.0,1.0], "bins": [1,0,0,0,0,0,0],
            "buttons": vec![[0,0,0,0]; 5], "wheel": [0,0,0,0], "trace":[[5,0,0],[6,1000,920]]
        })
    }

    #[test]
    fn export_files_are_independent_private_and_readable() {
        let temp = tempfile::tempdir().unwrap();
        let dir = temp.path();
        let mut other = report();
        other["created"] = json!(2000);
        let mut q = json!({"reports":[report(),other],"lang":"ru"});
        let read = |data: &Value| {
            let result = export_report(dir, data).unwrap();
            let file = Path::new(result["path"].as_str().unwrap());
            assert_eq!(file.parent(), Some(dir));
            std::fs::read(file).unwrap()
        };
        q["format"] = json!("json");
        let data = read(&q);
        let parsed: Value = serde_json::from_slice(&data).unwrap();
        assert_eq!(parsed["schema"], "silune.lab/1");
        assert_eq!(parsed["rows"][0]["valid_intervals"], 1);
        assert_eq!(parsed["rows"][1]["comparable"], false);
        let text = String::from_utf8(data).unwrap();
        for field in [
            "trace",
            "created",
            "started_unix_ms",
            "display_width_px",
            "mouse_slot",
            "path",
        ] {
            assert!(!text.contains(field), "{field}");
        }
        q["format"] = json!("csv");
        q["includeSetup"] = json!(true);
        let csv = String::from_utf8(read(&q)).unwrap();
        assert!(csv.contains("started_unix_ms"));
        assert_eq!(csv.lines().count(), 3);
        assert!(csv
            .lines()
            .all(|l| l.split(',').count() == csv.lines().next().unwrap().split(',').count()));
        q["format"] = json!("png");
        let png = read(&q);
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert_eq!(&png[16..20], &1440u32.to_be_bytes());
        assert!(png.len() > 10000);
        q["format"] = json!("pdf");
        let pdf = read(&q);
        assert!(pdf.starts_with(b"%PDF-1.4") && pdf.ends_with(b"%%EOF\n"));
        let off = pdf.windows(10).rposition(|w| w == b"startxref\n").unwrap() + 10;
        let index = std::str::from_utf8(&pdf[off..])
            .unwrap()
            .lines()
            .next()
            .unwrap()
            .parse::<usize>()
            .unwrap();
        assert_eq!(&pdf[index..index + 4], b"xref");
        for bad in ["svg", "../json", "txt"] {
            q["format"] = json!(bad);
            assert!(export_report(dir, &q).is_err());
        }
        q["format"] = json!("json");
        q["reports"][0]["id"] = json!("unexpected");
        assert!(export_report(dir, &q).is_err());
        assert_eq!(std::fs::read_dir(dir).unwrap().count(), 4);
    }

    #[test]
    fn bounded_numeric_history_round_trips_and_rejects_bad_writes() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        assert_eq!(load(dir).unwrap(), json!([]));
        let good = json!([report()]);
        assert_eq!(save(dir, &good, Some(&json!([]))).unwrap()["saved"], 1);
        assert_eq!(load(dir).unwrap(), good);
        for (key, bad) in [
            ("duration", json!(60001)),
            ("moves", json!(-1)),
            ("intervals", json!([1000, null, null, null])),
            ("trace", json!([[1, 2000, 0]])),
            ("trace", json!([[50, 0, 0], [1, 0, 0]])),
            ("trace", json!(vec![[1, 0, 0]; 241])),
            ("path", json!("sensitive")),
            ("bins", json!([])),
        ] {
            let mut item = report();
            item[key] = bad;
            assert!(save(dir, &json!([item]), Some(&good)).is_err());
        }
        assert!(save(dir, &json!([report(), report()]), Some(&good)).is_err());
        assert_eq!(load(dir).unwrap(), good);
        assert_eq!(save(dir, &json!([]), Some(&good)).unwrap()["saved"], 0);
    }

    #[test]
    fn new_conditions_round_trip_with_old_reports_and_stale_writes_are_refused() {
        let tmp = tempfile::tempdir().unwrap();
        let dir = tmp.path();
        let mut item = report();
        item["created"] = json!(2000);
        item["conditions"] = json!({
            "slot":2, "target":15000, "screen":[1920,1080], "viewport":[750,650],
            "scale":125, "zoom":67, "full":false, "ended":"stopped", "activeMs":1,
            "repeats":[0,0,0,0,0]
        });
        let good = json!([item, report()]);
        save(dir, &good, Some(&json!([]))).unwrap();
        assert_eq!(load(dir).unwrap(), good);
        assert!(save(dir, &json!([]), None).is_err());
        assert!(save(dir, &json!([]), Some(&json!([]))).is_err());
        for (key, bad) in [
            ("slot", json!(9)),
            ("screen", json!([0, 1080])),
            ("scale", json!(0)),
            ("ended", json!("timeout")),
            ("ended", json!("bad")),
            ("activeMs", json!(1001)),
            ("repeats", json!([1, 0, 0, 0, 0])),
            ("serial", json!("private")),
        ] {
            let mut invalid = item.clone();
            invalid["conditions"][key] = bad;
            assert!(save(dir, &json!([invalid]), Some(&good)).is_err());
        }
        assert_eq!(load(dir).unwrap(), good);
    }

    #[test]
    fn malformed_or_oversized_storage_is_not_reported_as_empty() {
        let tmp = tempfile::tempdir().unwrap();
        let path = tmp.path().join(FILE);
        for bytes in [b"[".to_vec(), vec![b' '; MAX_BYTES + 1]] {
            std::fs::write(&path, &bytes).unwrap();
            assert!(load(tmp.path()).is_err());
            assert!(save(tmp.path(), &json!([]), Some(&json!([]))).is_err());
            assert_eq!(std::fs::read(&path).unwrap(), bytes);
        }
    }
}
