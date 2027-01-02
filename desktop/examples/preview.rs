//! Render the same frame used by WM_PAINT against synthetic state only.
//! Arguments: output directory, language, physical width, view, optional DPI and height.
//! The audit view renders all synthetic states in memory and checks hit targets.
use anyhow::{Context, Result};
use serde_json::{json, Value};
use silune_desktop::{scene::*, App, Effect, Renderer};
use std::path::PathBuf;
use windows::Win32::System::Com::*;
fn main() -> Result<()> {
    // SAFETY: this test process has a single drawing apartment.
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED).ok()? };
    let result = run();
    unsafe { CoUninitialize() };
    result
}
fn run() -> Result<()> {
    let args = std::env::args().skip(1).collect::<Vec<_>>();
    let path = PathBuf::from(args.first().context("Specify an output folder")?);
    let lang = args.get(1).map_or("ru", String::as_str);
    let w = args
        .get(2)
        .and_then(|v| v.parse::<i32>().ok())
        .unwrap_or(888)
        .clamp(600, 3840);
    let h = args
        .get(5)
        .map(|s| s.parse::<i32>())
        .transpose()?
        .unwrap_or_else(|| (w as f32 * 576. / 888.).round() as i32)
        .clamp(400, 3840);
    let dpi = args
        .get(4)
        .map(|s| s.parse::<u32>())
        .transpose()?
        .unwrap_or_else(|| (w as f32 * 96. / 888.).round() as u32)
        .clamp(72, 480);
    let selected = args.get(3).map_or("all", String::as_str);
    let audit = selected == "audit";
    let selected = if audit { "all" } else { selected };
    std::fs::create_dir_all(&path)?;
    let mut renderer = Renderer::new(w, h)?;
    let mut ui = App::new(false, lang);
    let mut init = json!({"prefs":{"lang":lang,"scale":100,"opaque":false,"still":false},"version":env!("CARGO_PKG_VERSION"),"monitors":[{"index":1,"width":1920,"height":1080,"name":"Display 1"}]});
    if let Some(fields) = std::env::var_os("SILUNE_TEST_SCHEMA")
        .and_then(|p| std::fs::read(p).ok())
        .and_then(|bytes| serde_json::from_slice::<Value>(&bytes).ok())
    {
        init["schema"] = fields["schema"].clone();
        init["values"] = fields["values"].clone();
    }
    let mut rec = json!({"revision":1,"video":{"width":1920,"height":1080,"fps":60,"kbps":20000,"encoder":"hardware"},
   "source":null,"sound":"off","mic":false,"cursor":true,"folder":r"D:\Video\Silune","replayBudget":{"bytes_per_second":2500000,"ram_bytes":1610612736u64,"padding_seconds":2},"bindings":[],"mixer":{"channels":[],"outputs":[]},
   "active":false,"canSnapshot":false,"stats":{"elapsed_ms":0,"levels":[],"frames":0,"paused":false}});
    while let Some(effect) = ui.effect() {
        if let Effect::Request { seq, data } = effect {
            ui.reply(
                seq,
                Ok(match data["action"].as_str() {
                    Some("init") => init.clone(),
                    Some("recording") => rec.clone(),
                    _ => json!({"items":[],"total":0}),
                }),
            );
        }
    }
    if selected == "motion" {
        return motion(&mut ui, &mut renderer, w, h, dpi);
    }
    let mut views = std::collections::BTreeMap::new();
    let mut targets = 0;
    let mut scrolled = 0;
    let mut problems = Vec::new();
    let clock = std::cell::Cell::new(0);
    let activate = |ui: &mut App, id: &str| -> Result<()> {
        let frame = ui.layout(w, h, dpi);
        let control = frame
            .find(id)
            .with_context(|| format!("Missing control {id}"))?;
        anyhow::ensure!(control.enabled, "Disabled control {id}");
        ui.activate(control);
        Ok(())
    };
    let mut show = |ui: &mut App, r: &mut Renderer, name: &str| -> Result<()> {
        if selected != "all"
            && selected != name
            && !(selected == "Cast" && name.starts_with("Cast"))
        {
            return Ok(());
        }
        let mut frame = ui.layout(w, h, dpi);
        for _ in 1..=60 {
            if ui.next_delay().is_none() {
                break;
            }
            clock.set(clock.get() + 16);
            ui.advance(clock.get());
            frame = ui.layout(w, h, dpi);
        }
        let start = std::time::Instant::now();
        r.render(&frame)?;
        let elapsed = start.elapsed();
        if audit {
            targets += frame.controls.len();
            let ids = frame
                .controls
                .iter()
                .map(|c| c.id.clone())
                .collect::<Vec<_>>();
            anyhow::ensure!(
                views.insert(name.to_owned(), ids).is_none(),
                "Repeated view {name}"
            );
            inspect(&frame, name, &mut problems);
            for c in frame.controls.iter().filter(|c| {
                c.scrollable
                    && c.enabled
                    && c.kind != Kind::Note
                    && !row_visible(frame.content, c.rect)
            }) {
                ui.make_visible(&frame, c);
                let moved = ui.layout(w, h, dpi);
                let success = moved
                    .find(&c.id)
                    .filter(|b| row_visible(moved.content, b.rect))
                    .and_then(|b| moved.hit(b.rect.cx(), b.rect.cy()));
                if success.is_none_or(|b| b.id != c.id) {
                    problems.push(format!("{name}/{}: unreachable after ScrollIntoView", c.id));
                }
                scrolled += 1;
                ui.wheel(&moved, 0., 0., i16::MAX, false);
            }
            let pixels = r.pixels();
            anyhow::ensure!(
                pixels.len() == (w * h * 4) as usize,
                "Incomplete {name} surface"
            );
            let first = &pixels[..4];
            anyhow::ensure!(
                pixels.chunks_exact(4).step_by(97).any(|p| p != first),
                "Blank {name} surface"
            );
            return Ok(());
        }
        std::fs::write(path.join(format!("{name}-{lang}-{w}.bgra")), r.pixels())?;
        println!(
            "{name} {w}x{h} {:?} {} controls",
            elapsed,
            frame.controls.len()
        );
        Ok(())
    };
    show(&mut ui, &mut renderer, "home")?;
    populate(&mut ui, &mut rec, lang)?;
    show(&mut ui, &mut renderer, "recent")?;
    if matches!(selected, "Sources" | "SourcesMore" | "all") {
        activate(&mut ui, "stage.pick")?;
        populate(&mut ui, &mut rec, lang)?;
        show(&mut ui, &mut renderer, "Sources")?;
        activate(&mut ui, "sources.more")?;
        show(&mut ui, &mut renderer, "SourcesMore")?;
        ui.command(Command::Page(Tab::Home));
    }
    // The legacy recording and scene layouts are also exercised directly.
    // Only the ordinary controls below should expose user navigation.
    for (tab, name) in [
        (Tab::Record, "record"),
        (Tab::Clips, "library"),
        (Tab::Settings, "settings"),
    ] {
        ui.command(Command::Page(tab));
        populate(&mut ui, &mut rec, lang)?;
        show(&mut ui, &mut renderer, name)?;
        if tab == Tab::Clips && matches!(selected, "Filters" | "all") {
            activate(&mut ui, "filter")?;
            show(&mut ui, &mut renderer, "Filters")?;
            ui.command(Command::Back);
        }
        if tab == Tab::Clips && matches!(selected, "ClipCopy" | "all") {
            ui.command(choose("clip.detail", 1));
            show(&mut ui, &mut renderer, "ClipCopy")?;
            ui.command(Command::Back);
        }
        if tab == Tab::Settings && matches!(selected, "Appearance" | "all") {
            activate(&mut ui, "appearance")?;
            show(&mut ui, &mut renderer, "Appearance")?;
            ui.command(Command::Back);
        }
    }
    ui.command(Command::Page(Tab::Scenes));
    populate(&mut ui, &mut rec, lang)?;
    show(&mut ui, &mut renderer, "SceneIdle")?;
    ui.command(do_it("scene.preview"));
    populate(&mut ui, &mut rec, lang)?;
    show(&mut ui, &mut renderer, "scenes")?;
    ui.command(Command::Show(Panel::Custom("scene.grid")));
    ui.command(choose("scene.grid", 0));
    populate(&mut ui, &mut rec, lang)?;
    show(&mut ui, &mut renderer, "SceneGrid")?;
    ui.command(Command::Back);
    ui.command(Command::Show(Panel::Custom("scene.add")));
    show(&mut ui, &mut renderer, "SceneAdd")?;
    ui.command(Command::Back);
    ui.command(Command::Show(Panel::Custom("scene.allLayers")));
    show(&mut ui, &mut renderer, "SceneLayers")?;
    ui.command(Command::Back);
    ui.command(choose("scene.layer", 9u32));
    show(&mut ui, &mut renderer, "SceneLayer")?;
    ui.command(do_it("scene.effects"));
    show(&mut ui, &mut renderer, "SceneEffects")?;
    ui.command(Command::Back);
    ui.command(Command::Back);
    ui.command(Command::Page(Tab::Clips));
    populate(&mut ui, &mut rec, lang)?;
    ui.command(choose("edit.open", 1u64));
    populate(&mut ui, &mut rec, lang)?;
    ui.command(choose("edit.seek", 15840u64));
    populate(&mut ui, &mut rec, lang)?;
    show(&mut ui, &mut renderer, "Editor")?;
    for (p, name) in [
        (Panel::EditPart, "EditPart"),
        (Panel::EditOutput, "EditOutput"),
        (Panel::EditCaptions, "EditCaptions"),
    ] {
        ui.command(Command::Show(p));
        show(&mut ui, &mut renderer, name)?;
        if p == Panel::EditPart {
            for (i, key) in [(1, "EditCrop"), (2, "EditLook"), (3, "EditMix")] {
                ui.command(choose("edit.section", i));
                show(&mut ui, &mut renderer, key)?;
            }
        }
        ui.command(Command::Back);
    }
    ui.command(Command::Back);
    ui.command(Command::Page(Tab::Home));
    populate(&mut ui, &mut rec, lang)?;
    for p in [
        Panel::Quality,
        Panel::Sound,
        Panel::Keys,
        Panel::Moments,
        Panel::Replay,
        Panel::Languages,
        Panel::Mixer,
        Panel::Search,
    ] {
        match p {
            Panel::Quality => activate(&mut ui, "home.rec.0")?,
            Panel::Replay => activate(&mut ui, "home.rec.2")?,
            Panel::Sound => activate(&mut ui, "home.sound")?,
            _ => ui.command(Command::Show(p)),
        }
        if p == Panel::Keys {
            ui.command(do_it("rec.addKey"));
        }
        show(&mut ui, &mut renderer, &format!("{p:?}"))?;
        if p == Panel::Quality {
            activate(&mut ui, "quality.more")?;
            populate(&mut ui, &mut rec, lang)?;
            show(&mut ui, &mut renderer, "QualityMore")?;
        }
        if p == Panel::Replay {
            activate(&mut ui, "history")?;
            show(&mut ui, &mut renderer, "ReplayEnabled")?;
            activate(&mut ui, "full")?;
            show(&mut ui, &mut renderer, "ReplayCombined")?;
        }
        ui.command(Command::Back);
    }
    if matches!(selected, "Rules" | "Rule" | "Overlays" | "all") {
        let mut sample = rec.clone();
        sample["revision"] = json!(7);
        sample["source"] = json!({"label":"Silune Lab · Motion test","key":10,"window":true});
        sample["rules"] = json!({"valid":true,"items":[
            {"id":1,"app":"Motion.exe","video":sample["video"],"choices":{"name":"Motion test","audio":false,"enabled":true,"delay":3,"away":10}},
            {"id":2,"app":"Arena.exe","video":sample["video"],"choices":{"name":"Arena","audio":true,"enabled":false,"delay":2,"away":0}}]});
        ui.reply(0, Ok(json!({"recording":sample})));
        ui.command(Command::Show(Panel::Overlays));
        show(&mut ui, &mut renderer, "Overlays")?;
        ui.command(Command::Back);
        ui.command(Command::Show(Panel::Rules));
        show(&mut ui, &mut renderer, "Rules")?;
        ui.command(choose("rule.open", 1));
        show(&mut ui, &mut renderer, "Rule")?;
        ui.command(Command::Back);
        ui.command(Command::Back);
        rec["revision"] = json!(8);
        ui.reply(0, Ok(json!({"recording":rec})));
    }
    for _ in 0..10 {
        clock.set(clock.get() + 100);
        ui.advance(clock.get());
        ui.command(Command::Page(Tab::Settings));
    }
    show(&mut ui, &mut renderer, "developer")?;
    activate(&mut ui, "pref.lab")?;
    populate(&mut ui, &mut rec, lang)?;
    show(&mut ui, &mut renderer, "lab")?;
    ui.command(Command::TogglePref("showTrigger"));
    ui.command(Command::Page(Tab::Extra));
    show(&mut ui, &mut renderer, "optional")?;
    ui.command(Command::TogglePref("showTrigger"));
    rec["revision"] = json!(12);
    rec["liveGuard"] = json!([1, 1, 1, 1, 1]);
    rec["active"] = json!(true);
    rec["started"] = json!(true);
    rec["stats"]["elapsed_ms"] = json!(48000);
    rec["stats"]["replay_ms"] = json!(30000);
    rec["sound"] = json!("split");
    rec["mic"] = json!(true);
    rec["mixer"]["outputs"] = json!(["Mix", "Game", "Music", "Mic"]);
    rec["source"] =
        json!({"label":"Voyage","key":1,"window":true,"crop":{"width":1000,"height":720}});
    rec["replay"] = json!({"storage":"ram","seconds":30,"also_record":true});
    rec["canSnapshot"] = json!(true);
    rec["status"] = json!("Silune.mp4");
    ui.reply(0, Ok(json!({"recording":rec})));
    ui.command(Command::Page(Tab::Record));
    show(&mut ui, &mut renderer, "RecordActive")?;
    ui.command(Command::Page(Tab::Home));
    populate(&mut ui, &mut rec, lang)?;
    show(&mut ui, &mut renderer, "active")?;
    let mut buffer = rec.clone();
    buffer["revision"] = json!(13);
    buffer["stats"]["elapsed_ms"] = json!(168000);
    buffer["stats"]["replay_ms"] = json!(120000);
    buffer["bindings"] = json!([{"command":"clip","key":120,"modifiers":0,"gesture":"hold","hold_ms":500,"seconds":null}]);
    buffer["replay"]["seconds"] = json!(120);
    buffer["replay"]["also_record"] = json!(false);
    ui.reply(0, Ok(json!({"recording":buffer})));
    show(&mut ui, &mut renderer, "buffer")?;
    if selected.starts_with("Live") || selected == "all" {
        ui.command(Command::Page(Tab::Record));
        rec["revision"] = json!(14);
        rec["liveGuard"] = json!([1, 1, 1, 1, 1]);
        rec["tracks"] = if lang == "ru" {
            json!(["Игра", "Общение", "Микрофон"])
        } else {
            json!(["Game", "Voice chat", "Microphone"])
        };
        ui.reply(0, Ok(json!({"recording":rec})));
        ui.command(Command::Show(Panel::Custom("live.setup")));
        let frame = ui.layout(w, h, dpi);
        ui.field_set(
            frame.find("live.key").context("Stream key")?,
            "test-only-preset",
        );
        show(&mut ui, &mut renderer, "Live")?;
        ui.command(Command::Show(Panel::Custom("live.options")));
        ui.command(do_it("live.separate"));
        ui.command(do_it("live.adapt"));
        show(&mut ui, &mut renderer, "LiveOptions")?;
        ui.command(Command::Back);
        ui.command(do_it("live.review"));
        show(&mut ui, &mut renderer, "LiveReview")?;
        ui.command(Command::Page(Tab::Record));
        rec["revision"] = json!(15);
        rec["stats"]["broadcast"] = json!({"state":"live","sent":5244,"frames":2878,
            "kbps":5764,"target_kbps":6000,"adaptive":true,"audio":true,"encrypted":true,"total_bytes":35710228});
        ui.reply(0, Ok(json!({"recording":rec})));
        show(&mut ui, &mut renderer, "LiveBar")?;
        ui.command(Command::Show(Panel::Custom("live.setup")));
        show(&mut ui, &mut renderer, "LiveStatus")?;
    }
    if selected.starts_with("Cast") || selected == "all" {
        ui.command(Command::Page(Tab::Record));
        rec["liveGuard"] = json!([1, 1, 1, 0, 1]);
        rec["revision"] = json!(16);
        rec["active"] = json!(false);
        rec["started"] = json!(false);
        rec["stats"]["broadcast"] = Value::Null;
        rec["status"] = json!("");
        ui.reply(0, Ok(json!({"recording":rec})));
        for installed in [false, true] {
            ui.command(Command::Show(Panel::Custom("cast.panel")));
            while let Some(effect) = ui.effect() {
                if let Effect::Request { seq, data } = effect {
                    if data["request"]["op"] == "camera_component" {
                        ui.reply(seq, Ok(json!({"component":{"supported":true,"bundled":true,"installed":installed}})));
                    }
                }
            }
            show(
                &mut ui,
                &mut renderer,
                if installed { "CastPanel" } else { "CastSetup" },
            )?;
            ui.command(do_it(if installed { "cast.on" } else { "cast.install" }));
            show(
                &mut ui,
                &mut renderer,
                if installed {
                    "CastReview"
                } else {
                    "CastInstall"
                },
            )?;
            ui.command(Command::Page(Tab::Record));
        }
        rec["revision"] = json!(17);
        rec["active"] = json!(true);
        rec["started"] = json!(true);
        rec["cameraOnly"] = json!(true);
        rec["stats"]["virtual_camera"] = json!("ready");
        ui.reply(0, Ok(json!({"recording":rec})));
        show(&mut ui, &mut renderer, "CastOnly")?;
        rec["revision"] = json!(18);
        rec["remote"] = json!({"connected":true});
        rec["cameraOnly"] = json!(false);
        rec["stats"]["virtual_camera"] = json!("sending");
        rec["stats"]["broadcast"] = json!({"state":"live","kbps":5764});
        ui.reply(0, Ok(json!({"recording":rec})));
        show(&mut ui, &mut renderer, "CastBar")?;
        ui.command(Command::Show(Panel::Custom("cast.panel")));
        show(&mut ui, &mut renderer, "CastStop")?;
    }
    if audit {
        std::fs::write(
            path.join(format!("controls-{lang}-{w}x{h}-{dpi}.json")),
            serde_json::to_vec_pretty(&views)?,
        )?;
        println!(
            "audit lang={lang} size={w}x{h} dpi={dpi} views={} controls={targets} scrolled={scrolled} issues={}",
            views.len(),
            problems.len()
        );
        for issue in &problems {
            println!("{issue}");
        }
        anyhow::ensure!(problems.is_empty(), "Invalid controls in the frame set");
    }
    Ok(())
}

fn row_visible(viewport: Rect, row: Rect) -> bool {
    row.y >= viewport.y - 0.5 && row.bottom() <= viewport.bottom() + 0.5
}

fn inspect(frame: &Frame, name: &str, problems: &mut Vec<String>) {
    let mut ids = std::collections::HashSet::new();
    let window = rect(0., 0., frame.w, frame.h);
    for c in &frame.controls {
        let bounds = if c.scrollable { frame.content } else { window };
        let r = c.rect;
        if !ids.insert(&c.id) || c.title.trim().is_empty() {
            problems.push(format!("{name}/{}: duplicate ID or missing label", c.id));
        }
        if !(r.w > 0.
            && r.h > 0.
            && r.x.is_finite()
            && r.y.is_finite()
            && r.right().is_finite()
            && r.bottom().is_finite())
        {
            problems.push(format!("{name}/{}: invalid rectangle {r:?}", c.id));
            continue;
        }
        // Offscreen rows are expected. Check their scroll extent and detect
        // visible targets whose centre is obscured by another control.
        let reach = if c.scrollable { frame.max_scroll } else { 0. };
        if r.x < bounds.x - 0.5
            || r.right() > bounds.right() + 0.5
            || r.y + reach < bounds.y - 0.5
            || r.bottom() > bounds.bottom() + reach + 0.5
        {
            problems.push(format!(
                "{name}/{}: out of range {r:?} in {bounds:?} scroll={reach}",
                c.id
            ));
        }
        if c.enabled && c.kind != Kind::Note && bounds.contains(r.cx(), r.cy()) {
            let hit = frame.hit(r.cx(), r.cy()).map(|b| b.id.as_str());
            if hit != Some(c.id.as_str()) {
                problems.push(format!("{name}/{}: centre hits {hit:?}", c.id));
            }
        }
    }
}

/// Exercise actual event handlers and offscreen Direct2D presentation.
/// No visible HWND, capture, speakers, file library, device or network.
fn motion(app: &mut App, r: &mut Renderer, w: i32, h: i32, dpi: u32) -> Result<()> {
    let cold = std::time::Instant::now();
    let mut frame = app.layout(w, h, dpi);
    r.render(&frame)?;
    println!(
        "size={w}x{h} dpi={dpi} first_draw={}us",
        cold.elapsed().as_micros()
    );
    let home = frame.find("page.Home").context("Home tab")?.rect;
    let settings = frame.find("page.Settings").context("Settings tab")?.rect;
    let mut now = 0;
    for test in ["switch", "reverse", "drag", "settle"] {
        let mut frames = Vec::new();
        let mut intervals = Vec::new();
        let mut previous = None;
        for n in 0..180 {
            now += 8;
            let at = std::time::Instant::now();
            app.advance(now);
            match test {
                "switch" if n % 60 == 0 => app.command(Command::Page(
                    [Tab::Clips, Tab::Settings, Tab::Home][n / 60],
                )),
                "reverse" if n % 9 == 0 => app.command(Command::Page(if n % 18 == 0 {
                    Tab::Settings
                } else {
                    Tab::Home
                })),
                "drag" if n == 0 => {
                    app.button(&frame, home.cx(), home.cy(), 0, 0, true);
                }
                "drag" if n == 179 => {
                    app.button(&frame, settings.cx(), settings.cy(), 0, 0, false);
                }
                "drag" => {
                    let phase = n as f32 / 179. * std::f32::consts::PI * 3.;
                    let x = home.cx() + (settings.cx() - home.cx()) * (1. - phase.cos()) * 0.5;
                    app.mouse_move(&frame, x, home.cy(), now * 1000);
                }
                _ => {}
            }
            if app.is_dirty() {
                frame = app.layout(w, h, dpi);
                r.render(&frame)?;
                let end = std::time::Instant::now();
                frames.push(end.duration_since(at).as_micros());
                if let Some(last) = previous {
                    intervals.push(end.duration_since(last).as_micros());
                }
                previous = Some(end);
            } else {
                previous = None;
            }
        }
        frames.sort_unstable();
        intervals.sort_unstable();
        let k = frames.len();
        if k > 0 {
            println!(
                "{test} frames={k} p50={}us p95={}us max={}us over_8_33ms={} over_16_67ms={} interval_p95={}us",
                frames[k / 2],
                frames[k * 95 / 100],
                frames[k - 1],
                frames.iter().filter(|v| **v > 8_333).count(),
                frames.iter().filter(|v| **v > 16_667).count(),
                intervals.get(intervals.len()*95/100).copied().unwrap_or_default()
            );
        }
    }
    anyhow::ensure!(
        app.tab() == Tab::Settings,
        "Drag did not settle on Settings"
    );
    anyhow::ensure!(
        !app.is_dirty() && app.next_delay().is_none(),
        "Idle frame loop"
    );
    app.accessibility(true, false, false);
    app.command(Command::Page(Tab::Home));
    let still = app.layout(w, h, dpi);
    r.render(&still)?;
    app.advance(now + 1000);
    anyhow::ensure!(
        !app.motion()
            && still.reflection.is_none()
            && !app.is_dirty()
            && app.next_delay().is_none(),
        "System reduced-motion override did not settle"
    );
    Ok(())
}

/// A deterministic test card. All six frames use synthetic geometry.
fn poster(id: u32) -> Result<String> {
    use base64::{engine::general_purpose::STANDARD, Engine};
    let (a, b) = (
        [[73., 81., 63.], [81., 65., 82.], [103., 80., 75.]][id as usize % 3],
        [30., 23., 20.],
    );
    let (s, c) = (id as f32 * 0.86).sin_cos();
    let mut buffer = vec![0; 4 * 512 * 288];
    for (i, p) in buffer.chunks_exact_mut(4).enumerate() {
        let x = (i % 512) as f32 * 0.5;
        let y = (i / 512) as f32 * 0.5;
        let t = (x * 256. + y * 144.) / (256. * 256. + 144. * 144.);
        let u = (x - 170.) * c + (y - 62.) * s;
        let v = (y - 62.) * c - (x - 170.) * s;
        let mut stroke = 0f32;
        for ring in 0..17 {
            let rx = 20. + ring as f32 * 7.;
            let ry = 20. + ring as f32 * 4.;
            let r = ((u / rx).powi(2) + (v / ry).powi(2)).sqrt();
            stroke = stroke.max((1. - ((r - 1.) * ry).abs() * 1.25).clamp(0., 1.));
        }
        for j in 0..3 {
            let l = a[j] * (1. - t) + b[j] * t;
            p[j] = (l + (255. - l) * stroke * 0.38) as u8;
        }
        p[3] = 255;
    }
    Ok(STANDARD.encode(silune_desktop::png(&buffer, 512, 288)?))
}
fn populate(ui: &mut App, rec: &mut Value, lang: &str) -> Result<()> {
    if rec["revision"] == 1 {
        rec["revision"] = json!(2);
        rec["mic"] = json!(true);
        rec["sound"] = json!("split");
        rec["stats"]["levels"] = json!([0.72, 0.27, 0.52]);
        let names = if lang == "ru" {
            ["Игра", "Общение", "Микрофон"]
        } else {
            ["Game", "Voice chat", "Microphone"]
        };
        rec["mixer"]["channels"]=json!(names.iter().enumerate().map(|(i,name)|json!({
           "input":if i==2{"input"}else{"application"},"extra":i==1,
           "settings":{"name":name,"volume":([1.,0.74,0.87][i]),"mute":false,"mono":false,"delay_ms":0,"monitor":false}
       })).collect::<Vec<_>>());
        rec["mixer"]["outputs"] = json!(["Mix", names[0], names[1], names[2]]);
        ui.reply(0, Ok(json!({"recording":rec})));
        ui.command(Command::Lib(json!({"op":"list","query":{}})));
    }
    while let Some(effect) = ui.effect() {
        let Effect::Request { seq, data } = effect else {
            continue;
        };
        let req = &data["request"];
        let result = match req["op"].as_str() {
            Some("sources") => json!({"items":[
                {"token":1,"kind":"auto","label":"Display 1"},
                {"token":2,"kind":"window","label":"Voyage"},
                {"token":3,"kind":"monitor","label":"Display 1"},
                {"token":4,"kind":"duplicate","label":"Display 1"}
            ]}),
            Some("list") => {
                let items=(1..=6).map(|id|json!({
                   "file":format!("Silune Clip {id}.mp4"),"bytes":17624064,"revision":1,
                   "id":id,"available":true,"title":format!("{} {id}",if lang=="ru"{"Клип"}else{"Clip"}),
                   "game":(["Voyage","Canyon","Orbit"][id%3]),"duration":([13100,30200,18500,52000,83000,48000][id-1]),
                   "protected":id==2,"favorite":id==3,"changed":1700000000000u64
                })).collect::<Vec<_>>();
                json!({"items":items,"total":6,"offset":0,"limit":24})
            }
            Some("thumbnail") => {
                json!({"image":poster(req["id"].as_u64().unwrap_or_default() as u32)?})
            }
            Some("editor") if req["command"]["kind"] == "open" => {
                let parts=(1..=3).map(|id|json!({
                    "source":{"id":id,"title":(["Voyage","Canyon","Orbit"][id-1]),"duration":18000,"tracks":4,"labels":["Mix","Game","Music","Mic"]},
                    "settings":{"start":1250,"end":13250,"speed":100,"zoom":120,"fit":false,"freeze":0,
                    "x":0,"y":0,"look":"contrast","join":"fade","blend":300,"title":"Silune","gain":[0,80,40,100,0,0]}
                })).collect::<Vec<_>>();
                json!({"id":1,"revision":3,"speech":[true,true,true],"caption_limit":1000,
                    "project":{"parts":parts,"captions":[{"start":3000,"end":11000,"text":"Voyage"},{"start":15800,"end":24100,"text":"Canyon"}],
                    "output":{"shape":"landscape","side":1080,"fps":60,"encoder":"hardware"}},
                    "starts":[0,11700,23400],"duration":35400,"undo":true,"redo":false})
            }
            Some("edit_preview") => json!({"id":1,"revision":3,"at":req["at"],"image":poster(2)?}),
            Some("scenes") => demo_scenes(lang, rec),
            Some("scene_preview") if req["page"].is_number() => {
                let mut frames = vec![];
                for id in [2, 3, 12, 16, 19, 21, 24, 27] {
                    frames.push(json!({"id":id,"image":poster(id)?}));
                }
                json!({"page":0,"revision":8,"frames":frames})
            }
            Some("scene_preview") => json!({"revision":8,"image":poster(2)?}),
            Some("inspect") => rec.clone(),
            _ if data["action"] == "preferences" => data["prefs"].clone(),
            _ if data["action"] == "labLoad" => json!([]),
            _ => json!({}),
        };
        ui.reply(seq, Ok(result));
    }
    Ok(())
}

fn demo_scenes(lang: &str, rec: &Value) -> Value {
    let names = if lang == "ru" {
        [
            "Основная",
            "Вступление",
            "Перерыв",
            "Окно игры",
            "Заставка",
            "Камера",
            "Обложка",
        ]
    } else {
        [
            "Gameplay",
            "Starting soon",
            "On a break",
            "Game window",
            "Intro",
            "Camera",
            "Cover",
        ]
    };
    let layers = (0..4)
        .map(|i| {
            json!({"id":8+i,"item":{"id":4+i,"kind":"source"},"locked":i==0,"hidden":i==1,
        "pose":{"x":0,"y":0,"width":10000,"height":10000,"opacity":100,"angle":0}})
        })
        .collect::<Vec<_>>();
    let sources=(0..4).map(|i|json!({"id":4+i,"name":names[3+i],"media":{"kind":(["capture","video","camera","image"][i])}})).collect::<Vec<_>>();
    let active = json!({"name":"Silune","selected":2,"id":1,"sources":sources,"scenes":[
        {"id":2,"name":names[0],"layers":layers},{"id":3,"name":names[1],"layers":[]},{"id":12,"name":names[2],"layers":[]},
        {"id":16,"name":"Orbit","layers":[]},{"id":19,"name":"Voyage","layers":[]},
        {"id":21,"name":"Canyon","layers":[]},{"id":24,"name":"Eclipse","layers":[]},{"id":27,"name":"Luna","layers":[]}
    ]});
    json!({"recording":rec,"stage":{"active":active,"bound":[],"collections":[{"name":"Silune","id":1}],"revision":8}})
}
