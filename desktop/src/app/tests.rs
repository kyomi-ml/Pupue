use super::*;
use crate::locale::LANGUAGES;
use std::collections::HashSet;
fn configured(lang: &str, broken: bool) -> App {
    let mut a = App::new(false, lang);
    while let Some(effect) = a.effect() {
        let Effect::Request { seq, data } = effect else {
            panic!("Unexpected startup effect")
        };
        let answer = match s(&data["action"]) {
            "init" => json!({"controllerUnavailable":broken,"prefs":{"lang":lang,"scale":100},
                "values":{"gate_button":"xbutton2"},"version":env!("CARGO_PKG_VERSION"),"monitors":[{"index":1,"width":1920,"height":1080}]}),
            "recording" => {
                assert_eq!(data["request"]["op"], "inspect");
                json!({"revision":1,"active":false,"bindings":[],"video":{"width":1280,"height":720,"fps":60},"mixer":{"channels":[],"outputs":[]}})
            }
            "clips" => json!({"items":[],"total":0}),
            other => panic!("Unexpected startup command {other}"),
        };
        a.reply(seq, Ok(answer));
    }
    a
}
fn frame(a: &mut App) -> Frame {
    a.layout(888, 576, 96)
}
fn activate(a: &mut App, id: &str) {
    let f = frame(a);
    let c = f.find(id).unwrap_or_else(|| panic!("Missing {id}"));
    assert!(c.enabled, "{id}");
    a.activate(c);
}
fn take_requests(a: &mut App) -> Vec<Value> {
    let mut requests = vec![];
    while let Some(item) = a.effect() {
        if let Effect::Request { data, .. } = item {
            requests.push(data);
        }
    }
    requests
}
#[test]
fn language_scale_sheets_and_focusable_controls() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = configured(lang, false);
        for (w, h, dpi, scale) in [
            (710, 460, 96, 110),
            (888, 576, 96, 100),
            (1332, 864, 144, 90),
            (1920, 1080, 192, 110),
        ] {
            a.prefs["scale"] = json!(scale);
            for tab in [Tab::Home, Tab::Record, Tab::Clips, Tab::Settings, Tab::Lab] {
                a.command(Command::Page(tab));
                let f = a.layout(w, h, dpi);
                let mut ids = HashSet::new();
                for c in &f.controls {
                    assert!(
                        ids.insert(c.id.as_str()),
                        "duplicate {:?} {} {}",
                        tab,
                        lang,
                        c.id
                    );
                    assert!(
                        c.rect.w > 0. && c.rect.h > 0. && c.rect.right().is_finite(),
                        "Invalid rectangle {:?} {}",
                        tab,
                        c.id
                    );
                    assert!(
                        !c.title.trim().is_empty(),
                        "No accessibility label {:?} {lang} {}",
                        tab,
                        c.id
                    );
                }
                let tabs = f
                    .controls
                    .iter()
                    .filter(|c| matches!(c.kind, Kind::Tab(_)))
                    .collect::<Vec<_>>();
                assert_eq!(tabs.len(), 5);
                assert!(f.find("page.Extra").is_none());
                for pair in tabs.windows(2) {
                    assert!(pair[0].rect.right() <= pair[1].rect.x + 0.01);
                }
                assert!(tabs.last().unwrap().rect.right() <= f.w);
            }
        }
        for p in [
            Panel::Mixer,
            Panel::Replay,
            Panel::Sources,
            Panel::Quality,
            Panel::Keys,
            Panel::Moments,
            Panel::Overlays,
            Panel::GameSetup,
            Panel::Rules,
            Panel::Folder,
            Panel::Filters,
            Panel::Search,
            Panel::Languages,
            Panel::Scale,
        ] {
            a.command(Command::Show(p));
            let f = frame(&mut a);
            assert!(f.find("page.Record").is_none());
            assert!(f.find("sheet.back").is_some());
            a.key(&f, 27, 0, false);
            assert_eq!(a.panel(), None);
        }
    }
}
#[test]
fn developer_gesture_does_not_open_a_device() {
    let mut a = configured("ru", false);
    for p in [
        Panel::Pixel,
        Panel::Draft,
        Panel::Profiles,
        Panel::Diagnostics,
        Panel::Vault,
    ] {
        a.command(Command::Show(p));
        assert_eq!(a.panel(), None);
    }
    a.command(Command::Page(Tab::Extra));
    assert_eq!(a.tab(), Tab::Home);
    assert!(!a
        .search_entries()
        .iter()
        .any(|(_, v, _)| v.contains("Триггер")));
    for i in 0..9 {
        a.advance(i * 130);
        activate(&mut a, "page.Settings");
    }
    assert!(frame(&mut a).find("pref.showTrigger").is_none());
    a.advance(1100);
    activate(&mut a, "page.Settings");
    assert!(!a.trigger_visible());
    activate(&mut a, "pref.showTrigger");
    assert!(a.trigger_visible());
    assert_eq!(a.prefs["startTrigger"], false);
    let requests = take_requests(&mut a);
    assert!(requests
        .iter()
        .all(|v| matches!(s(&v["action"]), "workspaceLoad" | "preferences")));
    for req in requests
        .into_iter()
        .filter(|r| r["action"] == "preferences")
    {
        a.reply(n(&req["seq"]), Ok(req["prefs"].clone()));
    }
    activate(&mut a, "pref.showTrigger");
    assert!(!a.trigger_visible());
    activate(&mut a, "page.Record");
    assert_eq!(a.tab(), Tab::Record);
    activate(&mut a, "page.Settings");
    assert!(frame(&mut a).find("pref.showTrigger").is_none());
}
#[test]
fn lab_has_no_dependency_on_an_optional_profile() {
    let mut a = configured("ru", true);
    activate(&mut a, "page.Lab");
    assert!(frame(&mut a).find("lab.video").unwrap().enabled);
    a.command(do_it("lab.screen"));
    assert_eq!(a.panel(), Some(Panel::Display));
    a.tools.display = true;
    for i in 1..=12 {
        let f = frame(&mut a);
        a.button(&f, 400., 250., 0, 0, false);
        assert_eq!(a.tools.pattern, i % 12);
        assert!(a.tools.display);
    }
    let f = frame(&mut a);
    a.key(&f, 27, 0, false);
    assert!(!a.tools.display);
    a.command(do_it("lab.start"));
    assert!(a.lab_active());
    a.advance(15001);
    assert!(!a.lab_active());
    assert_eq!(a.tools.report["conditions"]["ended"], "timeout");
    let requests = take_requests(&mut a);
    assert!(requests
        .iter()
        .all(|v| matches!(s(&v["action"]), "labLoad" | "monitors" | "labRestore")));
}
#[test]
fn late_playback_lease_is_revoked_without_opening_a_player() {
    let mut a = configured("en", false);
    a.clips.item = json!({"id":9,"title":"demo"});
    a.command(Command::Show(Panel::Player));
    let req = take_requests(&mut a).pop().unwrap();
    assert_eq!(req["request"]["op"], "play");
    a.command(Command::Back);
    a.reply(n(&req["seq"]), Ok(json!({"token":"only-this-clip"})));
    assert!(a
        .effects
        .iter()
        .all(|e| !matches!(e, Effect::Player(PlayerAction::Open(_)))));
    assert!(take_requests(&mut a)
        .iter()
        .any(|r| r["request"]["op"] == "close" && r["request"]["token"] == "only-this-clip"));
}
#[test]
fn stale_media_snapshots_cannot_stop_a_newer_recording() {
    let mut a = configured("en", true);
    for (revision, active) in [(4, true), (2, false), (4, false)] {
        a.reply(
            0,
            Ok(json!({"recording":{"revision":revision,"active":active}})),
        );
    }
    assert!(a.media.active());
    a.request_close(false);
    assert_eq!(a.panel(), Some(Panel::Quit));
    a.command(Command::Back);
    assert!(a.media.active());
}

#[test]
fn cold_frame_and_interrupted_motion_keep_user_preferences() {
    let mut a = App::with_appearance(
        false,
        "ru",
        json!({"lang":"de","scale":90,"showTrigger":true,"startTrigger":false}),
        false,
    );
    assert_eq!(a.tr.code, "de");
    let first = frame(&mut a);
    assert!(first.find("page.Extra").is_some());
    assert!(first.reflection.is_none());
    a.command(Command::Page(Tab::Settings));
    assert!(frame(&mut a).reflection.is_some());
    a.prefs["pauseWave"] = json!(true);
    assert!(frame(&mut a).reflection.is_none());
    a.prefs["pauseWave"] = json!(false);
    a.accessibility(true, false, false);
    assert!(frame(&mut a).reflection.is_none());
    assert_eq!(a.next_delay(), None);
}

#[test]
fn draft_clear_is_ordered_after_an_in_flight_autosave() {
    for late_edit in [false, true] {
        let mut a = configured("ru", false);
        a.prefs["showTrigger"] = json!(true);
        a.update_extra("gate_button", json!("xbutton1"));
        a.command(do_it("apply"));
        let save = take_requests(&mut a).remove(0);
        assert_eq!(save["action"], "save");
        a.advance(460);
        let write = take_requests(&mut a).remove(0);
        assert_eq!(write["record"]["edits"]["gate_button"], "xbutton1");
        if late_edit {
            a.update_extra("gate_button", json!("xbutton2"));
        }
        a.reply(
            n(&save["seq"]),
            Ok(json!({"values":{"gate_button":"xbutton1"}})),
        );
        let actions = take_requests(&mut a);
        assert_eq!(
            actions.len(),
            1,
            "profile completion must supersede the queued draft"
        );
        assert_eq!(actions[0]["action"], "workspaceSave");
        if late_edit {
            assert_eq!(
                actions[0]["record"],
                json!({"base":{"gate_button":"xbutton1"},"edits":{"gate_button":"xbutton2"}})
            );
        } else {
            assert!(actions[0]["record"].is_null());
        }
    }
}

#[test]
fn draft_recovery_only_prompts_for_unapplied_edits() {
    let mut a = configured("ru", false);
    a.prefs["showTrigger"] = json!(true);
    for (saved, proposed, panel) in [
        ("xbutton1", "xbutton2", None),
        ("xbutton2", "xbutton1", Some(Panel::Draft)),
    ] {
        a.start_tools();
        let load = take_requests(&mut a).remove(0);
        a.reply(
            n(&load["seq"]),
            Ok(json!({"base":{"gate_button":saved},"edits":{"gate_button":proposed}})),
        );
        assert_eq!(a.panel(), panel);
    }
}

#[test]
fn app_rules_require_consent_and_the_original_selected_window() {
    let mut a = configured("ru", false);
    a.media.state["rules"] = json!({"valid":true,"items":[]});
    a.command(Command::Page(Tab::Record));
    activate(&mut a, "rules");
    assert!(frame(&mut a).find("rule.add").is_none());
    a.media.state["source"] = json!({"key":7,"window":true,"label":"Demo"});
    activate(&mut a, "rule.add");
    assert!(!frame(&mut a).find("rule.apply").unwrap().enabled);
    let name = frame(&mut a).find("rule.name").unwrap().clone();
    a.field_set(&name, " Demo ");
    let payload = a.rule_payload().unwrap();
    assert_eq!(payload["choices"]["enabled"], false);
    assert_eq!(payload["choices"]["audio"], false);
    assert_eq!(payload["choices"]["away"], 0);
    activate(&mut a, "rule.auto");
    activate(&mut a, "rule.close");
    a.media.state["source"]["key"] = json!(8);
    assert!(a.rule_payload().is_none());
    a.media.state["source"]["key"] = json!(7);
    activate(&mut a, "rule.apply");
    let r = take_requests(&mut a)
        .into_iter()
        .find(|r| r["request"]["op"] == "add_rule")
        .unwrap();
    assert_eq!(
        r["request"],
        json!({"op":"add_rule","source":7,"choices":{"name":"Demo","delay":2,"enabled":true,"audio":false,"away":10}})
    );
    assert!(a.rule_payload().is_none());
    let mut data = a.media.state.clone();
    data["revision"] = json!(2);
    data["rules"]["items"] = json!([{"id":15,"app":"demo.exe","choices":r["request"]["choices"]}]);
    a.reply(n(&r["seq"]), Ok(data));
    assert_eq!(a.panel(), Some(Panel::Rules));
    activate(&mut a, "rule.edit.15");
    assert_eq!(
        a.rule_payload().unwrap()["choices"],
        r["request"]["choices"]
    );
    a.command(Command::Back);
    activate(&mut a, "rule.remove.15");
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "rule.delete");
    assert_eq!(
        take_requests(&mut a)[0]["request"],
        json!({"op":"delete_rule","id":15})
    );
}

#[test]
fn camera_and_key_layers_require_explicit_selection_for_the_current_source() {
    let mut a = configured("ru", false);
    a.command(Command::Page(Tab::Record));
    activate(&mut a, "layers");
    assert!(frame(&mut a).find("layers.choose").is_some());
    assert!(frame(&mut a).find("camera.list").is_none());
    a.command(Command::Back);
    a.media.state["source"] = json!({"key":2,"window":false,"label":"Screen"});
    activate(&mut a, "layers");
    assert!(!frame(&mut a).find("layers.keys").unwrap().enabled);
    a.command(Command::Back);
    a.media.state["source"] = json!({"key":3,"window":true,"label":"Demo"});
    activate(&mut a, "layers");
    activate(&mut a, "layers.keys");
    assert!(take_requests(&mut a)
        .iter()
        .all(|q| q["request"]["op"] != "cameras"));
    activate(&mut a, "camera.list");
    let list = take_requests(&mut a).remove(0);
    assert_eq!(list["request"]["op"], "cameras");
    a.reply(
        n(&list["seq"]),
        Ok(json!({"items":[{"token":4,"selected":false,"name":"Fixture"}]})),
    );
    assert!(a.media.layers["camera"].is_null());
    activate(&mut a, "camera.4");
    a.media.state["source"]["key"] = json!(4);
    assert!(frame(&mut a).find("layers.apply").is_none());
    a.media.state["source"]["key"] = json!(3);
    activate(&mut a, "layers.apply");
    let apply = take_requests(&mut a).remove(0);
    assert_eq!(
        apply["request"],
        json!({"op":"overlay","keys":true,"left":false,"source":3,"camera":4})
    );
}

#[test]
fn speech_is_off_by_default_and_cannot_start_during_pause_or_saving() {
    let mut a = configured("ru", false);
    a.command(Command::Page(Tab::Record));
    activate(&mut a, "moments");
    let available = |a: &mut App| frame(a).find("voice.permission").unwrap().enabled;
    assert!(!available(&mut a));
    a.media.state["active"] = json!(true);
    a.media.state["started"] = json!(true);
    a.media.state["stats"] = json!({"paused":true});
    assert!(!available(&mut a));
    a.media.state["stats"]["paused"] = json!(false);
    a.media.state["pending"] = json!(true);
    assert!(!available(&mut a));
    a.media.state["pending"] = json!(false);
    assert!(available(&mut a));
    assert!(take_requests(&mut a)
        .iter()
        .all(|q| q["request"]["op"] != "speech"));
    let phrase = frame(&mut a).find("voice.phrase").unwrap().clone();
    a.field_set(&phrase, "один");
    assert!(!available(&mut a));
    a.field_set(&phrase, " сделать клип ");
    activate(&mut a, "voice.permission");
    assert!(!available(&mut a));
    let req = take_requests(&mut a).remove(0);
    assert_eq!(
        req["request"],
        json!({"op":"speech","phrase":"сделать клип"})
    );
}

#[test]
fn recording_status_and_time_follow_every_tab_without_moving_navigation() {
    let mut a = configured("ru", false);
    let initial = frame(&mut a);
    let nav = |frame: &Frame| {
        frame
            .controls
            .iter()
            .filter(|c| matches!(c.kind, Kind::Tab(_)))
            .map(|c| (c.rect.x, c.rect.w))
            .collect::<Vec<_>>()
    };
    let positions = nav(&initial);
    a.media.state["active"] = json!(true);
    a.media.state["started"] = json!(true);
    a.media.state["stats"] = json!({"elapsed_ms":3_665_000});
    for tab in [Tab::Clips, Tab::Settings, Tab::Lab, Tab::Home, Tab::Record] {
        a.command(Command::Page(tab));
        for (paused, buffer, key) in [
            (false, false, "rec.recording"),
            (false, true, "rec.buffering"),
            (true, true, "rec.pause"),
        ] {
            a.media.state["stats"]["paused"] = json!(paused);
            a.media.state["replay"] = json!({"also_record":!buffer});
            let f = frame(&mut a);
            assert_eq!(nav(&f), positions);
            let name = &f.find("page.Record").unwrap().title;
            assert!(name.starts_with(a.t(key)) && name.ends_with("01:01:05"));
        }
    }
}

#[test]
fn explicit_resume_is_only_available_after_the_session_owner_says_it_is_safe() {
    let mut a = configured("ru", false);
    a.live = true;
    a.prefs["showTrigger"] = json!(true);
    a.command(Command::Page(Tab::Extra));
    for (paused, allowed) in [(true, false), (false, false), (false, true)] {
        a.tools.state = json!({"checked":true,"connected":true,"paused":paused,
            "canResume":allowed,"connection":42,"observation":"timeout"});
        assert_eq!(frame(&mut a).find("extra.resume").unwrap().enabled, allowed);
    }
    take_requests(&mut a);
    activate(&mut a, "extra.resume");
    assert_eq!(a.panel(), Some(Panel::Confirm));
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "approve");
    let requests = take_requests(&mut a);
    assert_eq!(requests.len(), 1);
    assert_eq!(requests[0]["action"], "resumeSession");
    assert_eq!(requests[0]["connection"], 42);
    assert_eq!(requests[0]["confirmed"], true);
}

#[test]
fn latency_sheets_distinguish_an_old_host_stall_and_a_running_session() {
    let mut a = configured("ru", false);
    a.live = true;
    a.prefs["showTrigger"] = json!(true);
    a.command(Command::Page(Tab::Extra));
    a.tools.state = json!({"checked":true,"connected":true,"fps":74.0,
        "timing":{"host_timing":{"windows":[{"start_s":2400,"expired":2,"onset_write":{"mean_ms":4.3,"max_ms":8.0}}]}}});
    a.tools.sessions = json!({"sessions":[{"id":"test","frame_health":{"host_stalled":true}}]});
    a.show(Panel::Diagnostics);
    activate(&mut a, "response.live");
    assert_eq!(a.panel(), Some(Panel::Custom("response")));
    assert!(a.tools.info.is_null());
    activate(&mut a, "sheet.back");
    assert_eq!(a.panel(), Some(Panel::Diagnostics));
    a.scroll = 190.;
    activate(&mut a, "response.0");
    assert_eq!(a.panel(), Some(Panel::Custom("response")));
    assert_eq!(a.tools.info["host_stalled"], true);
    frame(&mut a);
}

fn demo_project(id: u64, rev: u64) -> Value {
    json!({"id":id,"revision":rev,"undo":rev>0,"redo":false,"starts":[0,1800],"duration":4800,"project":{
        "output":{"shape":"landscape","side":720,"fps":30,"encoder":"software"},"captions":[],
        "parts":(0..2).map(|i|json!({"source":{"id":i+1,"duration":3900,"title":"Test","labels":["Mix","Mic"],"tracks":2},
        "settings":{"start":100,"end":if i==0{1900}else{3100},"speed":100,"zoom":100,"fit":true,"freeze":0,"x":0,"y":0,
            "title":"","gain":[100,0,0,0,0,0],"look":"natural","join":"cut","blend":300}})).collect::<Vec<_>>()
    }})
}

fn open_editor(lang: &str) -> App {
    let mut a = configured(lang, false);
    a.command(choose("edit.open", 12));
    let req = take_requests(&mut a).pop().unwrap();
    assert_eq!(req["request"]["command"], json!({"kind":"open","id":12}));
    a.reply(n(&req["seq"]), Ok(demo_project(12, 1)));
    assert_eq!(a.panel(), Some(Panel::Editor));
    a
}
#[test]
fn editor_only_displays_requested_frame_and_seeks_to_precise_frame_boundaries() {
    let mut a = open_editor("ru");
    let first = take_requests(&mut a).pop().unwrap();
    assert_eq!(first["request"]["op"], "edit_preview");
    activate(&mut a, "cut.step.next");
    assert_eq!(a.editor.position, 34);
    for _ in 1..30 {
        activate(&mut a, "cut.step.next");
    }
    assert_eq!(a.editor.position, 1000);
    activate(&mut a, "cut.step.back");
    assert_eq!(a.editor.position, 967);
    let f = frame(&mut a);
    let t = f.find("edit.position").unwrap().rect;
    a.button(&f, t.x + 5., t.cy(), 0, 0, true);
    for i in 0..15 {
        a.mouse_move(&f, t.cx() + i as f32, t.cy(), i * 10);
    }
    a.button(&f, t.cx(), t.cy(), 0, 0, false);
    assert_eq!(a.editor.position, 2400);
    assert!(take_requests(&mut a).is_empty());
    a.reply(
        n(&first["seq"]),
        Ok(json!({"id":12,"revision":1,"at":0,"image":"outdated"})),
    );
    assert!(a.editor.image.is_none());
    a.advance(1100);
    let current = take_requests(&mut a).pop().unwrap();
    assert_eq!(current["request"]["at"], 2400);
    a.reply(
        n(&current["seq"]),
        Ok(json!({"id":12,"revision":1,"at":2400,"image":"current"})),
    );
    assert_eq!(a.editor.image.as_deref(), Some("current"));
    assert_eq!(a.editor.selected, 1);
    activate(&mut a, "cut.split");
    let split = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        split["request"]["command"],
        json!({"kind":"modify","id":12,"revision":1,"change":{"kind":"split","index":1,"at":700}})
    );
    a.command(Command::Back);
    a.reply(n(&split["seq"]), Ok(demo_project(12, 2)));
    assert!(a.editor.doc.is_null());
    assert_eq!(a.panel(), None);
}
#[test]
fn editor_settings_apply_once_and_respect_failed_saves() {
    let mut a = open_editor("en");
    take_requests(&mut a);
    activate(&mut a, "cut.tool.0");
    a.fields.insert("cut.start".into(), "4000".into());
    activate(&mut a, "cut.apply");
    assert!(take_requests(&mut a).is_empty());
    assert_eq!(a.panel(), Some(Panel::EditPart));
    a.fields.insert("cut.start".into(), "500".into());
    activate(&mut a, "cut.section.3");
    a.fields.insert("cut.audio0".into(), "0".into());
    a.fields.insert("cut.audio1".into(), "85".into());
    activate(&mut a, "cut.apply");
    assert!(!frame(&mut a).find("cut.apply").unwrap().enabled);
    let save = take_requests(&mut a).pop().unwrap();
    let settings = &save["request"]["command"]["change"]["settings"];
    assert_eq!(settings["start"], 500);
    assert_eq!(settings["gain"], json!([0, 85, 0, 0, 0, 0]));
    a.reply(n(&save["seq"]), Err("offline".to_owned()));
    assert_eq!(a.panel(), Some(Panel::EditPart));
    assert_eq!(a.field("cut.audio1"), "85");
    activate(&mut a, "sheet.back");
    activate(&mut a, "cut.tool.2");
    activate(&mut a, "cut.shape.1");
    activate(&mut a, "cut.out.apply");
    let output = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        output["request"]["command"]["change"]["output"]["shape"],
        "portrait"
    );
    a.reply(n(&output["seq"]), Ok(demo_project(12, 2)));
    assert_eq!(a.panel(), Some(Panel::Editor));
}
#[test]
fn a_new_render_uses_its_own_token_and_playback_preserves_the_original() {
    let mut a = open_editor("fr");
    a.clips.item = json!({"id":12,"title":"Original"});
    take_requests(&mut a);
    activate(&mut a, "cut.export");
    let open = take_requests(&mut a).pop().unwrap();
    let status =
        json!({"render":{"state":"running","owner":12,"revision":1,"token":891,"progress":55}});
    a.reply(n(&open["seq"]), Ok(status.clone()));
    activate(&mut a, "cut.cancel");
    let cancel = take_requests(&mut a).pop().unwrap();
    assert_eq!(cancel["request"]["command"]["token"], 891);
    a.reply(n(&cancel["seq"]), Ok(status.clone()));
    a.reply(
        0,
        Ok(json!({"render":{"token":891,"state":"saved","owner":12,"revision":1,"id":18}})),
    );
    a.reply(0, Ok(status));
    assert!(!a.editor.running());
    activate(&mut a, "cut.result");
    assert_eq!(a.panel(), Some(Panel::Player));
    assert_eq!(take_requests(&mut a).pop().unwrap()["request"]["id"], 18);
    activate(&mut a, "sheet.back");
    assert_eq!(a.clips.item["id"], 12);
    assert_eq!(a.panel(), Some(Panel::Editor));
}
#[test]
fn all_editor_sheets_have_stable_labels_on_a_small_window() {
    for (lang, _) in LANGUAGES {
        let mut a = open_editor(lang);
        for p in [
            Panel::Editor,
            Panel::EditPart,
            Panel::EditOutput,
            Panel::EditCaptions,
            Panel::EditCaption,
            Panel::EditSources,
        ] {
            if p != Panel::Editor {
                a.show(p);
            }
            for d in [96, 120, 144] {
                let f = a.layout(804 * d / 96, 536 * d / 96, d as u32);
                let mut ids = HashSet::new();
                for c in f.controls {
                    assert!(ids.insert(c.id.clone()), "Duplicate {} {p:?}", c.id);
                    assert!(
                        !c.title.is_empty() && !c.title.starts_with("edit."),
                        "{} / {lang}",
                        c.title
                    );
                    assert!(
                        c.rect.x >= 0. && c.rect.w > 0. && c.rect.right() <= f.w,
                        "{p:?} / {lang} / {}",
                        c.id
                    );
                }
            }
            if p != Panel::Editor {
                a.leave_panel();
            }
        }
    }
}
