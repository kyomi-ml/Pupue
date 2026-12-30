//! Render the same frame used by WM_PAINT against synthetic state only.
//! Arguments: output directory, language, physical width, optional view.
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
    let h = (w as f32 * 576. / 888.).round() as i32;
    let dpi = (w as f32 * 96. / 888.).round() as u32;
    let selected = args.get(3).map_or("all", String::as_str);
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
   "source":null,"sound":"off","mic":false,"cursor":true,"folder":r"D:\Video\Silune","bindings":[],"mixer":{"channels":[],"outputs":[]},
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
    let show = |ui: &mut App, r: &mut Renderer, name: &str| -> Result<()> {
        if selected != "all" && selected != name {
            return Ok(());
        }
        let mut frame = ui.layout(w, h, dpi);
        for tick in 1..=60 {
            if ui.next_delay().is_none() {
                break;
            }
            ui.advance(tick * 16);
            frame = ui.layout(w, h, dpi);
        }
        let start = std::time::Instant::now();
        r.render(&frame)?;
        let elapsed = start.elapsed();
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
    for (tab, name) in [
        (Tab::Record, "record"),
        (Tab::Clips, "library"),
        (Tab::Lab, "lab"),
        (Tab::Settings, "settings"),
    ] {
        ui.command(Command::Page(tab));
        populate(&mut ui, &mut rec, lang)?;
        show(&mut ui, &mut renderer, name)?;
    }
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
    ui.command(Command::Page(Tab::Record));
    for p in [
        Panel::Quality,
        Panel::Keys,
        Panel::Moments,
        Panel::Replay,
        Panel::Languages,
        Panel::Mixer,
        Panel::Search,
    ] {
        ui.command(Command::Show(p));
        if p == Panel::Keys {
            ui.command(do_it("rec.addKey"));
        }
        show(&mut ui, &mut renderer, &format!("{p:?}"))?;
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
    for i in 0..10 {
        ui.advance(2000 + 100 * i);
        ui.command(Command::Page(Tab::Settings));
    }
    show(&mut ui, &mut renderer, "developer")?;
    ui.command(Command::TogglePref("showTrigger"));
    ui.command(Command::Page(Tab::Extra));
    show(&mut ui, &mut renderer, "optional")?;
    ui.command(Command::TogglePref("showTrigger"));
    rec["revision"] = json!(12);
    rec["active"] = json!(true);
    rec["started"] = json!(true);
    rec["stats"]["elapsed_ms"] = json!(48000);
    rec["stats"]["replay_ms"] = json!(30000);
    rec["sound"] = json!("split");
    rec["mic"] = json!(true);
    rec["mixer"]["outputs"] = json!(["Mix", "Game", "Music", "Mic"]);
    rec["source"] = json!({"label":"Silune Lab · Motion test","key":1,"window":true,"crop":{"width":1000,"height":720}});
    rec["replay"] = json!({"storage":"ssd","seconds":30,"also_record":true});
    rec["canSnapshot"] = json!(true);
    rec["status"] = json!("Silune.mp4");
    ui.reply(0, Ok(json!({"recording":rec})));
    ui.command(Command::Page(Tab::Record));
    show(&mut ui, &mut renderer, "active")?;
    Ok(())
}

/// Exercise actual event handlers and offscreen Direct2D presentation.
/// No visible HWND, capture, speakers, file library, device or network.
fn motion(app: &mut App, r: &mut Renderer, w: i32, h: i32, dpi: u32) -> Result<()> {
    let mut frame = app.layout(w, h, dpi);
    let home = frame.find("page.Home").context("Home tab")?.rect;
    let settings = frame.find("page.Settings").context("Settings tab")?.rect;
    let mut now = 0;
    for test in ["switch", "reverse", "drag", "settle"] {
        let mut frames = Vec::new();
        for n in 0..180 {
            now += 8;
            let at = std::time::Instant::now();
            app.advance(now);
            match test {
                "switch" if n % 60 == 0 => {
                    app.command(Command::Page([Tab::Record, Tab::Clips, Tab::Lab][n / 60]))
                }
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
                frames.push(at.elapsed().as_micros());
            }
        }
        frames.sort_unstable();
        let k = frames.len();
        if k > 0 {
            println!(
                "{test} frames={k} p50={}us p95={}us max={}us over_16ms={}",
                frames[k / 2],
                frames[k * 95 / 100],
                frames[k - 1],
                frames.iter().filter(|v| **v > 16_667).count()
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
            Some("list") => {
                let items=(1..=6).map(|id|json!({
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
                json!({"id":1,"revision":3,"project":{"parts":parts,"captions":[{"start":3000,"end":11000,"text":"Voyage"},{"start":15800,"end":24100,"text":"Canyon"}],
                    "output":{"shape":"landscape","side":1080,"fps":60,"encoder":"hardware"}},
                    "starts":[0,11700,23400],"duration":35400,"undo":true,"redo":false})
            }
            Some("edit_preview") => json!({"id":1,"revision":3,"at":req["at"],"image":poster(2)?}),
            Some("inspect") => rec.clone(),
            _ if data["action"] == "labLoad" => json!([]),
            _ => json!({}),
        };
        ui.reply(seq, Ok(result));
    }
    Ok(())
}
