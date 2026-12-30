//! End-to-end host timing with a private GDI bitmap and a simulated controller.
//! These tests neither sample the user's screen nor open a physical HID device.
use super::{tests::simulated_session, *};

fn config() -> Config {
    let mut cfg = Config::new("unused.json", crate::config::defaults());
    cfg.set("capture_fps", json!(75));
    cfg
}

fn replay(r: &mut Runner<'_>, source: &mut ScreenCapture, visible: bool, blocked_ms: u64) {
    let before = r.now();
    r.capture
        .grab_pattern(source, visible, &mut r.frame_pixels)
        .unwrap();
    // Advance the clock before the actual handler sees the returned pixels.
    r.started -= Duration::from_millis(blocked_ms);
    let ms = (r.now() - before) * 1000.0;
    r.process_frame(before, before, ms, false);
}

#[test]
fn old_positive_is_never_transmitted_after_a_stall() {
    let mut cfg = config();
    let mut source = ScreenCapture::new(&cfg).unwrap();
    let (mut r, board) = simulated_session(&mut cfg);
    board.held(true);
    r.started -= Duration::from_secs(2400);
    replay(&mut r, &mut source, false, 0);
    replay(&mut r, &mut source, true, 1_210);
    assert!(
        !board.colours().contains(&true),
        "a 1210 ms old sample reached the controller"
    );
    replay(&mut r, &mut source, true, 0);
    assert_eq!(board.colours().last(), Some(&true));
    replay(&mut r, &mut source, false, 1500);
    assert_eq!(board.colours().last(), Some(&false));
}

#[test]
fn extended_capture_keeps_edges_in_the_same_tick() {
    cycle(45 * 60, false);
}

#[test]
#[ignore = "45 minutes of real time on an isolated local GDI surface"]
fn realtime_extended_capture() {
    cycle(45 * 60, true);
}

fn cycle(seconds: u32, realtime: bool) {
    let mut cfg = config();
    let mut source = ScreenCapture::new(&cfg).unwrap();
    let (mut r, board) = simulated_session(&mut cfg);
    board.held(true);
    let start = Instant::now();
    let mut peak = [0u128; 3];
    let mut ticks = 0;
    let mut edges = 0;
    let mut last = false;
    let mut longest_gap = Duration::ZERO;
    let mut prev = start;
    let mut progress = 0;
    let mut target = Duration::ZERO;
    loop {
        if target.as_secs() >= seconds as u64 {
            break;
        }
        if realtime {
            if let Some(wait) = target.checked_sub(start.elapsed()) {
                std::thread::sleep(wait);
            }
        } else {
            r.started = Instant::now() - target - Duration::from_secs(1);
        }
        let now = Instant::now();
        longest_gap = longest_gap.max(now - prev);
        prev = now;
        if realtime && now.duration_since(start).as_secs() > progress {
            eprintln!("{}s frames={ticks} onsets={edges} longest_gap_ms={:.2} processing_peak_us={peak:?}",progress,longest_gap.as_secs_f64()*1000.);
            progress += 300;
        }
        r.watchdog.beat();
        r.note_loop_progress(r.now());
        let i = if realtime {
            now.duration_since(start)
        } else {
            target
        };
        target = i + Duration::from_micros(13_512);
        if i.as_secs() >= seconds as u64 {
            break;
        }
        if !r.pacer.take(r.now()) {
            continue;
        }
        let visible = i.subsec_millis() < 80;
        let old = r.presents;
        replay(&mut r, &mut source, visible, 0);
        let epoch = (i.as_secs() * 3 / (seconds as u64)) as usize;
        peak[epoch] = peak[epoch].max(now.elapsed().as_micros());
        if visible && !last {
            assert_eq!(r.presents, old + 1, "delayed onset at {i:?}");
            edges += 1;
        }
        assert_eq!(r.last_present, Some(visible), "stale pixel at {i:?}");
        last = visible;
        ticks += 1;
        r.collect_stats(r.now());
        assert!(r.connected && r.session.armed);
        assert!(!r.watchdog.tripped());
    }
    let frames = board.colours();
    assert_eq!(frames.iter().filter(|v| **v).count(), edges);
    assert!(edges as u32 >= seconds * 99 / 100);
    eprintln!("seconds={seconds} realtime={realtime} frames={ticks} onsets={edges} longest_gap_ms={:.2} peak_us={peak:?}",longest_gap.as_secs_f64()*1000.);
    assert!(longest_gap < Duration::from_secs(1));
    assert!(peak.into_iter().max().unwrap() < 1_000_000);
}

#[test]
fn watchdog_stall_is_distinct_from_a_missing_board_reply() {
    let mut cfg = config();
    let (mut r, _) = simulated_session(&mut cfg);
    r.watchdog.tripped.store(true, Ordering::SeqCst);
    r.handle_watchdog_trip();
    let snapshot = r.report_snapshot(r.now());
    assert_eq!(snapshot["frame_health"]["watchdog"]["stalled"], true);
    assert!(!snapshot["session"]
        .as_str()
        .unwrap()
        .contains("тайм-аут платы"));
    assert_eq!(r.observation_code(), Some("stall"));
    assert!(!r.session.armed && !r.session.running);
}

#[test]
fn cold_start_and_long_sessions_reject_the_same_expired_positive() {
    let mut cfg = config();
    let mut source = ScreenCapture::new(&cfg).unwrap();
    let (mut r, board) = simulated_session(&mut cfg);
    for elapsed in [0, 2400, 2900] {
        r.started -= Duration::from_secs(elapsed);
        for ms in [101, 500, 1210, 1990] {
            replay(&mut r, &mut source, true, 0);
            assert_eq!(board.colours().last(), Some(&true));
            replay(&mut r, &mut source, true, ms);
            assert_eq!(
                board.colours().last(),
                Some(&false),
                "{ms}ms at {elapsed} s"
            );
            let total = r.presents;
            replay(&mut r, &mut source, true, ms);
            assert_eq!(total, r.presents);
        }
    }
}

#[test]
fn restarting_only_the_host_keeps_the_same_board_and_requires_a_fresh_sample() {
    let mut cfg = config();
    let mut source = ScreenCapture::new(&cfg).unwrap();
    let (mut r, board) = simulated_session(&mut cfg);
    board.held(true);
    for advance in [0, 40 * 60] {
        r.started -= Duration::from_secs(advance);
        replay(&mut r, &mut source, false, 0);
        let before = board.colours().len();
        replay(&mut r, &mut source, true, 0);
        assert_eq!(&board.colours()[before..], &[true]);
    }
    replay(&mut r, &mut source, true, 1500);
    assert_eq!(board.colours().last(), Some(&false));
    r.close_link();
    assert_eq!(r.stop_confirmed, Some(true));
    drop(r);
    assert!(!board.armed());
    board.held(false);

    let capture = ScreenCapture::new(&cfg).unwrap();
    let mut r = Runner::new(
        &mut cfg,
        TerminalPanel::open_headless(),
        capture,
        None,
        false,
        false,
    );
    let link = board.new_host();
    assert!(link.connect());
    assert!(link.handshake().ok);
    assert!(hidlink::confirm_stop(&link));
    r.link = Some(Arc::new(link));
    r.connected = true;
    r.started -= Duration::from_secs(1);
    assert!(r.push_policy(true));
    r.session.mark_armed();
    assert!(board.armed());
    r.note_loop_progress(r.now());
    r.collect_stats(r.now());
    r.collect_stats(r.now());
    assert!(r.last_stats.is_some());
    board.held(true);
    replay(&mut r, &mut source, false, 0);
    let before = board.colours().len();
    replay(&mut r, &mut source, true, 1500);
    assert!(!board.colours()[before..].contains(&true));
    let before = board.colours().len();
    replay(&mut r, &mut source, true, 0);
    assert_eq!(&board.colours()[before..], &[true]);
    r.close_link();
    assert_eq!(r.stop_confirmed, Some(true));
    assert!(!board.armed());
}
