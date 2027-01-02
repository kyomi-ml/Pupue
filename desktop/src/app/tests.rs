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
#[test]
fn opening_a_clip_shows_its_poster_and_starts_playback_once() {
    let mut a = configured("ru", false);
    a.navigate(Tab::Clips);
    a.clips.data = json!({"items":[{"id":7,"available":true,"title":"Replay","revision":2}]});
    a.clips.posters.insert(7, std::sync::Arc::from("poster"));
    activate(&mut a, "movie.7");
    let layout = frame(&mut a);
    let screen = layout.player.unwrap();
    assert!(
        layout.paint.iter().any(
            |op| matches!(op,Paint::Image(r,img,false) if r.w == screen.w && img.as_ref()=="poster")
        ),
        "player opened on a blank rectangle"
    );
    a.reply(a.seq, Ok(json!({"token":"private"})));
    for _ in 0..2 {
        a.playback(Playback {
            ready: true,
            muted: true,
            ..Default::default()
        });
    }
    assert_eq!(
        a.effects
            .iter()
            .filter(|e| matches!(e, Effect::Player(PlayerAction::Play)))
            .count(),
        1
    );
}
#[test]
fn remove_on_a_protected_card_only_updates_the_library() {
    let mut a = configured("ru", false);
    a.navigate(Tab::Clips);
    a.clips.data = json!({"items":[{"id":7,"available":true,"revision":3,"origin":"import","protected":true}]});
    take_requests(&mut a);
    activate(&mut a, "hide.7");
    assert!(!frame(&mut a).find("hide.7").unwrap().enabled);
    let reqs = take_requests(&mut a);
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        reqs[0]["request"],
        json!({"op":"trash","id":7,"revision":3,"removed":true})
    );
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
            for tab in [
                Tab::Home,
                Tab::Record,
                Tab::Scenes,
                Tab::Clips,
                Tab::Settings,
                Tab::Lab,
            ] {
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
                assert_eq!(
                    tabs.iter().map(|c| c.id.as_str()).collect::<Vec<_>>(),
                    ["page.Home", "page.Clips", "page.Settings"]
                );
                for id in [
                    "page.Record",
                    "page.Scenes",
                    "page.Lab",
                    "header.live",
                    "header.cast",
                    "header.remote",
                    "pref.remote",
                    "home.mix",
                ] {
                    assert!(f.find(id).is_none(), "{lang}: {id}");
                }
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
            assert!(f.find("page.Home").is_none());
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
    activate(&mut a, "page.Home");
    assert_eq!(a.tab(), Tab::Home);
    activate(&mut a, "page.Settings");
    assert!(frame(&mut a).find("pref.showTrigger").is_none());
}
#[test]
fn lab_has_no_dependency_on_an_optional_profile() {
    let mut a = configured("ru", true);
    for i in 0..10 {
        a.advance(130 * i);
        assert!(frame(&mut a).find("pref.lab").is_none());
        activate(&mut a, "page.Settings");
    }
    activate(&mut a, "pref.lab");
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
    a.advance(a.now + 15001);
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
fn closing_a_broadcast_needs_consent_and_waits_for_the_worker() {
    for (state, only) in [("live", false), ("retry", true), ("connecting", true)] {
        let mut a = configured("en", false);
        a.media.state = json!({"revision":4,"active":true,"streamOnly":only,
            "stats":{"broadcast":{"state":state}}});
        activate(&mut a, "frame.0");
        assert_eq!(a.panel(), Some(Panel::Quit));
        assert_eq!(frame(&mut a).find("ok").unwrap().title, "End and exit");
        activate(&mut a, "cancel");
        a.command(do_it("finish"));
        assert!(a.media.sending());
        assert!(a.effects.is_empty());
        a.request_close(false);
        activate(&mut a, "ok");
        a.request_close(false);
        assert!(a.closing && a.panel().is_none());
        let Some(Effect::Request { seq, data }) = a.effect() else {
            panic!("Expected a worker stop request");
        };
        assert_eq!(data["request"], json!({"op":"stop"}));
        assert!(a.effect().is_none());
        a.reply(seq, Ok(json!({"revision":5,"active":true,"pending":true})));
        assert!(a.effect().is_none());
        a.reply(0, Ok(json!({"recording":{"revision":6,"active":false}})));
        assert!(matches!(a.effect(), Some(Effect::Window(WindowOp::Quit))));
    }
}

#[test]
fn a_pending_broadcast_cannot_race_exit() {
    let mut a = configured("en", false);
    a.recording(json!({"op":"broadcast"}));
    let req = take_requests(&mut a).pop().unwrap();
    a.request_close(false);
    assert_eq!(a.panel(), Some(Panel::Quit));
    assert!(!frame(&mut a).find("ok").unwrap().enabled);
    a.command(do_it("finish"));
    assert!(a.effect().is_none());
    a.reply(
        n(&req["seq"]),
        Ok(json!({"revision":2,"active":true,"streamOnly":true})),
    );
    assert!(frame(&mut a).find("ok").unwrap().enabled);
    activate(&mut a, "ok");
    let stop = take_requests(&mut a).pop().unwrap();
    a.reply(n(&stop["seq"]), Err("Worker busy".into()));
    assert!(!a.closing);
    a.request_close(false);
    assert_eq!(a.panel(), Some(Panel::Quit));
    assert!(frame(&mut a).find("ok").unwrap().enabled);
}

#[test]
fn minimize_and_hide_preserve_the_stream_and_forced_shutdown_still_exits() {
    let mut a = configured("ru", false);
    a.live = true;
    a.media.state = json!({"revision":2,"active":true,"stats":{"broadcast":{"state":"live"}}});
    activate(&mut a, "frame.1");
    assert!(matches!(
        a.effect(),
        Some(Effect::Window(WindowOp::Minimize))
    ));
    activate(&mut a, "frame.0");
    assert!(matches!(a.effect(), Some(Effect::Window(WindowOp::Hide))));
    a.set_visible(false);
    a.set_visible(true);
    assert!(a.media.sending() && a.panel().is_none() && !a.closing);
    assert!(a.effect().is_none());
    a.request_close(true);
    assert!(matches!(a.effect(), Some(Effect::Window(WindowOp::Quit))));
}

#[test]
fn scene_panel_side_is_saved_without_changing_the_scene_or_live_output() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = configured(lang, false);
        a.tab = Tab::Scenes;
        a.media.state =
            json!({"active":true,"scene":"Live","stats":{"broadcast":{"state":"live"}}});
        a.scenes.doc = json!({"revision":8,"active":{"name":"Set","selected":1,
            "scenes":[{"id":1,"name":"Draft","layers":[]}]}});
        let original = a.scenes.doc.clone();
        for left in [false, true] {
            for (w, h, dpi) in [(710, 460, 96), (888, 576, 96), (1332, 864, 144)] {
                let f = a.layout(w, h, dpi);
                let pane = f.find("ico.sc.position").unwrap();
                let image = f.find("sc.preview").unwrap().rect;
                let add = f.find("ico.sc.add").unwrap().rect;
                let mixer = f.find("ico.sc.mixer").unwrap().rect;
                let live = f.find("ico.sc.live").unwrap().rect;
                assert!(f.find("sc.book").unwrap().rect.right() < mixer.x);
                assert!(mixer.right() < live.x && live.right() < f.find("sc.stop").unwrap().rect.x);
                assert!(pane.rect.right() < f.find("ico.sc.grid").unwrap().rect.x);
                assert!(if left {
                    add.right() < image.x
                } else {
                    pane.rect.x > image.right()
                });
                assert_eq!(
                    pane.title,
                    a.t(if left {
                        "scene.positionRight"
                    } else {
                        "scene.positionLeft"
                    })
                );
            }
            for (id, panel) in [
                ("ico.sc.mixer", Panel::Mixer),
                ("ico.sc.live", Panel::Custom("live.setup")),
            ] {
                activate(&mut a, id);
                assert_eq!(a.panel(), Some(panel));
                a.command(Command::Back);
                assert_eq!(a.tab, Tab::Scenes);
            }
            activate(&mut a, "ico.sc.position");
            let sent = take_requests(&mut a);
            assert_eq!(sent.len(), 1);
            assert_eq!(sent[0]["action"], "preferences");
            assert_eq!(sent[0]["prefs"]["sceneLayersLeft"], !left);
            if left {
                a.reply(n(&sent[0]["seq"]), Err("Disk full".into()));
            } else {
                a.reply(n(&sent[0]["seq"]), Ok(sent[0]["prefs"].clone()));
            }
            assert_eq!(a.prefs["sceneLayersLeft"], true);
            assert_eq!(a.scenes.doc, original);
            assert!(a.media.sending());
        }
    }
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
    activate(&mut a, "page.Settings");
    activate(&mut a, "pref.rules");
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
    for mode in ["cameraOnly", "streamOnly"] {
        a.media.state[mode] = json!(true);
        assert!(!available(&mut a));
        a.media.state[mode] = json!(false);
    }
    a.media.state["source"] = Value::Null;
    a.media.state["scene"] = json!("Standalone");
    a.media.state["replay"] = json!({"seconds":60,"also_record":false});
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
            let name = &f.find("page.Home").unwrap().title;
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
    json!({"id":id,"revision":rev,"undo":rev>0,"redo":false,"starts":[0,1800],"duration":4800,
        "speech":[true,true],"caption_limit":1000,"project":{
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
fn editor_auto_captions_require_selected_track_and_support_retry() {
    let mut a = open_editor("ru");
    take_requests(&mut a);
    a.command(choose("edit.autoStart", 0));
    a.show(Panel::EditCaptions);
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "cut.auto.1");
    let req = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        req["request"]["command"],
        json!({
            "kind":"transcribe","id":12,"revision":1,"index":0,"track":1
        })
    );
    let state = json!({"auto":true,"token":42,"state":"running","owner":12,"revision":1});
    a.reply(n(&req["seq"]), Ok(json!({"render":state})));
    assert!(a.editor.transcribing());
    activate(&mut a, "cut.auto.stop");
    let cancel = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        cancel["request"]["command"],
        json!({"kind":"cancel_transcription","token":42})
    );
    a.reply(n(&cancel["seq"]), Ok(json!({"render":state})));
    a.reply(
        0,
        Ok(
            json!({"render":{"auto":true,"state":"transcribed","notice":"edit.autoCanceled",
        "owner":12,"revision":1,"token":42}}),
        ),
    );
    assert!(!a.editor.running());
    assert_eq!(a.editor.doc["revision"], 1);
    activate(&mut a, "cut.auto.0");
    let retry = take_requests(&mut a).pop().unwrap();
    assert_eq!(retry["request"]["command"]["track"], 0);
    a.reply(
        n(&retry["seq"]),
        Ok(json!({"render":{"auto":true,"state":"running","owner":12,"revision":1,"token":43}})),
    );
    a.reply(
        0,
        Ok(
            json!({"render":{"auto":true,"state":"transcribed","notice":"edit.autoDone",
        "owner":12,"revision":1,"token":43}}),
        ),
    );
    let refresh = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        refresh["request"]["command"],
        json!({"kind":"open","id":12})
    );
    a.reply(n(&refresh["seq"]), Ok(demo_project(12, 2)));
    assert_eq!(a.editor.doc["revision"], 2);
    a.editor.doc["project"]["parts"][0]["settings"]["freeze"] = json!(200);
    assert!(!a.editor.speech_available());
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

#[test]
fn scenes_open_inert_and_submit_once_against_the_inspected_revision() {
    fn state(revision: u64, layers: Value, armed: bool) -> Value {
        let selected = armed.then_some("Default");
        json!({"stage":{"active":{"id":1,"name":"Silune","selected":2,"scenes":[{"id":2,"name":"Default","layers":layers}],
         "sources":[{"name":"Card","id":3,"media":{"kind":"color","rgb":0x112233}}]},"revision":revision},
         "recording":{"revision":2+revision+u64::from(armed),"active":false,"scene":selected}})
    }
    let mut a = configured("ru", false);
    a.command(Command::Page(Tab::Scenes));
    let list = take_requests(&mut a);
    assert_eq!(list.len(), 1);
    assert_eq!(
        list[0]["request"],
        json!({"op":"scenes","command":{"kind":"inspect"}})
    );
    assert!(!frame(&mut a).find("sc.book").unwrap().enabled);
    a.reply(n(&list[0]["seq"]), Ok(state(4, json!([]), false)));
    assert!(take_requests(&mut a).is_empty());
    assert!(!frame(&mut a).find("sc.arm").unwrap().enabled);
    activate(&mut a, "sc.empty");
    assert_eq!(a.panel(), Some(Panel::Custom("scene.add")));
    activate(&mut a, "sc.add.color");
    a.fields.insert("scene.name".into(), "Card".into());
    a.fields.insert("scene.rgb".into(), "#112233".into());
    activate(&mut a, "sc.apply");
    a.command(do_it("scene.apply"));
    let changes = take_requests(&mut a);
    assert_eq!(changes.len(), 1);
    assert_eq!(
        changes[0]["request"]["command"],
        json!({"kind":"change","revision":4,
        "edit":{"kind":"add","name":"Card","media":{"kind":"color","rgb":0x112233}}})
    );
    let layers = json!([{"id":4,"item":{"id":3,"kind":"source"},"pose":{"opacity":100}}]);
    a.reply(n(&changes[0]["seq"]), Ok(state(5, layers.clone(), false)));
    assert_eq!(a.scenes.selected, 4);
    assert_eq!(a.panel(), None);
    activate(&mut a, "sc.preview");
    let preview = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        preview["request"],
        json!({"op":"scene_preview","revision":5})
    );
    a.reply(
        n(&preview["seq"]),
        Ok(json!({"revision":4,"image":"outdated"})),
    );
    assert!(a.scenes.image.is_none());
    activate(&mut a, "sc.arm");
    let req = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        req["request"]["command"],
        json!({"kind":"arm","revision":5})
    );
    a.reply(n(&req["seq"]), Ok(state(5, layers, true)));
    assert!(frame(&mut a).find("sc.record").unwrap().enabled);
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "sc.record");
    let start = take_requests(&mut a);
    assert_eq!(start.len(), 1);
    assert_eq!(start[0]["request"]["op"], "start");
}

#[test]
fn filters_keep_channel_identity_and_use_named_sidechains() {
    let mut a = configured("en", false);
    let list=["Application","Microphone"].map(|name| json!({"input":"application","assigned":1,
        "settings":{"name":name,"volume":0.83,"delay_ms":46,"mono":true,"mute":false,"monitor":false}}));
    a.media.state["mixer"]["channels"] = json!(list);
    a.command(choose("rec.channel", 0));
    a.command(choose("rec.busPage", 1));
    activate(&mut a, "dsp.limit");
    activate(&mut a, "dsp.compress");
    a.fields.insert("dsp.ratio".to_owned(), "5".to_owned());
    a.command(choose("rec.busPage", 2));
    activate(&mut a, "dsp.source.1");
    activate(&mut a, "mix.apply");
    let r = take_requests(&mut a).pop().unwrap();
    let x = &r["request"]["settings"];
    assert_eq!(r["request"]["op"], "channel");
    assert_eq!(x["name"], "Application");
    assert_eq!(x["filters"]["sidechain"], "Microphone");
    assert_eq!(x["filters"]["ratio"], 5);
    assert_eq!(x["filters"]["limit"], true);
    assert_eq!(x["filters"]["compress"], true);
    assert_eq!(x["mono"], true);
    assert_eq!(x["volume"], 0.83);
    assert_eq!(x["delay_ms"], 46);
}
#[test]
fn recording_scene_opens_a_draft_and_take_is_an_explicit_command() {
    let mut a = configured("ru", false);
    let live = json!({"revision":4,"active":true,"scene":"Old","started":true,"liveId":3,
        "video":{"width":1080,"height":1920},"liveRevision":7,"previewKey":9,"stats":{"paused":false}});
    a.reply(0, Ok(json!({"recording":live})));
    a.command(Command::Page(Tab::Scenes));
    let req = take_requests(&mut a).pop().unwrap();
    a.reply(n(&req["seq"]),Ok(json!({"recording":live,"stage":{"revision":7,
        "active":{"name":"Silune","selected":5,"sources":[{"name":"Card","id":3,"media":{"kind":"color","rgb":0}}],
        "scenes":[{"id":5,"name":"Next","layers":[{"id":4,"item":{"id":3,"kind":"source"},"pose":{"opacity":100}}]}]}}})));
    activate(&mut a, "sc.preview");
    let preview = take_requests(&mut a).pop().unwrap();
    a.reply(
        n(&preview["seq"]),
        Ok(json!({"revision":7,"id":5,"canvas":[1080,1920],"key":9,"image":"draft"})),
    );
    let image = |a: &mut App| {
        frame(a).paint.iter().find_map(|p| match p {
            Paint::Image(rect, pixels, _) if pixels.as_ref() == "draft" => Some(*rect),
            _ => None,
        })
    };
    let picture = image(&mut a).unwrap();
    assert!((picture.w / picture.h - 9. / 16.).abs() < 0.001);
    a.command(Command::Page(Tab::Home));
    assert!(image(&mut a).is_none());
    a.media.state["liveId"] = json!(5);
    a.media.state["liveRevision"] = json!(6);
    assert!(image(&mut a).is_none());
    a.media.state["liveRevision"] = json!(7);
    assert!(image(&mut a).is_some());
    a.media.state["previewKey"] = json!(10);
    assert!(image(&mut a).is_none());
    a.media.state = live.clone();
    a.command(Command::Page(Tab::Scenes));
    let requests = take_requests(&mut a);
    let inspect = requests
        .iter()
        .find(|r| r["request"]["op"] == "scenes")
        .unwrap();
    a.reply(
        n(&inspect["seq"]),
        Ok(json!({"recording":live,"stage":a.scenes.doc})),
    );
    activate(&mut a, "sc.take");
    assert_eq!(a.panel(), Some(Panel::Custom("scene.mix")));
    assert!(take_requests(&mut a).is_empty());
    assert_eq!(a.media.state["scene"], "Old");
    a.command(choose("scene.kind", "slide"));
    a.fields
        .insert("scene.duration".to_owned(), "425".to_owned());
    activate(&mut a, "sc.transfer");
    let request = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        request["request"]["command"],
        json!({"kind":"take","revision":7,"fx":{"kind":"slide","ms":425,"cue":500,"path":null}})
    );
    assert_eq!(a.media.state["scene"], "Old");
    a.reply(n(&request["seq"]), Ok(json!({"recording": {
        "revision":5,"active":true,"scene":"Old","started":true,"cameraOnly":true,"taking":true,"pending":true
    },"stage":a.scenes.doc})));
    activate(&mut a, "sc.stop");
    assert_eq!(take_requests(&mut a)[0]["request"]["op"], "stop");
}

fn stream_form(lang: &str) -> App {
    let mut a = configured(lang, false);
    a.media.state["source"] = json!({"key":34,"label":"Local test card"});
    a.media.state["liveGuard"] = json!([1, 1, 1, 0, 1]);
    a.command(Command::Page(Tab::Record));
    activate(&mut a, "live.open");
    a
}
#[test]
fn stream_key_is_redacted_and_confirmation_is_one_shot() {
    let mut a = stream_form("en");
    let secret = "private-fake-стрим";
    activate(&mut a, "live.key");
    for unit in secret.encode_utf16() {
        let f = frame(&mut a);
        a.character(&f, unit);
    }
    assert_eq!(a.field("live.key"), secret);
    let f = frame(&mut a);
    let key = f.find("live.key").unwrap();
    assert!(a.key(&f, 65, 2, false));
    assert!(a.key(&f, 67, 2, false));
    assert!(a.key(&f, 88, 2, false));
    assert!(a.effects.iter().all(|e| !matches!(e, Effect::Clipboard(_))));
    assert_eq!(a.field("live.key"), secret);
    assert_eq!(
        key.edit(),
        Some("•".repeat(secret.chars().count()).as_str())
    );
    assert!(!format!("{:?}", f.controls).contains(secret));
    activate(&mut a, "live.review");
    assert_eq!(a.panel(), Some(Panel::Custom("live.review")));
    assert!(!take_requests(&mut a)
        .iter()
        .any(|d| d["request"]["op"] == "broadcast"));
    activate(&mut a, "live.go");
    a.command(do_it("live.go"));
    assert!(a
        .waiting
        .values()
        .all(|p| !p.request.to_string().contains(secret)));
    let mut sent = 0;
    while let Some(e) = a.effect() {
        assert!(!format!("{e:?}").contains(secret));
        if let Effect::Request { seq, data } = e {
            if data["request"]["op"] == "broadcast" {
                assert_eq!(data["request"]["target"]["key"], secret);
                sent += 1;
                a.reply(seq, Ok(json!({"revision":3,"active":true,"pending":true})));
            }
        }
    }
    assert_eq!(sent, 1);
    assert!(a.field("live.key").is_empty());
    assert!(a.panel().is_none());
}
#[test]
fn changing_service_or_source_requires_fresh_consent() {
    let mut a = stream_form("ru");
    let f = frame(&mut a);
    a.field_set(f.find("live.key").unwrap(), "private_fake");
    activate(&mut a, "live.service.1");
    assert!(a.field("live.key").is_empty());
    assert!(a.field("live.address").contains("youtube"));
    a.field_set(f.find("live.key").unwrap(), "other_fixture");
    activate(&mut a, "live.review");
    a.media.state["liveGuard"][0] = json!(2);
    assert!(!frame(&mut a).find("live.go").unwrap().enabled);
    a.command(do_it("live.go"));
    assert!(!take_requests(&mut a)
        .iter()
        .any(|d| d["request"]["op"] == "broadcast"));
    a.command(Command::Page(Tab::Home));
    assert!(a.field("live.key").is_empty());
}

#[test]
fn legacy_scene_shortcut_survives_edits_without_becoming_a_visible_action() {
    let mut a = configured("ru", false);
    let legacy = json!({"command":"scene","scene":60,"key":118,"modifiers":3,"gesture":"hold","hold_ms":500,"seconds":null});
    a.media.state["bindings"] = json!([legacy]);
    a.command(Command::Show(Panel::Keys));
    assert!(frame(&mut a).find("key.gesture.1").is_none());
    activate(&mut a, "add.key");
    assert!(frame(&mut a).find("key.scene").is_none());
    assert_eq!(a.panel(), Some(Panel::Keys));
    activate(&mut a, "key.gesture.1");
    assert_eq!(a.media.shortcuts[1]["hold_ms"], 500);
    activate(&mut a, "bind");
    let saved = take_requests(&mut a).pop().unwrap();
    assert_eq!(saved["request"]["bindings"][0], legacy);
    let b = &saved["request"]["bindings"][1];
    assert_eq!(b["command"], "clip");
    assert_eq!(b["gesture"], "hold");
    assert_eq!(b["seconds"], Value::Null);
}

#[test]
fn websocket_password_and_permissions_are_session_only() {
    let mut a = configured("ru", false);
    a.command(Command::Page(Tab::Settings));
    assert!(frame(&mut a).find("pref.remote").is_none());
    a.command(Command::Show(Panel::Custom("remote.setup")));
    let f = frame(&mut a);
    let secret = "qa-password-for-remote-test";
    assert!(!f.find("remote.start").unwrap().enabled);
    a.field_set(f.find("remote.secret").unwrap(), secret);
    activate(&mut a, "remote.record");
    activate(&mut a, "remote.start");
    let sent = take_requests(&mut a).pop().unwrap();
    assert_eq!(sent["request"]["config"]["password"], secret);
    assert_eq!(sent["request"]["config"]["record"], true);
    assert_eq!(sent["request"]["config"]["scenes"], false);
    assert!(a.waiting.values().all(|c| c.request.is_null()));
    let response = json!({"revision":4,"remote":{"port":4455,"record":true}});
    a.reply(n(&sent["seq"]), Ok(response));
    assert!(a.field("remote.secret").is_empty());
    assert!(!a.prefs.to_string().contains(secret));
    assert!(!frame(&mut a).find("remote.record").unwrap().enabled);
    activate(&mut a, "remote.stop");
    let sent = take_requests(&mut a).pop().unwrap();
    assert!(sent["request"]["config"].is_null());
    a.reply(n(&sent["seq"]), Ok(json!({"revision":5})));
    assert!(a.field("remote.secret").is_empty());
    assert!(!a.media.grants.record);
}

#[test]
fn obs_import_requires_an_explicit_review_in_the_current_sheet() {
    let mut a = configured("ru", false);
    a.command(Command::Page(Tab::Scenes));
    let inspect = take_requests(&mut a).pop().unwrap();
    let mut v = json!({"stage":{"revision":3,"active":{"id":1,"name":"Silune","selected":2,"scenes":[{"id":2,"name":"01","layers":[]}]},
    "collections":[{"id":1,"name":"Silune"}]},"recording":{"revision":2,"active":false}});
    a.reply(n(&inspect["seq"]), Ok(v.clone()));
    activate(&mut a, "sc.book");
    activate(&mut a, "sc.obs");
    assert!(!frame(&mut a).find("sc.readObs").unwrap().enabled);
    let path = "D:\\demo\\test.json";
    a.fields
        .insert("scene.obsFile".into(), format!("\"{path}\""));
    activate(&mut a, "sc.readObs");
    let read = take_requests(&mut a).pop().unwrap();
    assert_eq!(
        read["request"]["command"],
        json!({"kind":"read_obs","revision":3,"path":path})
    );
    v["import"] = json!({"token":7,"report":{"scenes":2,"sources":1,"layers":1,"reconnect":1,"skipped":2,"reasons":["audio","missing"]}});
    a.reply(n(&read["seq"]), Ok(v.clone()));
    assert_eq!(a.panel(), Some(Panel::Custom("scene.obsReport")));
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "sc.applyObs");
    a.command(do_it("scene.applyObs"));
    let reqs = take_requests(&mut a);
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        reqs[0]["request"]["command"],
        json!({"kind":"apply_obs","token":7,"revision":3})
    );
    v["stage"]["revision"] = json!(4);
    a.reply(n(&reqs[0]["seq"]), Ok(v));
    assert!(a.panel().is_none());
    assert!(a.scenes.import.is_null() && a.field("scene.obsFile").is_empty());
}

#[test]
fn filter_import_is_a_draft_until_effects_are_applied() {
    let mut a = configured("en", false);
    a.command(Command::Page(Tab::Scenes));
    let inspect = take_requests(&mut a).pop().unwrap();
    let v = json!({"stage":{"revision":3,"active":{"id":1,"name":"Silune","selected":2,"scenes":[{"id":2,"name":"01","layers":[{"id":4,"item":{"id":3,"kind":"source"},"pose":{"opacity":100}}]}],
        "sources":[{"name":"Card","id":3,"media":{"kind":"color","rgb":0x112233}}]}},"recording":{"revision":2,"active":false}});
    a.reply(n(&inspect["seq"]), Ok(v));
    a.command(do_it("scene.effects"));
    a.command(choose("scene.section", 3));
    a.fields
        .insert("scene.recipe".into(), "D:/test.json".into());
    activate(&mut a, "sc.compile");
    assert!(!frame(&mut a).find("sc.fx.ok").unwrap().enabled);
    let reqs = take_requests(&mut a);
    assert_eq!(reqs.len(), 1);
    assert_eq!(
        reqs[0]["request"],
        json!({"op":"build_filter","path":"D:/test.json","revision":3})
    );
    let fake = json!({"name":"Silver","pixels":"fixture"});
    a.reply(n(&reqs[0]["seq"]), Ok(json!({"revision":3,"grade":fake})));
    assert!(a.field("scene.recipe").is_empty());
    assert_eq!(a.scenes.draft["grade"], fake);
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "sc.fx.ok");
    let apply = take_requests(&mut a).pop().unwrap();
    let e = &apply["request"]["command"]["edit"];
    assert_eq!(e["pose"]["effects"]["grade"], fake);
    assert!(e["pose"]["effects"]["lut"].is_null());
    assert_eq!(e["id"], 4);
}

fn camera_request(a: &mut App, op: &str) -> (u64, Value) {
    let mut requests = std::iter::from_fn(|| a.effect()).filter_map(|e| match e {
        Effect::Request { seq, data } => Some((seq, data)),
        _ => None,
    });
    let (seq, data) = requests.next().expect("camera request");
    assert_eq!(data["action"], "recording");
    assert_eq!(data["request"]["op"], op);
    assert!(requests.next().is_none(), "unexpected additional command");
    (seq, data["request"].clone())
}

fn camera_form(lang: &str, installed: bool) -> App {
    let mut a = configured(lang, false);
    a.media.state["source"] = json!({"key":34,"label":"Local test card"});
    a.media.state["liveGuard"] = json!([1, 1, 1, 0, 1]);
    a.command(Command::Page(Tab::Record));
    activate(&mut a, "cast.open");
    let (seq, _) = camera_request(&mut a, "camera_component");
    a.reply(
        seq,
        Ok(json!({"component":{"supported":true,"bundled":true,"installed":installed}})),
    );
    a
}

#[test]
fn camera_install_and_remove_are_separate_one_shot_decisions() {
    for install in [true, false] {
        let mut a = camera_form("en", !install);
        let id = if install {
            "cast.install"
        } else {
            "cast.remove"
        };
        activate(&mut a, id);
        assert!(take_requests(&mut a).is_empty());
        activate(&mut a, "cast.back");
        a.command(do_it("cast.confirm"));
        assert!(take_requests(&mut a).is_empty());
        activate(&mut a, id);
        activate(&mut a, "cast.confirm");
        a.command(do_it("cast.confirm"));
        let (seq, req) = camera_request(&mut a, "camera_setup");
        assert_eq!(req["install"], install);
        assert_eq!(req["guard"], a.media.state["liveGuard"]);
        a.reply(
            seq,
            Ok(json!({"component":{"supported":true,"installed":install,"bundled":true}})),
        );
        assert_eq!(a.panel(), Some(Panel::Custom("cast.panel")));
        assert!(frame(&mut a)
            .find(if install { "cast.on" } else { "cast.install" })
            .is_some());
        assert!(!a.media.sharing());
        assert!(take_requests(&mut a).is_empty());
    }
}

#[test]
fn camera_requires_current_consent_and_can_stop_independently() {
    let mut a = camera_form("ru", true);
    activate(&mut a, "cast.on");
    assert!(take_requests(&mut a).is_empty());
    a.media.state["liveGuard"][0] = json!(2);
    assert!(!frame(&mut a).find("cast.confirm").unwrap().enabled);
    a.command(do_it("cast.confirm"));
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "cast.back");
    a.media.state["active"] = json!(true);
    a.media.state["started"] = json!(true);
    a.media.state["stats"] = json!({"paused":true});
    assert!(!frame(&mut a).find("cast.on").unwrap().enabled);
    a.media.state["stats"]["paused"] = json!(false);
    a.media.state["rules"] = json!({"active":42});
    assert!(!frame(&mut a).find("cast.on").unwrap().enabled);
    a.media.state["rules"]["active"] = Value::Null;
    activate(&mut a, "cast.on");
    activate(&mut a, "cast.confirm");
    a.command(do_it("cast.confirm"));
    let (seq, req) = camera_request(&mut a, "camera_output");
    assert_eq!(
        req,
        json!({"op":"camera_output","enabled":true,"guard":[2,1,1,0,1]})
    );
    a.reply(seq,Ok(json!({"revision":2,"active":true,"started":true,"stats":{"virtual_camera":"sending","broadcast":{"state":"live"}}})));
    a.command(Command::Page(Tab::Record));
    assert_eq!(a.media.label(), "rec.stop");
    assert_eq!(a.media.camera_title(), "cast.sending");
    assert!(frame(&mut a).find("header.cast").is_none());
    a.command(Command::Show(Panel::Custom("cast.panel")));
    let (status, _) = camera_request(&mut a, "camera_component");
    // A component status probe cannot block a request to stop sharing.
    activate(&mut a, "cast.off");
    a.command(do_it("cast.off"));
    let (stop, req) = camera_request(&mut a, "camera_output");
    assert_eq!(req, json!({"op":"camera_output","enabled":false}));
    a.reply(stop,Ok(json!({"revision":3,"active":true,"started":true,"stats":{"broadcast":{"state":"live"}}})));
    a.reply(
        status,
        Ok(json!({"component":{"supported":true,"installed":true}})),
    );
    assert!(a.media.sending() && !a.media.sharing());
    a.command(Command::Back);
    let f = frame(&mut a);
    assert!(f.find("header.cast").is_none());
    assert!(f.find("header.live").is_none());
}

#[test]
fn hidden_tools_stay_out_of_search_and_header_even_in_a_legacy_camera_session() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = camera_form(lang, true);
        a.command(Command::Back);
        a.search = a.t("cast.panel").to_owned();
        assert!(!a
            .search_entries()
            .iter()
            .any(|(_, _, cmd)| matches!(cmd, Command::Show(Panel::Custom("cast.panel")))));
        a.command(Command::Page(Tab::Home));
        a.media.state = json!({"revision":2,"active":true,"started":true,"cameraOnly":true,"remote":{"connected":true},"liveGuard":[1,1,1,0,2],"replay":{"seconds":120},"stats":{"virtual_camera":"ready"}});
        assert_eq!(a.media.length(), 0);
        assert_eq!(a.media.label(), "cast.off");
        assert!(!a.media.can_publish());
        for (w, h, dpi) in [(710, 460, 96), (888, 576, 96), (1332, 864, 144)] {
            let f = a.layout(w, h, dpi);
            for id in [
                "header.cast",
                "header.remote",
                "header.live",
                "rec.pause",
                "buffer.0",
                "live.open",
                "cast.stop",
            ] {
                assert!(f.find(id).is_none());
            }
            assert!(f.find("rec.primary").unwrap().enabled);
        }
        assert!(take_requests(&mut a).iter().all(|r| r["action"] == "clips"));
        activate(&mut a, "rec.primary");
        assert_eq!(camera_request(&mut a, "camera_output").1["enabled"], false);
    }
}

#[test]
fn camera_cannot_install_without_support_or_share_during_lab() {
    let mut a = camera_form("en", false);
    for (supported, bundled) in [(false, true), (true, false)] {
        a.media.camera.info = json!({"supported":supported,"installed":false,"bundled":bundled});
        let f = frame(&mut a);
        assert!(f.find("cast.install").is_none());
        a.command(do_it("cast.install"));
        a.command(do_it("cast.confirm"));
        assert!(take_requests(&mut a).is_empty());
    }
    a.media.camera.info = json!({"supported":true,"installed":true,"bundled":true});
    for field in ["lab", "photo"] {
        a.media.state["active"] = json!(true);
        a.media.state["started"] = json!(true);
        a.media.state[field] = json!(true);
        assert!(!frame(&mut a).find("cast.on").unwrap().enabled);
        a.command(do_it("cast.on"));
        a.command(do_it("cast.confirm"));
        assert!(take_requests(&mut a).is_empty());
        a.media.state[field] = json!(false);
    }
}

#[test]
fn camera_review_ends_on_navigation_and_failure_can_be_retried() {
    let mut a = camera_form("ru", true);
    activate(&mut a, "cast.on");
    a.command(Command::Page(Tab::Record));
    a.command(do_it("cast.confirm"));
    assert!(a.media.camera.guard.is_null());
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "cast.open");
    let (seq, _) = camera_request(&mut a, "camera_component");
    a.reply(seq, Err("fixture unavailable".into()));
    activate(&mut a, "cast.reload");
    let (seq, _) = camera_request(&mut a, "camera_component");
    a.reply(
        seq,
        Ok(json!({"component":{"supported":true,"installed":true}})),
    );
    assert!(frame(&mut a).find("cast.on").unwrap().enabled);
    assert!(take_requests(&mut a).is_empty());
}

#[test]
fn all_camera_only_primary_actions_stop_just_the_camera() {
    for (tab, id) in [
        (Tab::Home, "rec.primary"),
        (Tab::Scenes, "sc.stop"),
        (Tab::Record, "rec.primary"),
    ] {
        let mut a = configured("en", false);
        a.command(Command::Page(tab));
        take_requests(&mut a);
        a.media.state = json!({"revision":2,"active":true,"started":true,"cameraOnly":true,"stats":{"virtual_camera":"lost"}});
        assert_eq!(a.media.camera_title(), "cast.failure");
        activate(&mut a, id);
        assert_eq!(camera_request(&mut a, "camera_output").1["enabled"], false);
        assert!(!frame(&mut a).find(id).unwrap().enabled);
    }
}

#[test]
fn clip_copy_uses_current_revision_and_keeps_detail_edits() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = configured(lang, false);
        a.clips.item =
            json!({"id":23,"revision":7,"file":"Native.MP4","title":"Clip","available":true});
        a.command(Command::Show(Panel::Detail));
        a.fields.insert("meta.title".into(), "Not saved yet".into());
        let f = frame(&mut a);
        for id in ["clip.mkvMp4", "clip.mkvSave"] {
            let c = f.find(id).unwrap();
            assert!(c.enabled && !c.title.starts_with("clip."));
        }
        let button = f.find("clip.mkvSave").unwrap();
        a.activate(button);
        a.activate(button);
        let requests = take_requests(&mut a);
        assert_eq!(requests.len(), 1);
        assert_eq!(
            requests[0]["request"],
            json!({"op":"copy","id":23,"revision":7,"format":"mkv"})
        );
        activate(&mut a, "clip.cancelCopy");
        let cancel = take_requests(&mut a).pop().unwrap();
        assert_eq!(cancel["request"]["op"], "cancel_copy");
        a.reply(n(&cancel["seq"]), Ok(json!({"ok":true})));
        a.reply(n(&requests[0]["seq"]), Ok(json!({"canceled":true})));
        activate(&mut a, "clip.mkvMp4");
        let mp4 = take_requests(&mut a).pop().unwrap();
        assert_eq!(mp4["request"]["format"], "mp4");
        a.reply(n(&mp4["seq"]), Ok(json!({"path":"Copy.mp4"})));
        assert_eq!(a.panel(), Some(Panel::Detail));
        assert_eq!(a.field("meta.title"), "Not saved yet");
        a.clips.item["file"] = json!("Other.mov");
        assert!(frame(&mut a).find("clip.mkvSave").is_none());
    }
}

#[test]
fn remembered_stream_keys_are_never_loaded_into_the_form_or_shared_with_custom_servers() {
    let mut a = stream_form("en");
    a.media.state["savedKeys"] = json!([true, false]);
    assert!(!a.media.stream.save_key && !a.media.stream.use_key);
    activate(&mut a, "live.savedKey");
    assert!(a.media.stream.use_key);
    assert!(frame(&mut a).find("live.key").is_none());
    activate(&mut a, "live.review");
    activate(&mut a, "live.go");
    let requests = take_requests(&mut a);
    let request = requests
        .iter()
        .find(|r| r["request"]["op"] == "broadcast")
        .unwrap();
    assert_eq!(request["request"]["key_mode"], "saved");
    assert_eq!(request["request"]["target"]["key"], "");
    let mut other = stream_form("ru");
    other.media.state["savedKeys"] = json!([true, false]);
    activate(&mut other, "live.savedKey");
    other.command(choose("live.preset", 2));
    assert!(!other.media.stream.use_key);
    assert!(frame(&mut other).find("live.storeKey").is_none());
    assert!(frame(&mut other).find("live.savedKey").is_none());
    assert!(other.live_error().is_some());
}

#[test]
fn desktop_matrix_keyboard_focus_input_and_return() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = configured(lang, false);
        for (w, h, dpi, scale) in [
            (710, 460, 96, 110),
            (1110, 720, 120, 100),
            (1332, 864, 144, 90),
            (1554, 1008, 168, 100),
            (1776, 1152, 192, 110),
        ] {
            a.prefs["scale"] = json!(scale);
            a.command(Command::Page(Tab::Home));
            let f = a.layout(w, h, dpi);
            a.focus_control(f.find("page.Home").unwrap(), false);
            assert!(a.key(&f, 39, 0, false));
            assert_eq!(a.tab(), Tab::Clips);
            assert_eq!(a.focus(), "page.Clips");
            let f = a.layout(w, h, dpi);
            assert!(a.key(&f, 37, 0, false));
            assert_eq!(a.tab(), Tab::Home);
            assert_eq!(a.focus(), "page.Home");
            let f = a.layout(w, h, dpi);
            assert!(a.key(&f, 75, 2, false));
            assert_eq!(a.panel(), Some(Panel::Search));
            assert_eq!(a.focus(), "query");
            let mut f = a.layout(w, h, dpi);
            for unit in "録画 Клипы 🎬".encode_utf16() {
                a.character(&f, unit);
                f = a.layout(w, h, dpi);
            }
            assert_eq!(f.find("query").unwrap().edit(), Some("録画 Клипы 🎬"));
            assert!(a.key(&f, 8, 0, false));
            let f = a.layout(w, h, dpi);
            assert_eq!(f.find("query").unwrap().edit(), Some("録画 Клипы "));
            assert!(a.key(&f, 65, 2, false));
            a.paste(&f, "A\nB\tC");
            let f = a.layout(w, h, dpi);
            assert_eq!(f.find("query").unwrap().edit(), Some("ABC"));
            assert!(a.key(&f, 27, 0, false));
            assert_eq!(a.focus(), "page.Home");
            assert_eq!(a.panel(), None);
            a.command(Command::Show(Panel::Languages));
            let mut f = a.layout(w, h, dpi);
            let order = f
                .controls
                .iter()
                .filter(|c| c.enabled && c.kind != Kind::Note)
                .map(|c| c.id.clone())
                .collect::<Vec<_>>();
            assert_eq!(order.len(), LANGUAGES.len() + 1);
            for id in &order {
                assert!(a.key(&f, 9, 0, false));
                f = a.layout(w, h, dpi);
                assert_eq!(a.focus(), id);
                let r = f.find(id).unwrap().rect;
                assert_eq!(
                    f.hit(r.cx(), r.cy()).map(|c| &c.id),
                    Some(id),
                    "{lang}/{dpi}/{id}"
                );
            }
            assert!(a.key(&f, 9, 0, false));
            assert_eq!(a.focus(), "sheet.back");
            assert!(a.key(&f, 9, 4, false));
            assert_eq!(a.focus(), order.last().unwrap());
            assert!(a.key(&f, 9, 0, false));
            assert!(a.key(&f, 13, 0, false));
            assert_eq!(a.focus(), "page.Home");
            assert_eq!(a.panel(), None);
        }
    }
}

#[test]
fn desktop_matrix_system_reduced_motion_interrupts_a_reversal() {
    let mut a = configured("ru", false);
    for dpi in [96, 120, 144, 168, 192] {
        let w = 888 * dpi / 96;
        let h = 576 * dpi / 96;
        let layout = |a: &mut App| a.layout(w, h, dpi as u32);
        a.accessibility(false, false, false);
        a.command(Command::Page(Tab::Home));
        layout(&mut a);
        a.command(Command::Page(Tab::Clips));
        layout(&mut a);
        a.advance(a.now + 16);
        a.command(Command::Page(Tab::Settings));
        let moving = layout(&mut a);
        assert!(moving.reflection.is_some());
        a.accessibility(true, false, false);
        assert!(!a.motion());
        let stopped = layout(&mut a);
        assert!(stopped.reflection.is_none());
        assert_eq!(a.input.lens.pos, stopped.lens);
        assert_eq!(a.next_delay(), None);
        for tab in [Tab::Clips, Tab::Home, Tab::Settings] {
            a.command(Command::Page(tab));
            let still = layout(&mut a);
            assert!(still.reflection.is_none());
            assert_eq!(a.input.lens.pos, still.lens);
            a.advance(a.now + 1000);
            assert!(!a.is_dirty());
            assert_eq!(a.next_delay(), None);
        }
        a.prefs["still"] = json!(true);
        a.accessibility(false, false, false);
        assert!(!a.motion());
        a.prefs["still"] = json!(false);
        assert!(a.motion());
    }
}

#[test]
fn optional_codec_commit_requires_current_successful_probe() {
    for case in ["pass", "fail", "change", "leave", "recording"] {
        let mut a = configured("ru", false);
        a.media.state["video"]["kbps"] = json!(6000);
        a.command(Command::Page(Tab::Record));
        a.command(Command::Show(Panel::Quality));
        take_requests(&mut a);
        a.command(choose("rec.encoder", "hevc"));
        a.command(do_it("rec.video"));
        let requests = take_requests(&mut a);
        assert_eq!(requests.len(), 1);
        let probe = &requests[0];
        assert_eq!(probe["request"]["op"], "check_codec");
        assert_eq!(probe["request"]["video"]["encoder"], "hevc");
        match case {
            "change" => a.command(choose("rec.encoder", "av1")),
            "leave" => a.command(Command::Page(Tab::Home)),
            "recording" => a.media.state["active"] = json!(true),
            _ => (),
        }
        a.reply(n(&probe["seq"]), Ok(json!({"ok":case!="fail"})));
        let saves: Vec<_> = take_requests(&mut a)
            .into_iter()
            .filter(|req| req["request"]["op"] == "video")
            .collect();
        assert_eq!(saves.len(), usize::from(case == "pass"), "{case}");
        if case == "pass" {
            assert_eq!(saves[0]["request"]["video"], probe["request"]["video"]);
        }
    }
}

#[test]
fn keyboard_messages_before_redraw_use_live_text_and_preserve_password_privacy() {
    let mut a = configured("ru", false);
    let start = frame(&mut a);
    assert!(a.key(&start, 75, 2, false));
    let search = frame(&mut a);
    for unit in "АБ🎬".encode_utf16() {
        a.character(&search, unit);
    }
    assert_eq!(a.search, "АБ🎬");
    assert!(a.key(&search, 37, 0, false));
    assert!(a.key(&search, 8, 0, false));
    a.paste(&search, "вг");
    assert_eq!(a.search, "Авг🎬");
    assert!(a.key(&search, 65, 2, false));
    assert!(a.key(&search, 88, 2, false));
    assert!(matches!(a.effect(), Some(Effect::Clipboard(value)) if value == "Авг🎬"));
    assert!(a.search.is_empty());

    let mut a = stream_form("en");
    activate(&mut a, "live.key");
    let form = frame(&mut a);
    for unit in "test🔒".encode_utf16() {
        a.character(&form, unit);
    }
    assert!(a.key(&form, 8, 0, false));
    assert_eq!(a.field("live.key"), "test");
    assert!(a.key(&form, 65, 2, false));
    assert!(a.key(&form, 88, 2, false));
    assert!(a
        .effects
        .iter()
        .all(|effect| !matches!(effect, Effect::Clipboard(_))));
    a.paste(&form, "fixture");
    assert_eq!(a.field("live.key"), "fixture");
    assert_eq!(
        frame(&mut a).find("live.key").unwrap().edit(),
        Some("•••••••")
    );
}

#[test]
fn rejected_visibility_dismisses_hidden_panels_and_preserves_a_draft() {
    let mut a = configured("ru", false);
    let reveal = |a: &mut App| {
        let start = a.now;
        for i in 1..=10 {
            a.advance(start + i * 120);
            activate(a, "page.Settings");
        }
        activate(a, "pref.showTrigger");
    };
    reveal(&mut a);
    let save = take_requests(&mut a)
        .into_iter()
        .find(|r| r["action"] == "preferences")
        .unwrap();
    activate(&mut a, "page.Extra");
    a.update_extra("gate_button", json!("xbutton1"));
    activate(&mut a, "extra.Diagnostics");
    activate(&mut a, "report");
    let report = take_requests(&mut a)
        .into_iter()
        .find(|r| r["action"] == "bundlePreview")
        .unwrap();
    a.reply(n(&save["seq"]), Err("Unable to save".into()));
    assert!(!a.trigger_visible());
    assert_eq!(a.tab(), Tab::Home);
    assert_eq!(a.panel(), None);
    assert!(frame(&mut a).find("extra.probe").is_none());
    a.reply(n(&report["seq"]), Ok(json!({"files":[]})));
    assert_eq!(a.panel(), None);
    assert!(a.tools.dirty());
    reveal(&mut a);
    assert_eq!(a.tools.values["gate_button"], "xbutton1");
    assert!(!frame(&mut a).find("pref.showTrigger").unwrap().enabled);
}

#[test]
fn offline_update_confirmation_forwards_the_verified_manifest_token() {
    let mut a = configured("en", false);
    activate(&mut a, "page.Settings");
    activate(&mut a, "pref.updates");
    activate(&mut a, "offline");
    let check = take_requests(&mut a).pop().unwrap();
    assert_eq!(check["channel"], "offline");
    assert_eq!(check["op"], "check");
    let verified = json!({"status":"verified", "version":"1.0.1", "token":"manifest-test-id"});
    a.reply(n(&check["seq"]), Ok(verified.clone()));
    activate(&mut a, "stage");
    assert_eq!(a.panel(), Some(Panel::Confirm));
    assert!(take_requests(&mut a).is_empty());
    activate(&mut a, "approve");
    let requests = take_requests(&mut a);
    assert_eq!(requests.len(), 1);
    let stage = &requests[0];
    assert_eq!(stage["action"], "distribution");
    assert_eq!(stage["channel"], "offline");
    assert_eq!(stage["op"], "stage");
    assert_eq!(stage["confirmed"], true);
    assert_eq!(stage["version"], verified["version"]);
    assert_eq!(stage["token"], verified["token"]);
}

#[test]
fn diagnostics_show_product_and_msi_versions_together() {
    let mut a = configured("de", false);
    a.prefs["showTrigger"] = json!(true);
    a.command(Command::Show(Panel::Diagnostics));
    let doctor = take_requests(&mut a)
        .into_iter()
        .find(|r| r["action"] == "doctor")
        .unwrap();
    a.reply(
        n(&doctor["seq"]),
        Ok(json!({"pupue_version":"1.0.0", "windows_version":"8.1.0"})),
    );
    assert!(frame(&mut a).paint.iter().any(|op| matches!(
        op, Paint::Text(_, text, _, _) if text.contains("Silune 1.0.0") && text.contains("MSI 8.1.0")
    )));
}

#[test]
fn automatic_language_follows_windows_after_skipping_the_tour() {
    let mut a = configured("de", false);
    a.first = true;
    a.prefs["lang"] = json!("auto");
    a.command(Command::Show(Panel::Custom("tour")));
    a.command(do_it("tour.skip"));
    let save = take_requests(&mut a)
        .into_iter()
        .find(|r| r["action"] == "preferences")
        .unwrap();
    assert_eq!(save["prefs"]["lang"], "auto");
    assert_eq!(save["prefs"]["onboarded"], true);
    for (system, expected) in [("de", "de"), ("fr", "fr")] {
        let restored = App::with_appearance(false, system, save["prefs"].clone(), false);
        assert_eq!(restored.tr.code, expected);
    }
    let legacy = App::with_appearance(false, "de", json!({"scale":100}), false);
    assert_eq!(legacy.tr.code, "ru");
}

#[test]
fn tray_saves_only_the_same_armed_replay_and_respects_explicit_mute() {
    let mut app = configured("ru", false);
    take_requests(&mut app);
    app.prefs["replayVolume"] = json!(0);
    let first = json!({"revision":812,"active":true,"started":true,"liveGuard":[0,0,9,1,0],"replay":{"seconds":30,"also_record":false},"savedClips":0,"savedReplaysTotal":0,"stats":{"replay_ms":5000}});
    app.accept_media(first.clone());
    assert_eq!(app.capture_badge().1, Some(9));
    let home = frame(&mut app);
    assert!(home
        .find("home.rec.2")
        .unwrap()
        .title
        .contains(app.t("rec.saveNow")));
    app.save_from_tray(8);
    assert!(take_requests(&mut app).is_empty());
    app.save_from_tray(9);
    assert_eq!(
        take_requests(&mut app)[0]["request"],
        json!({"op":"clip","short":false})
    );
    assert_eq!(app.capture_badge().1, None);
    let mut update = first;
    update["revision"] = json!(813);
    update["savedClips"] = json!(1);
    update["savedReplaysTotal"] = json!(1);
    app.accept_media(update.clone());
    assert!(matches!(app.effect(), Some(Effect::SaveNotice(text)) if text == "Повтор сохранён"));
    assert!(!app
        .effects
        .iter()
        .any(|e| matches!(e, Effect::Feedback(Cue::ReplaySaved, _))));
    app.prefs["replayVolume"] = json!(15);
    update["revision"] = json!(814);
    update["savedClips"] = json!(2);
    update["savedReplaysTotal"] = json!(2);
    app.accept_media(update.clone());
    app.accept_media(update);
    assert_eq!(
        app.effects
            .iter()
            .filter(|e| matches!(e, Effect::Feedback(Cue::ReplaySaved, 15)))
            .count(),
        1
    );
}
#[test]
fn confirmed_saves_notify_once_across_sessions_in_every_language() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = configured(lang, false);
        let state = |revision, replays, recordings| json!({"revision":revision, "savedReplaysTotal":replays, "savedRecordingsTotal":recordings});
        // A newly attached window sees existing totals without announcing old files.
        a.accept_media(state(2, 4, 2));
        a.accept_media(json!({"revision":3,"savedClips":1,"status":"Recording saved"}));
        a.accept_media(state(4, 4, 2));
        assert!(a.effect().is_none());
        assert!(a.notice.is_none());

        a.reply(0, Ok(json!({"recording":state(5, 5, 2)})));
        let replay = a.t("rec.replaySaved").to_owned();
        assert_ne!(replay, "rec.replaySaved");
        assert!(matches!(a.effect(), Some(Effect::SaveNotice(text)) if text == replay));
        assert!(a.notice.is_none());
        a.inline_save_notice(replay.clone());
        assert!(matches!(
            a.effect(),
            Some(Effect::Feedback(Cue::ReplaySaved, 10))
        ));
        assert_eq!(a.notice.as_ref().unwrap().0, replay);
        a.accept_media(state(5, 5, 2));
        a.accept_media(state(6, 5, 2));
        a.accept_media(state(4, 6, 3));
        a.accept_media(state(7, 0, 0));
        a.accept_media(state(8, 5, 2));
        assert!(a.effect().is_none());

        a.advance(4000);
        a.set_visible(false);
        a.accept_media(state(9, 5, 3));
        let saved = a.t("rec.recordingSaved").to_owned();
        assert_ne!(saved, "rec.recordingSaved");
        assert!(matches!(a.effect(), Some(Effect::SaveNotice(text)) if text == saved));
        a.inline_save_notice(saved);
        assert!(matches!(
            a.effect(),
            Some(Effect::Feedback(Cue::ReplaySaved, 10))
        ));
        assert!(a.notice.is_none());
        assert!(a.effect().is_none());
    }
}

#[test]
fn save_notices_and_volume_are_independent_and_never_announce_failed_saves() {
    let mut a = configured("en", false);
    a.command(do_it("appearance.open"));
    let panel = frame(&mut a);
    assert_eq!(
        panel.find("pref.saveNotices").unwrap().kind,
        Kind::Switch(true)
    );
    assert_eq!(a.field("replayVolume"), "10");
    activate(&mut a, "pref.saveNotices");
    assert_eq!(take_requests(&mut a)[0]["prefs"]["saveNotices"], false);
    a.accept_media(json!({"revision":2,"savedRecordingsTotal":0,"savedReplaysTotal":0}));
    a.accept_media(json!({"revision":3,"savedRecordingsTotal":1,"savedReplaysTotal":0}));
    assert!(matches!(
        a.effect(),
        Some(Effect::Feedback(Cue::ReplaySaved, 10))
    ));
    assert!(a.effect().is_none() && a.notice.is_none());
    a.field_set(panel.find("replayVolume").unwrap(), "0");
    activate(&mut a, "appearance.apply");
    let saved = take_requests(&mut a);
    assert_eq!(saved[0]["prefs"]["replayVolume"], 0);
    assert_eq!(saved[0]["prefs"]["saveNotices"], false);
    a.accept_media(json!({"revision":4,"savedRecordingsTotal":1,"savedReplaysTotal":1}));
    assert!(a.effect().is_none() && a.notice.is_none());
    a.command(do_it("appearance.open"));
    assert_eq!(a.field("replayVolume"), "0");
    activate(&mut a, "pref.saveNotices");
    assert_eq!(take_requests(&mut a)[0]["prefs"]["saveNotices"], true);
    a.accept_media(json!({"revision":5,"savedRecordingsTotal":1,"savedReplaysTotal":1,"error":true,"savedClips":2,"status":"Error"}));
    assert!(a.effect().is_none());
    assert!(matches!(a.notice, Some((_, true, _))));
    a.accept_media(json!({"revision":6,"savedRecordingsTotal":2,"savedReplaysTotal":1}));
    assert!(matches!(a.effect(), Some(Effect::SaveNotice(msg)) if msg == "Recording saved"));
    a.inline_save_notice("Recording saved".into());
    assert!(a.effect().is_none());
    assert!(matches!(a.notice, Some((_, true, _))));
}

#[test]
fn slow_replay_progress_is_silent_and_success_is_confirmed_only_after_publication() {
    let mut a = configured("ru", false);
    let status = |revision, pending, total| {
        json!({
            "revision":revision,"active":true,"started":true,"replay":{"seconds":120,"also_record":false},
            "stats":{"pending_clips":pending},"savedReplaysTotal":total
        })
    };
    a.set_time(0);
    a.accept_media(status(1, 0, 0));
    a.accept_media(status(2, 1, 0));
    a.set_time(740);
    a.accept_media(status(3, 1, 0));
    assert!(a.effect().is_none());
    a.set_time(780);
    a.accept_media(status(4, 1, 0));
    assert!(
        matches!(a.effect(), Some(Effect::ReplayProgress(Some(text))) if text == a.t("rec.savingClip"))
    );
    a.set_time(2900);
    a.accept_media(status(5, 1, 0));
    assert!(a.effect().is_none());
    a.accept_media(status(6, 0, 1));
    assert!(matches!(a.effect(), Some(Effect::SaveNotice(msg)) if msg == a.t("rec.replaySaved")));
    assert!(matches!(
        a.effect(),
        Some(Effect::Feedback(Cue::ReplaySaved, _))
    ));
    assert!(a.effect().is_none());

    a.accept_media(status(7, 1, 1));
    a.set_time(3900);
    a.accept_media(status(8, 1, 1));
    assert!(matches!(a.effect(), Some(Effect::ReplayProgress(Some(_)))));
    // A failed operation closes the pending indicator without a cue or a checkmark.
    let mut failure = status(9, 0, 1);
    failure["error"] = json!(true);
    a.accept_media(failure);
    assert!(matches!(a.effect(), Some(Effect::ReplayProgress(None))));
    assert!(a.effect().is_none());
    a.prefs["saveNotices"] = json!(false);
    a.accept_media(status(10, 1, 1));
    a.set_time(5900);
    a.accept_media(status(11, 1, 1));
    assert!(a.effect().is_none());
    a.accept_media(status(12, 0, 1));
    a.prefs["saveNotices"] = json!(true);
    a.accept_media(status(13, 1, 1));
    a.set_time(5910);
    a.accept_media(status(14, 0, 2));
    assert!(matches!(a.effect(), Some(Effect::SaveNotice(_))));
    assert!(matches!(
        a.effect(),
        Some(Effect::Feedback(Cue::ReplaySaved, _))
    ));
    assert!(a.effect().is_none());
}

#[test]
fn replay_hint_tracks_the_actual_binding_and_pending_save_across_versions() {
    let mut a = configured("ru", false);
    a.media.state = json!({
        "active":true,"started":true,"liveGuard":[0,0,9,1,0],
        "replay":{"seconds":120,"storage":"ssd","also_record":false},
        "stats":{"elapsed_ms":500000,"replay_ms":120000},
        "bindings":[
            {"command":"clip","key":113,"gesture":"press","hold_ms":0,"seconds":15},
            {"command":"clip","key":120,"gesture":"hold","hold_ms":500,"seconds":null}
        ]
    });
    let has = |frame: &Frame, label: &str| {
        frame
            .paint
            .iter()
            .any(|op| matches!(op, Paint::Text(_, text, ..) if text.contains(label)))
    };
    let f = a.layout(710, 460, 96);
    assert!(has(&f, "Удерживайте F9 500 мс, чтобы сохранить повтор.") && !has(&f, "F2"));
    a.media.state["bindings"][1] = json!({"command":"clip","key":118,"modifiers":2,"gesture":"press","hold_ms":0,"seconds":120});
    let changed = frame(&mut a);
    assert!(has(&changed, "Нажмите Ctrl + F7, чтобы сохранить повтор.") && !has(&changed, "F9"));
    a.media.state["stats"]["pending_clips"] = json!(1);
    let saving = frame(&mut a);
    assert!(has(&saving, a.t("rec.savingClip")));
    assert!(!saving.find("home.rec.2").unwrap().enabled);
    assert_eq!(a.capture_badge().1, None);
    a.media.state["stats"]["pending_clips"] = json!(0);
    a.media.state["stats"]["replay_ms"] = json!(54000);
    let reduced = frame(&mut a);
    assert!(has(&reduced, a.t("rec.shortened")) && has(&reduced, "00:54"));
    assert!(reduced.find("home.rec.2").unwrap().enabled);
    a.media.state["bindingConflict"] = json!(true);
    let conflict = frame(&mut a);
    assert!(has(&conflict, a.t("rec.conflict")) && !has(&conflict, a.t("rec.shortened")));
}

#[test]
fn rolling_buffer_shows_available_time_and_never_covers_a_warning() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = configured(lang, false);
        a.media.state = json!({"active":true,"started":true,"liveGuard":[0,0,9,1,0],
            "replay":{"seconds":120,"also_record":false},"stats":{"elapsed_ms":700000,"replay_ms":121000}});
        let f = a.layout(710, 460, 96);
        let label = a.t("rec.bufferHint");
        assert!(f.find("home.rec.2").unwrap().enabled);
        let has = |frame: &Frame, label: &str| {
            frame
                .paint
                .iter()
                .any(|op| matches!(op, Paint::Text(_, text, ..) if text == label))
        };
        assert!(has(&f, "02:00") && has(&f, label));
        assert!(!has(&f, "02:01 / 02:00"));
        a.media.state["stats"]["paused"] = json!(true);
        a.media.state["stats"]["replay_ms"] = json!(120000);
        let paused = frame(&mut a);
        assert!(has(&paused, "02:00") && !has(&paused, "02:00 / 02:00"));
        assert!(!has(&paused, a.t("rec.bufferHint")));
        a.media.state["stats"]["paused"] = json!(false);
        a.media.state["bindingConflict"] = json!(true);
        let f = frame(&mut a);
        assert!(has(&f, a.t("rec.conflict")) && !has(&f, a.t("rec.bufferHint")));
    }
}

#[test]
fn hiding_the_window_releases_preview_and_poster_cache() {
    let mut app = configured("en", false);
    app.clips.posters.insert(9, std::sync::Arc::from("poster"));
    app.set_visible(false);
    assert!(app.clips.posters.is_empty());
    assert!(app.media.preview.is_none());
    assert!(!app.minimize_to_tray());
}

#[test]
fn normal_routes_are_recording_clips_and_preferences_in_every_locale() {
    for &(lang, _) in &LANGUAGES[1..] {
        let mut a = configured(lang, false);
        for (_, _, cmd) in a.search_entries() {
            assert!(matches!(
                cmd,
                Command::Page(Tab::Home | Tab::Clips | Tab::Settings)
                    | Command::Show(
                        Panel::Sources
                            | Panel::Quality
                            | Panel::Sound
                            | Panel::Replay
                            | Panel::Keys
                            | Panel::Rules
                            | Panel::Folder
                            | Panel::Library
                            | Panel::Import
                            | Panel::Scale
                            | Panel::Languages
                    )
                    | Command::Do("appearance.open", _)
            ));
        }
        for tab in [Tab::Home, Tab::Settings, Tab::Clips] {
            a.command(Command::Page(tab));
            let f = frame(&mut a);
            for id in [
                "pref.lab",
                "pref.remote",
                "page.Scenes",
                "page.Lab",
                "page.Record",
                "home.mix",
                "live.open",
                "cast.open",
                "moments",
                "layers",
                "key.scene",
            ] {
                assert!(f.find(id).is_none(), "{tab:?} {id} {lang}");
            }
            assert_eq!(f.max_scroll, 0., "{tab:?} {lang}");
        }
        activate(&mut a, "page.Settings");
        activate(&mut a, "appearance");
        assert!(frame(&mut a).find("pref.still").is_some());
        a.command(Command::Back);
        activate(&mut a, "page.Home");
        take_requests(&mut a);
        a.media.state["source"] = json!({"key":7, "label":"Test"});
        activate(&mut a, "rec.primary");
        assert_eq!(take_requests(&mut a)[0]["request"]["op"], "start");
        let mut a = configured(lang, false);
        a.media.state = json!({"active":true,"started":true,"stats":{"paused":false}});
        activate(&mut a, "rec.pause");
        assert_eq!(take_requests(&mut a)[0]["request"]["op"], "pause");
        a.media.state["stats"]["paused"] = json!(true);
        assert_eq!(
            frame(&mut a).find("rec.pause").unwrap().title,
            a.t("rec.resume")
        );
    }
}
