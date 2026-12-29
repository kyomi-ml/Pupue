//! A single observation of this host process. The native menu owns the start and
//! stop of the measurement. No timer or process inventory runs on the host.
use crate::performance::ProcessSample;
use serde_json::{json, Value};
use std::sync::OnceLock;
use std::time::Instant;

fn counters(sample: ProcessSample, at_ms: f64, processors: Option<usize>) -> Value {
    // The existing sampler also returns zero when GetProcessTimes fails.
    // Avoid claiming idle CPU usage when no CPU counter is available.
    let cpu_ms = sample.total_cpu_seconds() * 1000.0;
    json!({
        "atMs":at_ms,
        "cpuMs":(cpu_ms.is_finite() && cpu_ms>0.0).then_some(cpu_ms),
        "processors":processors,
        "workingMiB":sample.working_set_bytes as f64 / (1024.0*1024.0),
        "privateMiB":sample.private_mib()
    })
}

pub(super) fn observe() -> Value {
    static START: OnceLock<Instant> = OnceLock::new();
    let start = START.get_or_init(Instant::now);
    let Some(sample) = crate::performance::sample() else {
        return Value::Null;
    };
    let now = start.elapsed().as_secs_f64() * 1000.0;
    let processors = std::thread::available_parallelism().ok().map(|n| n.get());
    counters(sample, now, processors)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn host_observation_is_anonymous_and_converts_units() {
        let sample = ProcessSample {
            private_bytes: 1572864,
            working_set_bytes: 2097152,
            handles: 45,
            cpu_kernel_seconds: 1.75,
            cpu_user_seconds: 2.5,
        };
        assert_eq!(
            counters(sample, 35.0, Some(12)),
            json!({"atMs":35.0,"processors":12,
            "cpuMs":4250.0,"workingMiB":2.0,"privateMiB":1.5})
        );
        let empty = counters(ProcessSample::default(), 0., None);
        assert!(empty["cpuMs"].is_null());
        assert!(empty["processors"].is_null());
    }

    #[cfg(windows)]
    #[test]
    fn windows_host_sample_uses_monotonic_time() {
        let a = observe();
        let b = observe();
        assert!(a["workingMiB"].as_f64().unwrap() > 0.);
        assert!(b["atMs"].as_f64().unwrap() >= a["atMs"].as_f64().unwrap());
    }
}
