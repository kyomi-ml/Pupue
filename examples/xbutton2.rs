//! Physical board acceptance probe for scripts/test_xbutton2.ps1.
//! Only reads telemetry and requests STOP. Never sends a gate policy or a click.
use anyhow::{ensure, Context, Result};
use pupue::{config, embedded, hidlink};
use std::io::{self, Write};
use std::time::{Duration, Instant};

#[derive(Debug, PartialEq, Clone, Copy)]
enum Step {
    Baseline,
    Press,
    Hold(u64),
    Release,
    Verify(u64),
    Passed,
}

impl Step {
    fn next(self, now: u64, held: bool) -> Self {
        match (self, held) {
            (Self::Baseline, false) | (Self::Hold(_), false) => Self::Press,
            (Self::Press, true) => Self::Hold(now),
            (Self::Hold(start), true) if now - start >= 800 => Self::Release,
            (Self::Release, false) => Self::Verify(now),
            (Self::Verify(_), true) => Self::Release,
            (Self::Verify(start), false) if now - start >= 250 => Self::Passed,
            _ => self,
        }
    }
}

fn probe(link: &hidlink::RawHidLink) -> Result<()> {
    let hello = link.handshake();
    ensure!(hello.ok, "Handshake failed");
    let health = link.read_selftest(1000).context("No self-test")?;
    ensure!(health.safe_boot != Some(true), "Board in safe boot");
    ensure!(hidlink::confirm_stop(link), "Initial STOP unconfirmed");
    let start = Instant::now();
    let mut step = Step::Baseline;
    let mut counts = None;
    let mut seen = 0;
    let mut held_samples = 0;
    let mut down = 0;
    let mut duration = 0;
    let mut gate = false;
    println!(
        "READY firmware={:?} protocol={:?} STOP=confirmed",
        hello.firmware, hello.proto
    );
    while start.elapsed() < Duration::from_secs(150) {
        let f = link.read_stats(300).context("No fresh status")?.frame;
        ensure!(
            !f.trigger_on && !f.color_present && f.state == 0,
            "STOP state changed"
        );
        ensure!(
            f.mouse_ready == Some(true) && f.usb_host_running == Some(true),
            "USB mouse offline"
        );
        let counters = (
            f.clicks,
            f.trigger_clicks,
            f.usb_disconnects,
            f.mouse_disconnects,
        );
        ensure!(
            counts.get_or_insert(counters) == &counters,
            "Click or disconnect count changed"
        );
        let mask = f.physical_buttons.context("Missing button telemetry")?;
        let held = mask & 16 != 0;
        let now = start.elapsed().as_millis() as u64;
        seen += 1;
        if held {
            held_samples += 1;
            gate |= f.gate_held;
        }
        let next = step.next(now, held);
        if next != step {
            match next {
                Step::Hold(t) => {
                    down = t;
                    gate = f.gate_held;
                }
                Step::Verify(t) => duration = t - down,
                _ => {}
            }
            println!(
                "STEP {next:?} ms={now} x2={} gate={}",
                held as u8, f.gate_held
            );
            io::stdout().flush()?;
            step = next;
        }
        if step == Step::Passed {
            ensure!(hidlink::confirm_stop(link), "Final STOP unconfirmed");
            println!("PASS samples={seen} held_samples={held_samples} hold_ms={duration} gate_seen={gate} click_delta=0 disconnect_delta=0 STOP=confirmed");
            return Ok(());
        }
        std::thread::sleep(Duration::from_millis(32));
    }
    anyhow::bail!("Timed out")
}

fn main() -> Result<()> {
    #[cfg(windows)]
    let _instance = {
        use std::os::windows::io::{FromRawHandle, OwnedHandle};
        use windows_sys::Win32::{Foundation::GetLastError, System::Threading::CreateMutexW};
        let name: Vec<_> = "Global\\pupue-trigger\0".encode_utf16().collect();
        // Name lives through CreateMutexW. Adopt only a non-null kernel handle.
        let raw = unsafe { CreateMutexW(std::ptr::null(), 0, name.as_ptr()) };
        let status = unsafe { GetLastError() };
        ensure!(!raw.is_null(), "Cannot reserve session");
        let lock = unsafe { OwnedHandle::from_raw_handle(raw) };
        ensure!(status != 183, "Another session is open");
        lock
    };
    let data = config::decode_config(embedded::DEFAULT_CONFIG, false)?;
    let link = hidlink::RawHidLink::new(&config::Config::new("probe.json", data));
    ensure!(link.connect(), "Board unavailable");
    let result = probe(&link);
    link.close();
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preheld_short_or_missing_release_never_passes() {
        let mut s = Step::Baseline.next(0, true);
        assert_eq!(s, Step::Baseline);
        s = s.next(1, false).next(2, true).next(500, false);
        assert_eq!(s, Step::Press);
        s = s.next(501, true).next(1301, true).next(2000, true);
        assert_eq!(s, Step::Release);
        s = s.next(2001, false).next(2010, true);
        assert_eq!(s, Step::Release);
        assert_eq!(s.next(2100, false).next(2350, false), Step::Passed);
    }
}
