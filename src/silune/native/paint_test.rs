//! Private desktop fixture. Only available in the Rust test binary.
use super::*;
use silune_desktop::scene::{Command, Tab};

pub(super) const GESTURE: u32 = WM_APP + 19;
thread_local! {
    static PAINTS:RefCell<Vec<(Instant,Duration)>>=const{RefCell::new(Vec::new())};
}

pub(super) fn paint(start: Instant) {
    PAINTS.with_borrow_mut(|out| {
        if out.len() < 4096 {
            out.push((start, start.elapsed()));
        }
    });
}

pub(super) fn gesture(h: HWND, step: usize) {
    change(h, |s| {
        let home = s.frame.find("page.Home").map(|control| control.rect);
        let settings = s.frame.find("page.Settings").map(|control| control.rect);
        match step {
            0 => s.app.command(Command::Page(Tab::Clips)),
            1 => s.app.command(Command::Page(Tab::Settings)),
            2 => s.app.command(Command::Page(Tab::Home)),
            3..=17 => s.app.command(Command::Page(if step % 2 == 0 {
                Tab::Settings
            } else {
                Tab::Home
            })),
            n => {
                if let (Some(a), Some(b)) = (home, settings) {
                    match n {
                        18 => {
                            s.app.button(&s.frame, a.cx(), a.cy(), 0, 0, true);
                        }
                        138 => {
                            s.app.button(&s.frame, b.cx(), b.cy(), 0, 0, false);
                        }
                        _ => {
                            let phase = (n - 18) as f32 / 120. * std::f32::consts::PI * 3.;
                            let x = a.cx() + (b.cx() - a.cx()) * (1. - phase.cos()) * 0.5;
                            s.app.mouse_move(
                                &s.frame,
                                x,
                                a.cy(),
                                s.clock.elapsed().as_micros() as u64,
                            );
                        }
                    }
                }
            }
        }
    });
}

#[test]
#[ignore = "Run on an isolated noninteractive desktop with a fresh application directory"]
fn actual_tab_paint_intervals() {
    assert!(std::env::var("SILUNE_DESKTOP_QA").is_ok_and(|s| s.starts_with("Silune-QA-")));
    let root = crate::paths::app_data_dir();
    assert!(root.is_absolute() && root == crate::paths::app_dir() && !root.exists());
    std::fs::create_dir(&root).unwrap();
    let cfg = Config::from_defaults(root.join("config.json"));
    std::fs::write(&cfg.path, serde_json::to_vec(&cfg.data).unwrap()).unwrap();
    std::fs::write(
        root.join("silune-ui.json"),
        br#"{"onboarded":true,"soundVolume":0,"lang":"ru"}"#,
    )
    .unwrap();
    let handle = Arc::new(AtomicIsize::new(0));
    let target = handle.clone();
    let driver = std::thread::spawn(move || {
        let start = Instant::now();
        let wait = |ms| std::thread::sleep(Duration::from_millis(ms));
        while target.load(Ordering::Acquire) == 0 && start.elapsed().as_secs() < 15 {
            wait(10);
        }
        let id = target.load(Ordering::Acquire);
        if id <= 0 {
            return false;
        }
        wait(500);
        let mut ok = true;
        for n in 0..=138 {
            // SAFETY: this test-owned handle receives only integer gesture IDs.
            ok &= unsafe { PostMessageW(Some(hwnd(id)), GESTURE, WPARAM(n), LPARAM(0)) }.is_ok();
            wait(if n < 3 {
                480
            } else if n < 18 {
                72
            } else {
                10
            });
        }
        wait(850);
        signal(id, true);
        ok
    });
    let outcome = show(cfg, None, handle, false);
    assert!(driver.join().unwrap());
    outcome.unwrap();
    let frames = PAINTS.take();
    assert!(frames.len() > 30, "Only {} completed paints", frames.len());
    let mut draw = frames
        .iter()
        .map(|(_, dt)| dt.as_micros())
        .collect::<Vec<_>>();
    let mut gaps = frames
        .windows(2)
        .map(|p| p[1].0.duration_since(p[0].0).as_micros())
        .collect::<Vec<_>>();
    draw.sort_unstable();
    gaps.sort_unstable();
    println!("WM_PAINT n={} render_us_p50/p95={}/{} interval_us_p50/p95/max={}/{}/{} over_16ms={} (includes settling and intended pauses)",frames.len(),draw[draw.len()/2],draw[draw.len()*95/100],gaps[gaps.len()/2],gaps[gaps.len()*95/100],gaps.last().unwrap(),gaps.iter().filter(|t|**t>16667).count());
}
