use super::*;
#[test]
fn clipped_packets_and_gaps_are_silent() {
    let mut b = Buffer::empty();
    let mut out = [0.0; crate::audio::BLOCK];
    let stereo = [0.5f32.to_le_bytes(), (-1f32).to_le_bytes()]
        .concat()
        .repeat(500);
    b.put(-250, 500, Some(&stereo), true);
    b.put(400, 100, Some(&stereo), true);
    b.take(&mut out);
    assert_eq!(&out[498..502], &[0.5, -1., 0., 0.]);
    assert_eq!(&out[798..802], &[0., 0., 0.5, -1.]);
    assert_eq!(&out[1000..], &[0.0; 1048]);
    for _ in 0..28 {
        b.take(&mut out);
        assert_eq!(out, [0.0; crate::audio::BLOCK]);
    }
}
#[test]
fn never_duplicate_application_audio() {
    let pid = std::process::id();
    let game = Source::new("Game", Endpoint::Application { pid });
    let system = Source::new("Speakers", Endpoint::Output { id: None });
    let other = Source::new("Other", Endpoint::OtherApplications { exclude_pid: pid });
    assert!(validate(&[game.clone(), game.clone()]).is_err());
    assert!(validate(&[game.clone(), system]).is_err());
    assert!(validate(&[game, other]).is_ok());
}

fn track(index: u8, microphone: bool) -> Track<u8> {
    Track::new(
        Target::Device {
            id: format!("private-id-{index}"),
            loopback: !microphone,
        },
        Some(index),
    )
}

#[test]
fn disconnected_channel_does_not_skip_later_inputs_or_return() {
    let mut tracks = [1, 2, 3].map(|i| track(i, false));
    for _ in 0..2 {
        suspend_inputs(&mut tracks, 0, |s| {
            ensure!(*s != 2, "Unplugged");
            *s += 10;
            Ok(())
        });
    }
    assert_eq!(
        tracks.each_ref().map(|t| t.stream),
        [Some(21), None, Some(23)]
    );
    assert_eq!(tracks[1].retry.issue, Some(Issue::Unavailable));
}

#[test]
fn failed_resume_rolls_back_except_for_invalidated_devices() {
    for failure in [
        None,
        Some(AUDCLNT_E_DEVICE_INVALIDATED),
        Some(AUDCLNT_E_DEVICE_IN_USE),
    ] {
        let mut tracks = [0, 1, 2].map(|i| track(i, true));
        let result = resume_inputs(
            &mut tracks,
            1024,
            0,
            |i| {
                if *i == 1 {
                    if let Some(code) = failure {
                        return Err(windows::core::Error::from_hresult(code).into());
                    }
                    bail!("Other start failure");
                }
                *i += 10;
                Ok(())
            },
            |i| {
                *i %= 10;
                Ok(())
            },
        );
        if failure.is_some() {
            assert!(result.is_ok());
            assert_eq!(
                tracks.each_ref().map(|t| t.stream),
                [Some(10), None, Some(12)]
            );
            assert!(tracks[1].retry.issue.is_some());
            assert!(tracks.iter().all(|t| t.buffer.cursor == 1024));
        } else {
            assert!(result.is_err());
            assert_eq!(
                tracks.each_ref().map(|t| t.stream),
                [Some(0), Some(1), Some(2)]
            );
            assert!(tracks.iter().all(|t| t.retry.issue.is_none()));
        }
    }
}

#[test]
fn recovery_keeps_exact_timeline_and_counts_a_single_gap() {
    let mut mic = track(1, true);
    let mut out = [0.; crate::audio::BLOCK];
    let pcm = 0.25f32.to_le_bytes().repeat(crate::audio::BLOCK);
    mic.buffer.put(0, 512, Some(&pcm), true);
    mic.fail(Issue::Busy, 0);
    mic.take(&mut out).unwrap();
    assert_eq!(out[..1024], [0.25; 1024]);
    assert_eq!(out[1024..], [0.; 1024]);
    for _ in 1..12 {
        assert!(mic.take(&mut out).is_none());
    }
    mic.poll(
        SECOND / 4 - 1,
        |_, _| panic!("retry too early"),
        |_, _, _| unreachable!(),
    )
    .unwrap();
    mic.poll(
        SECOND / 4,
        |_, target| {
            assert!(matches!(target,Target::Device{id,loopback:false} if id=="private-id-1"));
            Ok(Some(1))
        },
        |_, _, _| Ok(()),
    )
    .unwrap();
    assert_eq!(mic.retry.issue, Some(Issue::Busy));
    mic.poll(
        SECOND / 4 + 100_000,
        |_, _| unreachable!(),
        |_, buffer, mic| {
            buffer.put(12 * 1024 + 224, 800, Some(&pcm), mic);
            Ok(())
        },
    )
    .unwrap();
    mic.take(&mut out).unwrap();
    assert_eq!(out[..448], [0.; 448]);
    assert_eq!(out[448..], [0.25; 1600]);
    let stats = mic.stats(true, (false, false));
    assert_eq!(
        (stats.packets, stats.gaps, stats.gap_ms, stats.reconnects),
        (2, 1, 250, 1)
    );
    assert!(!stats.retrying && stats.issue.is_none());
    assert_eq!(mic.buffer.cursor, 13 * 1024);
    assert!(!serde_json::to_string(&stats)
        .unwrap()
        .contains("private-id"));
}

#[test]
fn busy_microphone_at_start_counts_through_the_first_packet() {
    let mut mic = track(1, true);
    let mut out = [0.; crate::audio::BLOCK];
    mic.fail(Issue::Busy, 0);
    for _ in 0..10 {
        assert!(mic.take(&mut out).is_none());
    }
    mic.poll(
        SECOND / 4,
        |_, _| Ok(Some(1)),
        |_, buffer, continuous| {
            buffer.put(12_000, 480, None, continuous);
            Ok(())
        },
    )
    .unwrap();
    let stats = mic.stats(true, (false, false));
    assert_eq!((stats.gaps, stats.gap_ms, stats.reconnects), (1, 250, 1));
}

#[test]
fn permission_loss_or_exit_discards_queued_inputs() {
    let pcm = 0.75f32.to_le_bytes().repeat(crate::audio::BLOCK);
    for issue in [Issue::Denied, Issue::Ended] {
        let mut source = track(1, issue == Issue::Denied);
        source.buffer.put(0, 1024, Some(&pcm), true);
        source.fail(issue, 0);
        let mut out = [1.; crate::audio::BLOCK];
        assert!(source.take(&mut out).is_none());
        assert_eq!(out, [0.; crate::audio::BLOCK]);
        assert_eq!(source.buffer.cursor, 1024);
    }
}

#[test]
fn recovery_stall_detection_distinguishes_mic_from_idle_loopback() {
    for microphone in [false, true] {
        let mut source = track(1, microphone);
        for now in [0, 2 * SECOND] {
            source
                .poll(now, |_, _| unreachable!(), |_, _, _| Ok(()))
                .unwrap();
        }
        assert_eq!(source.retry.issue, microphone.then_some(Issue::Stalled));
        let stats = source.stats(false, (true, true));
        assert!(!stats.clipping && !stats.silent && !stats.retrying);
        if !microphone {
            source.buffer.put(0, 480, None, false);
            source.buffer.put(48000, 480, None, false);
            assert_eq!(source.buffer.gaps, 0);
            source.buffer.put(48960, 480, None, true);
            assert_eq!(source.buffer.gaps, 1);
            assert_eq!(source.buffer.missing, 480);
        }
    }
}

#[test]
fn recovery_backoff_is_bounded_and_permission_loss_or_exit_stops_retries() {
    let mut source = track(1, false);
    for ms in [250, 500, 1000, 2000, 4000, 8000, 8000] {
        source.fail(Issue::Unavailable, 0);
        assert!(!source.retry.ready(ms * 10_000 - 1));
        assert!(source.retry.ready(ms * 10_000));
    }
    let denied =
        anyhow::Error::from(windows::core::Error::from_hresult(E_ACCESSDENIED)).context("activate");
    assert_eq!(Issue::during_capture(&denied), Issue::Denied);
    for issue in [Issue::Denied, Issue::Ended] {
        source.fail(issue, 0);
        source
            .poll(
                i64::MAX,
                |_, _| panic!("unauthorized retry"),
                |_, _, _| unreachable!(),
            )
            .unwrap();
        let stats = source.stats(true, (true, true));
        assert!(!stats.retrying && !stats.silent && !stats.clipping);
        assert_eq!(stats.issue, Some(issue));
    }
}
