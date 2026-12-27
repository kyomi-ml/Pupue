//! Small process-resource sampler used by the original "Resources" screen.
//!
//! The compact native panel does not draw the animated resource page, but the
//! sampler remains available for diagnostics, reports and future UI work.

use serde_json::{json, Value};

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct ProcessSample {
    pub private_bytes: u64,
    pub working_set_bytes: u64,
    pub handles: u32,
    pub cpu_user_seconds: f64,
    pub cpu_kernel_seconds: f64,
}

impl ProcessSample {
    pub fn total_cpu_seconds(&self) -> f64 {
        self.cpu_user_seconds + self.cpu_kernel_seconds
    }

    pub fn private_mib(&self) -> f64 {
        self.private_bytes as f64 / (1024.0 * 1024.0)
    }

    pub fn to_json(&self) -> Value {
        json!({
            "private_bytes": self.private_bytes,
            "working_set_bytes": self.working_set_bytes,
            "handles": self.handles,
            "cpu_user_s": self.cpu_user_seconds,
            "cpu_kernel_s": self.cpu_kernel_seconds,
            "private_mib": (self.private_mib() * 100.0).round() / 100.0,
        })
    }
}

#[cfg(windows)]
fn filetime_seconds(ft: windows_sys::Win32::Foundation::FILETIME) -> f64 {
    (((ft.dwHighDateTime as u64) << 32) | ft.dwLowDateTime as u64) as f64 / 10_000_000.0
}

/// Read current-process memory, handle and CPU counters. Returns None when
/// Windows cannot provide the counters; resource sampling is never fatal.
#[cfg(windows)]
pub fn sample() -> Option<ProcessSample> {
    use std::mem::size_of;
    use windows_sys::Win32::System::ProcessStatus::{
        GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
    };
    use windows_sys::Win32::System::Threading::{
        GetCurrentProcess, GetProcessHandleCount, GetProcessTimes,
    };
    let process = unsafe { GetCurrentProcess() };
    let mut memory = PROCESS_MEMORY_COUNTERS_EX {
        cb: size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32,
        ..Default::default()
    };
    let memory_ok =
        unsafe { GetProcessMemoryInfo(process, &mut memory as *mut _ as *mut _, memory.cb) } != 0;
    if !memory_ok {
        return None;
    }
    let mut handles: u32 = 0;
    let _ = unsafe { GetProcessHandleCount(process, &mut handles) };
    let mut creation = windows_sys::Win32::Foundation::FILETIME::default();
    let mut exit = windows_sys::Win32::Foundation::FILETIME::default();
    let mut kernel = windows_sys::Win32::Foundation::FILETIME::default();
    let mut user = windows_sys::Win32::Foundation::FILETIME::default();
    let times_ok =
        unsafe { GetProcessTimes(process, &mut creation, &mut exit, &mut kernel, &mut user) } != 0;
    Some(ProcessSample {
        private_bytes: memory.PrivateUsage as u64,
        working_set_bytes: memory.WorkingSetSize as u64,
        handles,
        cpu_user_seconds: if times_ok {
            filetime_seconds(user)
        } else {
            0.0
        },
        cpu_kernel_seconds: if times_ok {
            filetime_seconds(kernel)
        } else {
            0.0
        },
    })
}

#[cfg(not(windows))]
pub fn sample() -> Option<ProcessSample> {
    None
}

/// Readable rows compatible with diagnostics::Row.
pub fn rows(sample: &ProcessSample) -> Vec<(String, String, Option<&'static str>)> {
    vec![
        (
            "Память Silune".to_string(),
            format!(
                "{:.1} МиБ выделено · {:.1} МиБ рабочего набора",
                sample.private_mib(),
                sample.working_set_bytes as f64 / (1024.0 * 1024.0)
            ),
            None,
        ),
        ("Дескрипторы".to_string(), sample.handles.to_string(), None),
        (
            "CPU Silune".to_string(),
            format!(
                "{:.2} с пользователь · {:.2} с ядро",
                sample.cpu_user_seconds, sample.cpu_kernel_seconds
            ),
            None,
        ),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sample_has_plausible_process_sizes() {
        if let Some(sample) = sample() {
            assert!(sample.working_set_bytes > 0);
            assert!(sample.private_bytes > 0);
            assert!(sample.private_mib() > 0.0);
            assert!(sample.handles > 0);
            assert!(sample.to_json().is_object());
            assert_eq!(rows(&sample).len(), 3);
        }
    }
}
