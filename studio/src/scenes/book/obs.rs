//! Import an exported OBS collection or basic.ini as inert data. No service,
//! credentials, device IDs, shortcuts, scripts or plugin code are transferred.
use super::*;
use crate::video::Video;
use serde_json::Value;
use std::io::Read;

pub(crate) enum Import {
    Collection(Book),
    Profile(Video),
}
#[derive(Default, Serialize)]
pub(crate) struct Report {
    pub scenes: usize,
    pub layers: usize,
    pub sources: usize,
    pub reconnect: usize,
    pub skipped: usize,
    pub estimated: usize,
    pub filters: usize,
    pub files: BTreeSet<PathBuf>,
    pub reasons: BTreeSet<&'static str>,
    pub video: Option<Video>,
}

pub(crate) fn prepare(path: &Path, book: &Book, video: Video) -> Result<(Import, Report)> {
    let ext = local_file(path)?;
    let limit = match ext.as_str() {
        "json" => 2 * 1024 * 1024,
        "ini"
            if path
                .file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.eq_ignore_ascii_case("basic.ini")) =>
        {
            256 * 1024
        }
        _ => bail!("Choose an OBS collection JSON or basic.ini"),
    };
    let mut bytes = Vec::new();
    crate::library::scene_file(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    ensure!(bytes.len() as u64 <= limit, "OBS export is too large");
    let raw = std::str::from_utf8(&bytes)
        .context("Expected UTF-8")?
        .trim_start_matches('\u{feff}');
    if ext == "ini" {
        let (video, rounded) = profile(raw, video)?;
        return Ok((
            Import::Profile(video),
            Report {
                video: Some(video),
                estimated: usize::from(rounded),
                ..Report::default()
            },
        ));
    }
    let doc: Value = serde_json::from_str(raw).map_err(|_| anyhow::anyhow!("Invalid OBS JSON"))?;
    let (b, r) = collection(&doc, book, video)?;
    Ok((Import::Collection(b), r))
}

fn profile(data: &str, mut video: Video) -> Result<(Video, bool)> {
    let mut section = "";
    let mut values = BTreeMap::new();
    let mut seen = false;
    for raw in data.lines() {
        let line = raw.trim();
        if line.starts_with([';', '#']) {
            continue;
        }
        if line.starts_with('[') && line.ends_with(']') {
            section = line[1..line.len() - 1].trim();
            continue;
        }
        let Some((key, value)) = line.split_once('=') else {
            continue;
        };
        let key = key.trim();
        if matches!(
            (section, key),
            (
                "Video",
                "OutputCX"
                    | "OutputCY"
                    | "BaseCX"
                    | "BaseCY"
                    | "FPSType"
                    | "FPSCommon"
                    | "FPSInt"
                    | "FPSNum"
                    | "FPSDen"
            ) | ("SimpleOutput", "VBitrate")
                | ("Output", "Mode")
        ) {
            seen |= section == "Video" && key != "FPSType";
            values.insert(key, value.trim());
        }
    }
    ensure!(seen, "No video settings in OBS profile");
    let integer = |k: &str, d: u32| -> Result<u32> {
        Ok(values
            .get(k)
            .map(|v| v.parse::<u32>())
            .transpose()
            .context("Invalid OBS video setting")?
            .unwrap_or(d))
    };
    let pair = if values.contains_key("OutputCX") || values.contains_key("OutputCY") {
        ("OutputCX", "OutputCY")
    } else {
        ("BaseCX", "BaseCY")
    };
    ensure!(
        values.contains_key(pair.0) == values.contains_key(pair.1),
        "Incomplete OBS resolution"
    );
    video.width = integer(pair.0, video.width)?;
    video.height = integer(pair.1, video.height)?;
    let fps = match integer("FPSType", 0)? {
        0 => values
            .get("FPSCommon")
            .map(|v| v.parse::<f64>())
            .transpose()
            .context("Invalid OBS frame rate")?
            .unwrap_or(f64::from(video.fps)),
        1 => f64::from(integer("FPSInt", video.fps)?),
        2 => f64::from(integer("FPSNum", 0)?) / f64::from(integer("FPSDen", 0)?),
        _ => bail!("Unknown OBS FPS mode"),
    };
    ensure!((1.0..=240.0).contains(&fps), "Invalid OBS frame rate");
    video.fps = fps.round() as u32;
    if !values
        .get("Mode")
        .is_some_and(|m| m.eq_ignore_ascii_case("Advanced"))
    {
        video.kbps = integer("VBitrate", video.kbps)?;
    }
    Ok((video.validate()?, fps.fract() != 0.0))
}

fn list(v: &Value) -> &[Value] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn string(v: &Value) -> &str {
    v.as_str().unwrap_or_default()
}
fn label(v: &Value, fallback: &str) -> String {
    let text = string(v).trim();
    if text.contains("://") || text.contains('?') || name(text).is_err() {
        fallback.to_owned()
    } else {
        text.to_owned()
    }
}
fn rgb(v: &Value) -> (u32, u8) {
    let [r, g, b, a] = (v.as_i64().unwrap_or(0xffffffff) as u32).to_le_bytes();
    (
        u32::from_be_bytes([0, r, g, b]),
        ((u32::from(a) * 100 + 127) / 255) as u8,
    )
}
fn source(id: &str, s: &Value) -> std::result::Result<(Media, u8), &'static str> {
    let mut opacity = 100;
    let media = match id {
        "game_capture" | "monitor_capture" | "window_capture" | "display_capture" => Media::Input,
        "browser_source" => Media::Browser,
        "color_source" | "color_source_v2" | "color_source_v3" => {
            let (rgb, a) = rgb(&s["color"]);
            opacity = a;
            Media::Color { rgb }
        }
        "text_gdiplus" | "text_gdiplus_v2" | "text_gdiplus_v3" | "text_ft2_source"
        | "text_ft2_source_v2" => {
            if s["read_from_file"] == true || s["from_file"] == true {
                return Err("file");
            }
            let ft = id.starts_with("text_ft");
            let (rgb, a) = rgb(&s[if ft { "color1" } else { "color" }]);
            opacity = if ft {
                a
            } else {
                s["opacity"].as_u64().unwrap_or(100).min(100) as u8
            };
            Media::Text {
                text: string(&s["text"]).to_owned(),
                rgb,
                size: s["font"]["size"].as_u64().unwrap_or(48).clamp(10, 320) as u16,
            }
        }
        "image_source" => Media::Image {
            path: string(&s["file"]).into(),
        },
        "ffmpeg_source" if s["is_local_file"] != false => Media::Video {
            path: string(&s["local_file"]).into(),
            repeat: s["looping"] == true,
        },
        "slideshow" | "slideshow_v2" => {
            let files = list(&s["files"]);
            if files.len() > 64 {
                return Err("file");
            }
            Media::Slideshow {
                paths: files
                    .iter()
                    .map(|f| PathBuf::from(string(&f["value"])))
                    .collect(),
                seconds: (s["slide_time"].as_u64().unwrap_or(8000) / 1000).clamp(1, 3600) as u32,
            }
        }
        "dshow_input" | "av_capture_input" | "v4l2_input" => return Err("device"),
        "wasapi_input_capture" | "wasapi_output_capture" | "wasapi_process_output_capture" => {
            return Err("audio")
        }
        "ffmpeg_source" | "vlc_source" => return Err("file"),
        _ => return Err("other"),
    };
    media.check().map_err(|_| "file")?;
    Ok((media, opacity))
}

#[derive(Clone, Copy)]
struct Ref {
    item: Item,
    opacity: u8,
    size: Option<(f64, f64)>,
}
fn size(s: &Value, x: &str, y: &str) -> Option<(f64, f64)> {
    let (a, b) = (s[x].as_f64()?, s[y].as_f64()?);
    ((1.0..=32768.).contains(&a) && (1.0..=32768.).contains(&b)).then_some((a, b))
}
fn pose(v: &Value, r: Ref, (cw, ch): (f64, f64)) -> Result<(Pose, bool)> {
    let (w, h) = r.size.unwrap_or((cw, ch));
    let num = |key: &str| v[key].as_f64().unwrap_or_default();
    let (left, right, top, bottom) = (
        num("crop_left"),
        num("crop_right"),
        num("crop_top"),
        num("crop_bottom"),
    );
    let sx = v["scale"]["x"].as_f64().unwrap_or(1.);
    let sy = v["scale"]["y"].as_f64().unwrap_or(1.);
    let ty = v["bounds_type"].as_u64().unwrap_or(0);
    let (width, height) = if ty > 0 {
        size(&v["bounds"], "x", "y").context("Invalid bounds")?
    } else {
        ((w - left - right) * sx.abs(), (h - top - bottom) * sy.abs())
    };
    let xy = |k: &str| v["pos"][k].as_f64().unwrap_or(0.);
    let align = v["align"].as_u64().unwrap_or(5);
    let offset = |d: f64, before: u64, after: u64, flip: bool| {
        let dir = if align & before != 0 {
            1.
        } else if align & after != 0 {
            -1.
        } else {
            0.
        };
        d * 0.5 * dir * if flip && ty == 0 { -1. } else { 1. }
    };
    let (ox, oy) = (offset(width, 1, 2, sx < 0.), offset(height, 4, 8, sy < 0.));
    let angle = num("rot") % 360.;
    let (sin, cos) = angle.to_radians().sin_cos();
    let unit = |x: f64, total: f64| (x / total * f64::from(UNIT)).round() as i32;
    let pose = Pose {
        x: unit(xy("x") + ox * cos - oy * sin - width * 0.5, cw),
        y: unit(xy("y") + oy * cos + ox * sin - height * 0.5, ch),
        width: unit(width, cw),
        height: unit(height, ch),
        left: unit(left, w),
        right: unit(right, w),
        top: unit(top, h),
        bottom: unit(bottom, h),
        angle: angle.round() as i32,
        flip_x: sx < 0.,
        flip_y: sy < 0.,
        opacity: r.opacity,
        fit: match ty {
            0 if r.size.is_none() => Fit::Contain,
            0 | 1 => Fit::Stretch,
            3 => Fit::Cover,
            _ => Fit::Contain,
        },
        ..Default::default()
    };
    pose.check()?;
    Ok((
        pose,
        r.size.is_none()
            || ty > 3
            || v["bounds_crop"] == true
            || angle.fract() != 0.0
            || (!v["pos"].is_object() && v["pos_rel"].is_object()),
    ))
}

fn collection(data: &Value, base: &Book, video: Video) -> Result<(Book, Report)> {
    let objects = list(&data["sources"]);
    ensure!(
        (1..=512).contains(&objects.len()),
        "Missing or oversized OBS source list"
    );
    let explicit = size(&data["resolution"], "x", "y")
        .or_else(|| size(&data["resolution"], "width", "height"));
    let canvas = explicit
        .or_else(|| {
            objects
                .iter()
                .filter(|s| s["id"] == "scene")
                .flat_map(|s| list(&s["settings"]["items"]))
                .find_map(|v| size(&v["scale_ref"], "x", "y"))
        })
        .unwrap_or((f64::from(video.width), f64::from(video.height)));
    let mut next = base.clone();
    let mut report = Report::default();
    let mut c = Collection {
        id: issue(&mut next.next)?,
        name: label(&data["name"], "OBS"),
        selected: 0,
        scenes: vec![],
        sources: vec![],
    };
    let mut inputs = vec![];
    let mut uuids = BTreeMap::new();
    let mut names = BTreeMap::new();
    // An unsupported source still owns its UUID. Otherwise a layer pointing
    // at it could silently resolve to a different, supported input.
    let mut declared = BTreeSet::new();
    for obj in objects.iter().chain(list(&data["groups"])) {
        let uuid = string(&obj["uuid"]);
        ensure!(
            uuid.is_empty() || declared.insert(uuid),
            "Duplicate OBS UUID"
        );
    }
    for obj in objects {
        let kind = string(&obj["id"]);
        let s = &obj["settings"];
        let identifier = issue(&mut next.next)?;
        let name = label(&obj["name"], &format!("OBS {identifier}"));
        let filters = list(&obj["filters"]).len();
        report.filters += filters;
        if filters > 0 {
            report.reasons.insert("filters");
        }
        let entry = if kind == "scene" {
            ensure!(c.scenes.len() < 32, "Too many OBS scenes");
            inputs.push(obj);
            c.scenes.push(Scene {
                id: identifier,
                name,
                layers: vec![],
            });
            Ref {
                item: Item::Scene { id: identifier },
                opacity: 100,
                size: Some(canvas),
            }
        } else {
            if kind == "group" {
                continue;
            }
            let (media, opacity) = match source(kind, s) {
                Err(reason) => {
                    report.reasons.insert(reason);
                    report.skipped += 1;
                    continue;
                }
                Ok(pair) => pair,
            };
            ensure!(c.sources.len() < 96, "Too many OBS sources");
            match &media {
                Media::Input | Media::Browser => report.reconnect += 1,
                Media::Image { path } | Media::Video { path, .. } => {
                    report.files.insert(path.clone());
                }
                Media::Slideshow { paths, .. } => report.files.extend(paths.iter().cloned()),
                _ => {}
            }
            c.sources.push(Source {
                id: identifier,
                name,
                media,
            });
            Ref {
                item: Item::Source { id: identifier },
                opacity,
                size: size(s, "width", "height").or_else(|| size(s, "cx", "cy")),
            }
        };
        let uuid = string(&obj["uuid"]);
        if !uuid.is_empty() {
            uuids.insert(uuid, entry);
        }
        let name = string(&obj["name"]);
        if !name.is_empty() {
            ensure!(
                names.insert(name, entry).is_none(),
                "Duplicate OBS source name"
            )
        }
    }
    ensure!(!c.scenes.is_empty(), "No OBS scenes found");
    let selected = ["current_program_scene", "current_scene"]
        .iter()
        .find_map(|k| {
            names.get(string(&data[k])).and_then(|r| match r.item {
                Item::Scene { id } => Some(id),
                _ => None,
            })
        });
    let group_names = list(&data["groups"])
        .iter()
        .chain(objects.iter().filter(|s| s["id"] == "group"))
        .filter_map(|s| s["name"].as_str())
        .collect::<BTreeSet<_>>();
    for (scene, input) in c.scenes.iter_mut().zip(inputs) {
        let items = list(&input["settings"]["items"]);
        ensure!(items.len() <= 1024, "Too many OBS scene items");
        let mut group = None;
        for v in items {
            // OBS stores flattened backup items just before their group.
            if v["group_item_backup"] == true {
                group.get_or_insert(scene.layers.len());
            } else if group_names.contains(string(&v["name"])) {
                let Some(i) = group.take() else {
                    report.skipped += 1;
                    report.reasons.insert("group");
                    continue;
                };
                let members = &mut scene.layers[i..];
                let id = if members.len() >= 2 {
                    Some(issue(&mut next.next)?)
                } else {
                    None
                };
                let locked = v["locked"] == true || members.iter().any(|l| l.locked);
                for l in members {
                    l.locked = locked;
                    l.hidden |= v["visible"] == false;
                    l.group = id;
                }
                continue;
            } else if let Some(i) = group.take() {
                scene.layers.truncate(i);
                report.skipped += 1;
                report.reasons.insert("group");
            }
            let uuid = string(&v["source_uuid"]);
            let source = if uuid.is_empty() {
                names.get(string(&v["name"]))
            } else {
                uuids.get(uuid)
            };
            let Some(r) = source else {
                report.skipped += 1;
                report.reasons.insert("missing");
                continue;
            };
            let Ok((pose, estimated)) = pose(v, *r, canvas) else {
                report.skipped += 1;
                report.reasons.insert("bounds");
                continue;
            };
            report.estimated += usize::from(estimated);
            scene.layers.push(Layer {
                id: issue(&mut next.next)?,
                item: r.item,
                pose,
                group: None,
                hidden: v["visible"] == false,
                locked: v["locked"] == true,
            });
        }
        if let Some(i) = group {
            scene.layers.truncate(i);
            report.skipped += 1;
            report.reasons.insert("group");
        }
        report.layers += scene.layers.len();
    }
    let order = list(&data["scene_order"])
        .iter()
        .filter_map(|item| names.get(string(&item["name"])))
        .filter_map(|r| match r.item {
            Item::Scene { id } => Some(id),
            _ => None,
        })
        .take(32)
        .collect::<Vec<_>>();
    c.scenes
        .sort_by_key(|s| order.iter().position(|&id| s.id == id).unwrap_or(32));
    c.selected = selected.unwrap_or(c.scenes[0].id);
    report.scenes = c.scenes.len();
    report.sources = c.sources.len();
    ensure!(
        report.files.len() <= 128,
        "Choose a collection with at most 128 local files"
    );
    next.selected = c.id;
    next.collections.push(c);
    next.revision = next
        .revision
        .checked_add(1)
        .context("Scene revision limit")?;
    next.validate()?;
    Ok((next, report))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    #[test]
    fn imports_scenes_by_uuid_without_loading_files_or_bindings() -> Result<()> {
        let d = json!({"name":"Channels","resolution":{"x":2000,"y":1000},"current_program_scene":"Main","scene_order":[{"name":"Main"},{"name":"Inset"}],
        "groups":[{"id":"group","name":"Panel"}],
        "sources":[
            {"id":"scene","name":"Inset","settings":{"items":[{"name":"Title"}]}},
            {"id":"scene","name":"Main","settings":{"items":[
                {"source_uuid":"a","name":"Old","scale":{"x":0.5,"y":1.0},"pos":{"x":100,"y":200},"crop_left":100,"group_item_backup":true},
                {"name":"Title","group_item_backup":true},{"name":"Panel","visible":false,"locked":true},
                {"name":"Inset","align":0,"pos":{"x":1000,"y":500}},
                {"name":"Browser"},{"name":"Game"},{"name":"Unknown"},{"name":"Image"}
            ]}},
            {"id":"color_source_v3","name":"Red","uuid":"a","settings":{"color":2147483903u32,"width":1000,"height":200}},
            {"id":"text_gdiplus_v3","name":"Title","settings":{"text":"Hello","font":{"size":32}},"filters":[{"id":"copy","url":"DO_NOT_KEEP"}]},
            {"id":"game_capture","name":"Game","settings":{"capture_mode":"any_fullscreen","window":"DO_NOT_KEEP"}},
            {"id":"browser_source","name":"Browser","settings":{"url":"https://domain.invalid/DO_NOT_KEEP"}},
            {"id":"image_source","name":"Image","settings":{"file":"D:/absent/still.jpg"}},
            {"id":"image_source","name":"Other","settings":{"file":"//DO_NOT_KEEP/share/test.png"}},
            {"id":"custom_dll","name":"Unknown","settings":{"script":"DO_NOT_KEEP"}}]});
        let base = Book::default();
        let (b, r) = collection(&d, &base, Video::default())?;
        assert_eq!(
            (
                r.scenes,
                r.layers,
                r.sources,
                r.reconnect,
                r.skipped,
                r.filters,
                r.files.len()
            ),
            (2, 7, 5, 2, 3, 1, 1)
        );
        assert_eq!(b.revision, 1);
        assert_eq!(base.collections, b.collections[..1]);
        let c = b.active()?;
        assert_eq!(c.scenes[0].name, "Main");
        assert_eq!(c.selected, c.scenes[0].id);
        let layers = &c.scenes[0].layers;
        assert!(
            layers[0].group.is_some()
                && layers[0].group == layers[1].group
                && layers[0].hidden
                && layers[1].locked
        );
        let p = &layers[0].pose;
        assert_eq!(
            (p.width, p.height, p.left, p.x, p.y, p.opacity),
            (2250, 2000, 1000, 500, 2000, 50)
        );
        assert_eq!(c.sources[0].media, Media::Color { rgb: 0xff0000 });
        assert_eq!(layers[2].pose.x, 0);
        assert_eq!(layers[2].item, Item::Scene { id: c.scenes[1].id });
        assert!(b.program()?.bindings.is_empty());
        assert!(!serde_json::to_string(&(b, r))?.contains("DO_NOT_KEEP"));
        Ok(())
    }

    #[test]
    fn obs_duplicate_uuid_rejected_before_skipping_unsupported_inputs() {
        let scene = json!({"id":"scene","name":"A","settings":{"items":[{"source_uuid":"a","name":"Camera"}]}});
        let camera = json!({"id":"dshow_input","name":"Camera","uuid":"a"});
        let color = json!({"id":"color_source_v3","name":"Card","uuid":"a","settings":{"color":4294967295u32}});
        for pair in [[&camera, &color], [&color, &camera]] {
            let d = json!({"sources":[scene,pair[0],pair[1]]});
            let error = collection(&d, &Book::default(), Video::default())
                .err()
                .unwrap();
            assert_eq!(error.to_string(), "Duplicate OBS UUID");
        }
    }

    #[test]
    fn obs_cycles_duplicates_network_and_path_references_fail_closed() {
        let scene =
            json!({"id":"scene","name":"A","settings":{"items":[{"name":"A","visible":false}]}});
        let base = &Book::default();
        for sources in [json!([scene]), json!([scene, scene]), json!([])] {
            assert!(collection(&json!({"sources":sources}), base, Video::default()).is_err());
        }
        for path in [
            "//server.invalid/share/obs.json",
            "D:/secrets.ini",
            "D:/../scenes.json",
            "D:/scene.txt:obs.json",
        ] {
            assert!(prepare(Path::new(path), base, Video::default()).is_err());
        }
    }

    #[test]
    fn obs_profile_keeps_encoder_and_rejects_bad_rates() -> Result<()> {
        let base = Video {
            encoder: crate::video::Acceleration::Software,
            ..Video::default()
        };
        let (v,rounded)=profile("[Video]\nBaseCX=1920\nBaseCY=1080\nOutputCX=1280\nOutputCY=720\nFPSType=2\nFPSNum=60000\nFPSDen=1001\n[SimpleOutput]\nVBitrate=5200\n[Stream]\nKey=OMIT",base)?;
        assert_eq!(
            (v.width, v.height, v.fps, v.kbps, v.encoder, rounded),
            (1280, 720, 60, 5200, base.encoder, true)
        );
        assert_eq!(
            profile(
                "[Video]\nFPSCommon=23.976\n[Output]\nMode=Advanced\n[SimpleOutput]\nVBitrate=1",
                base
            )?
            .0
            .fps,
            24
        );
        for s in [
            "FPSType=2\nFPSNum=30\nFPSDen=0",
            "FPSCommon=NaN",
            "OutputCX=120",
            "OutputCX=1281\nOutputCY=720",
            "[General]\nName=x",
        ] {
            assert!(profile(&format!("[Video]\n{s}"), base).is_err());
        }
        Ok(())
    }
}
