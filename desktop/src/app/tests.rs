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
