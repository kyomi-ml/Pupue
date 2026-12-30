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

/// Sample aggregate CPU occupation only. No process names or window titles.
fn system_time() -> (u64, u64) {
    use windows_sys::Win32::{Foundation::FILETIME, System::Threading::GetSystemTimes};
    let (mut idle, mut kernel, mut user) = (
        FILETIME::default(),
        FILETIME::default(),
        FILETIME::default(),
    );
    // SAFETY: all three FILETIMEs remain exclusively writable for this call.
    assert_ne!(
        unsafe { GetSystemTimes(&mut idle, &mut kernel, &mut user) },
        0
    );
    let ticks = |t: FILETIME| u64::from(t.dwHighDateTime) << 32 | u64::from(t.dwLowDateTime);
    (ticks(idle), ticks(kernel) + ticks(user))
}

#[test]
#[ignore = "45 minutes using the production wait loop on a private bitmap"]
fn wall_time_with_real_deadlines() {
    let mut cfg = config();
    let mut source = ScreenCapture::new(&cfg).unwrap();
    let (mut r, board) = simulated_session(&mut cfg);
    board.held(true);
    let start = Instant::now();
    let mut last = start;
    let mut current = system_time();
    let mut last_time = start;
    let mut report = 60u64;
    let mut previous_edges = 0;
    let mut edges = 0u64;
    let mut rise_max_us = 0;
    let mut expired = 0;
    let mut hist = Vec::<u128>::with_capacity(4800);
    let mut typical = [0u64; 4];
    let mut worst = [0u128; 4];
    let mut samples = [0u64; 4];
    let mut gaps = 0;
    let mut busy = [0f64; 4];
    let mut count = 0u64;
    let mut last_visible = false;
    let mut per_second_gap = 0;
    let _timer = wintimer::begin(1);
    while start.elapsed().as_secs() < 2700 {
        r.watchdog.beat();
        let now = r.now();
        r.note_loop_progress(now);
        let due = r.pacer.take(now);
        if due {
            let time = Instant::now();
            let at = time - start;
            let gap = (time - last).as_micros();
            last = time;
            hist.push(gap);
            per_second_gap = per_second_gap.max(gap);
            let visible = at.subsec_millis() < 80;
            let prior = r.presents;
            let old_expired = r.timing.expired;
            replay(&mut r, &mut source, visible, 0);
            let fresh = old_expired == r.timing.expired;
            if fresh && visible && !last_visible {
                assert_eq!(r.presents, prior + 1);
                edges += 1;
                rise_max_us = rise_max_us
                    .max((start.elapsed() - Duration::from_secs(at.as_secs())).as_micros());
            }
            if !fresh {
                expired += 1;
                assert_eq!(prior, r.presents);
            }
            last_visible = fresh && visible;
            count += 1;
            if time - last_time >= Duration::from_secs(1) {
                let a = system_time();
                let load = 1. - (a.0 - current.0) as f64 / ((a.1 - current.1).max(1) as f64);
                let bin = if load < 0.25 {
                    0
                } else if load < 0.50 {
                    1
                } else if load < 0.75 {
                    2
                } else {
                    3
                };
                samples[bin] += 1;
                busy[bin] += load;
                worst[bin] = worst[bin].max(per_second_gap);
                if per_second_gap > 80_000 {
                    gaps += 1;
                    typical[bin] += 1;
                }
                current = a;
                last_time = time;
                per_second_gap = 0;
                board.clear_fixture_log();
            }
            if at.as_secs() >= report || at.as_secs() >= 2699 && report == 2700 {
                let process = crate::performance::sample().unwrap();
                hist.sort_unstable();
                let mut means = [0u32; 4];
                for b in 0..4 {
                    means[b] = (busy[b] * 100. / samples[b].max(1) as f64).round() as u32;
                }
                eprintln!("{}s frames={count} edges={edges} recent={} gap_p50_us={} gap_p99_us={} peak_us={} peak_onset_us={rise_max_us} expired={expired} slow_seconds={gaps} handles={} private_kib={} cpu_bins={means:?} seconds={samples:?} over80={typical:?} peak_by_cpu={worst:?}",
                     at.as_secs(),edges-previous_edges,hist[hist.len()/2],hist[hist.len()*99/100],hist.last().unwrap(),process.handles,process.private_bytes/1024);
                hist.clear();
                previous_edges = edges;
                report += 60;
                rise_max_us = 0;
            }
        }
        let now = r.now();
        r.collect_stats(now);
        r.send_noise(now);
        assert!(r.connected && r.session.armed);
        wintimer::wait_seconds(r.pacer.sleep_delay(r.now(), 0.002, due));
    }
    if _timer {
        wintimer::end();
    }
    assert!(edges >= 2673, "missed more than 1 percent of appearances");
    eprintln!("finished frames={count} edges={edges} expired={expired} slow_seconds={gaps}");
}

/// A second wall-clock pass isolates the cost of the timer, the status
/// exchange and the capture. No file I/O or progress formatting in this loop.
#[test]
#[ignore = "15 minute isolated wall clock pass at the normal armed priority"]
fn phase_probe_with_production_priority() {
    let mut cfg = config();
    let mut source = ScreenCapture::new(&cfg).unwrap();
    let (mut r, board) = simulated_session(&mut cfg);
    board.held(true);
    let timer = wintimer::begin(1);
    let priority = r.priority.raise_for_trigger();
    let start = Instant::now();
    let mut previous = start;
    let mut phases = [0u128; 6];
    let mut samples = Vec::with_capacity(128);
    let mut edges = 0u32;
    let mut overdue = 0;
    let mut last = false;
    let mut frames = 0u64;
    let mut last_frame = start;
    let mut worst = 0;
    let mut check = |i: usize| {
        let now = Instant::now();
        let delta = (now - previous).as_micros();
        previous = now;
        phases[i] = phases[i].max(delta);
        if delta > 65_000 && samples.len() < 128 {
            samples.push(((now - start).as_millis(), i, delta));
        }
    };
    let seconds = if std::env::var_os("SILUNE_QA_EXTENDED").is_some() {
        2700
    } else {
        900
    };
    let mut checkpoints = [(0u64, 0u32, 0u128); 9];
    let mut interval_peak = 0;
    while start.elapsed().as_secs() < seconds {
        r.watchdog.beat();
        let now = r.now();
        r.note_loop_progress(now);
        let due = r.pacer.take(now);
        check(0);
        if due {
            let at = Instant::now();
            let gap = (at - last_frame).as_micros();
            last_frame = at;
            worst = worst.max(gap);
            let period = (at - start).as_secs() as usize / 300;
            if period != 0 && checkpoints[period.min(9) - 1].0 == 0 {
                checkpoints[period.min(9) - 1] = (frames, edges, interval_peak);
                interval_peak = 0;
            }
            interval_peak = interval_peak.max(gap);
            frames += 1;
            let visible = (at - start).subsec_millis() < 80;
            let before = r.now();
            r.capture
                .grab_pattern(&mut source, visible, &mut r.frame_pixels)
                .unwrap();
            check(1);
            let expired = r.timing.expired;
            let old = r.presents;
            r.process_frame(before, before, (r.now() - before) * 1000.0, false);
            let fresh = r.timing.expired == expired;
            if fresh && visible && !last {
                assert_eq!(r.presents, old + 1);
                edges += 1;
            }
            if !fresh {
                assert_eq!(r.presents, old);
                overdue += 1;
            }
            last = visible && fresh;
            check(2);
        }
        let now = r.now();
        r.collect_stats(now);
        check(3);
        r.send_noise(now);
        check(4);
        wintimer::wait_seconds(r.pacer.sleep_delay(r.now(), 0.002, due));
        check(5);
    }
    r.priority.restore();
    if timer {
        wintimer::end();
    }
    eprintln!("high={priority} frames={frames} edges={edges} expired={overdue} peak_gap_us={worst} phases_us [loop,capture,process,stats,noise,wait]={phases:?} events={samples:?}");
    checkpoints[(seconds / 300 - 1) as usize] = (frames, edges, interval_peak);
    eprintln!("5 min (frames,edges,peak gap us) {checkpoints:?}");
    assert!(u64::from(edges) * 100 >= seconds * 99);
}
