//! Only validated Lab summaries cross the export boundary. Coordinates, user
//! paths, hardware identifiers and free-form text never enter the document.
use super::{validate, End, Report, INVALID};
use serde::Deserialize;
use serde_json::{json, Value};
use std::io::Write;
use std::path::{Component, Path, Prefix};

const FAILED: &str = "Не удалось выгрузить файл. Проверь разрешения и повтори.";

impl Report {
    fn samples(&self) -> u32 {
        self.bins[..6].iter().sum()
    }
    fn grade(&self) -> &'static str {
        match &self.conditions {
            None => "legacy",
            Some(_) if self.samples() == 0 => "no_intervals",
            Some(c) if c.ended != End::Timeout => "interrupted",
            Some(c)
                if self.samples() < 100
                    || c.active_ms * 4 < c.target
                    || self.tied * 10 > self.moves =>
            {
                "limited"
            }
            _ => "complete",
        }
    }
    fn comparable(&self, other: &Self) -> bool {
        let (Some(a), Some(b)) = (&self.conditions, &other.conditions) else {
            return false;
        };
        self.grade() == "complete"
            && other.grade() == "complete"
            && a.target == b.target
            && a.screen == b.screen
            && a.scale == b.scale
            && a.viewport == b.viewport
            && a.zoom == b.zoom
            && a.full == b.full
            && self.moves.min(other.moves) * 2 >= self.moves.max(other.moves)
    }
    fn summary(&self, paired: Option<bool>, setup: bool) -> Value {
        let c = self.conditions.as_ref();
        let mut row = json!({
            "duration_ms":self.duration,"moves":self.moves,"active_events_per_second":self.hz,
            "same_or_earlier_timestamp":self.tied,"gaps_over_50_ms":self.gaps,
            "valid_intervals":self.samples(),"sample_quality":self.grade(),"comparable":paired,
            "active_ms":c.map(|v|v.active_ms),"target_ms":c.map(|v|v.target),"ended":c.map(|v|&v.ended)
        });
        for (i, key) in ["p50_ms", "p95_ms", "p99_ms", "p999_ms"].iter().enumerate() {
            row[*key] = json!(self.intervals[i]);
        }
        for (i, key) in ["to_1", "to_2", "to_4", "to_8", "to_16", "to_50", "over_50"]
            .iter()
            .enumerate()
        {
            row[format!("bin_{key}_ms")] = json!(self.bins[i]);
        }
        for (i, key) in ["primary", "middle", "secondary", "x1", "x2"]
            .iter()
            .enumerate()
        {
            for (j, what) in ["presses", "rapid_250_ms", "held_ms", "max_hold_ms"]
                .iter()
                .enumerate()
            {
                row[format!("{key}_{what}")] = json!(self.buttons[i][j]);
            }
            row[format!("{key}_pairs_40_ms")] = json!(c.map(|v| v.repeats[i]));
        }
        for (i, key) in ["up", "down", "left", "right"].iter().enumerate() {
            row[format!("wheel_{key}")] = json!(self.wheel[i]);
        }
        if setup {
            row["started_unix_ms"] = json!(self.created);
            row["mouse_slot"] = json!(c.map(|v| v.slot));
            row["display_width_px"] = json!(c.map(|v| v.screen[0]));
            row["display_height_px"] = json!(c.map(|v| v.screen[1]));
            row["scale_pct"] = json!(c.map(|v| v.scale));
            // Preserve the v1 column names. A logical pixel is 1/96 inch.
            row["viewport_width_css"] = json!(c.map(|v| v.viewport[0]));
            row["viewport_height_css"] = json!(c.map(|v| v.viewport[1]));
            row["editor_zoom_pct"] = json!(c.map(|v| v.zoom));
            row["fullscreen"] = json!(c.map(|v| v.full));
        }
        row
    }
}
fn csv(rows: &[Value]) -> Result<Vec<u8>, String> {
    let order = rows[0]
        .as_object()
        .ok_or(INVALID)?
        .keys()
        .cloned()
        .collect::<Vec<_>>();
    let mut output = order.join(",");
    output.push_str("\r\n");
    for row in rows {
        for (i, key) in order.iter().enumerate() {
            if i > 0 {
                output.push(',');
            }
            let v = &row[key];
            if let Some(word) = v.as_str() {
                if !word.bytes().all(|c| c.is_ascii_lowercase() || c == b'_') {
                    return Err(INVALID.into());
                }
                output.push_str(word);
            } else if v.is_boolean() || v.is_number() {
                output.push_str(&v.to_string());
            }
        }
        output.push_str("\r\n");
    }
    Ok(output.into_bytes())
}

pub(in crate::silune) fn write(dir: &Path, data: &Value) -> Result<Value, String> {
    let reports = Vec::<Report>::deserialize(&data["reports"]).map_err(|_| INVALID)?;
    if !(1..=2).contains(&reports.len()) {
        return Err(INVALID.into());
    }
    validate(&reports)?;
    let paired = reports.get(1).map(|other| reports[0].comparable(other));
    let setup = data["includeSetup"] == true;
    let rows = reports
        .iter()
        .map(|r| r.summary(paired, setup))
        .collect::<Vec<_>>();
    let ext = data["format"].as_str().ok_or(INVALID)?;
    let bytes = match ext {
        "csv" => csv(&rows)?,
        "json" => serde_json::to_vec_pretty(
            &json!({"schema":"silune.lab/1","source":"win32-window-events","rows":rows}),
        )
        .map_err(|_| INVALID)?,
        "png" | "pdf" => {
            silune_desktop::lab_chart(&rows, data["lang"].as_str().unwrap_or("en"), ext == "pdf")
                .map_err(|_| FAILED)?
        }
        _ => return Err(INVALID.into()),
    };
    let folder = data["directory"].as_str().unwrap_or("").trim();
    let dest = if folder.is_empty() {
        dir.to_path_buf()
    } else {
        let path = Path::new(folder);
        if !path.is_absolute()
            || !matches!(path.components().next(),Some(Component::Prefix(p)) if matches!(p.kind(),Prefix::Disk(_)))
            || !path.is_dir()
        {
            return Err(FAILED.into());
        }
        path.to_owned()
    };
    std::fs::create_dir_all(&dest).map_err(|_| FAILED)?;
    let mut tmp = tempfile::Builder::new()
        .prefix(".silune-lab-")
        .tempfile_in(&dest)
        .map_err(|_| FAILED)?;
    tmp.write_all(&bytes)
        .and_then(|_| tmp.as_file().sync_all())
        .map_err(|_| FAILED)?;
    let file = dest.join(format!(
        "Silune-Lab-{}-{:08x}.{ext}",
        chrono::Utc::now().format("%Y%m%d-%H%M%S"),
        rand::random::<u32>()
    ));
    tmp.persist_noclobber(&file).map_err(|_| FAILED)?;
    Ok(json!({"path":file,"comparable":paired}))
}
