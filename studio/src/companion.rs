//! Camera, speech and filter workers own their resources.
//! The parent assigns the job before sending a device or phrase to the child.
use anyhow::{Context, Result};
use std::{
    os::windows::{io::AsRawHandle, process::CommandExt},
    process::{Child, ChildStdin, ChildStdout, Command, Stdio},
};
use windows::{
    core::PCWSTR,
    Win32::{
        Foundation::{CloseHandle, HANDLE, WAIT_TIMEOUT},
        System::{
            JobObjects::*,
            Threading::{WaitForSingleObject, CREATE_NO_WINDOW},
        },
    },
};

struct Job(HANDLE);
impl Drop for Job {
    fn drop(&mut self) {
        // SAFETY: this is the only owning handle to the unnamed job.
        unsafe {
            let _ = CloseHandle(self.0);
        }
    }
}
pub(crate) struct Companion {
    child: Child,
    _job: Job,
}
impl Companion {
    pub fn spawn(argument: &str) -> Result<(Self, ChildStdin, ChildStdout)> {
        Self::at(&std::env::current_exe()?, argument)
    }
    pub(crate) fn at(
        exe: &std::path::Path,
        argument: &str,
    ) -> Result<(Self, ChildStdin, ChildStdout)> {
        // SAFETY: Windows copies the fixed-size limit block during this call.
        // No child inherits the job handle. A crash closes the last handle.
        let job = unsafe {
            let job = Job(CreateJobObjectW(None, PCWSTR::null())?);
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE
                | JOB_OBJECT_LIMIT_PROCESS_MEMORY
                | JOB_OBJECT_LIMIT_ACTIVE_PROCESS;
            limits.BasicLimitInformation.ActiveProcessLimit = 1;
            limits.ProcessMemoryLimit = 384 * 1024 * 1024;
            SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&limits as *const JOBOBJECT_EXTENDED_LIMIT_INFORMATION).cast(),
                std::mem::size_of_val(&limits) as u32,
            )?;
            job
        };
        let mut child = Command::new(exe)
            .arg(argument)
            .creation_flags(CREATE_NO_WINDOW.0)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()?;
        // SAFETY: both handles remain live until assignment completes.
        if let Err(e) = unsafe { AssignProcessToJobObject(job.0, HANDLE(child.as_raw_handle())) } {
            let _ = child.kill();
            let _ = child.wait();
            return Err(e.into());
        }
        let input = child.stdin.take().context("No command pipe")?;
        let output = child.stdout.take().context("No response pipe")?;
        Ok((Self { child, _job: job }, input, output))
    }
    #[cfg(test)]
    pub(crate) fn terminate_test_worker(&mut self) -> Result<()> {
        self.child.kill()?;
        self.child.wait()?;
        Ok(())
    }
    pub fn finished(&mut self) -> bool {
        !matches!(self.child.try_wait(), Ok(None))
    }
}
impl Drop for Companion {
    fn drop(&mut self) {
        // SAFETY: the Child owns a valid process handle for the entire wait.
        if unsafe { WaitForSingleObject(HANDLE(self.child.as_raw_handle()), 150) } == WAIT_TIMEOUT {
            let _ = self.child.kill();
        }
    }
}
