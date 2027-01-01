//! A catalog-selected extra app may restart. A window, split mix, changed
//! executable, ambiguous instance or unverifiable identity stays disconnected.
use super::*;
use std::{
    os::windows::{
        fs::MetadataExt,
        io::{AsRawHandle, FromRawHandle, OwnedHandle},
    },
    path::Path,
};
use windows::Win32::{Security::*, System::Threading::*};

#[derive(Clone, PartialEq, Eq)]
pub(super) struct Image {
    path: String,
    file: Vec<u8>,
    login: (u32, i32),
}

fn login(handle: &OwnedHandle) -> Result<(u32, i32)> {
    let mut raw = HANDLE::default();
    let mut stats = TOKEN_STATISTICS::default();
    let mut size = 0;
    // SAFETY: the read-only token is scoped to this query. The output is a
    // fixed-size TOKEN_STATISTICS and the owned handle is released on error.
    unsafe {
        OpenProcessToken(HANDLE(handle.as_raw_handle()), TOKEN_QUERY, &mut raw)?;
        let token = OwnedHandle::from_raw_handle(raw.0);
        GetTokenInformation(
            HANDLE(token.as_raw_handle()),
            TokenStatistics,
            Some(std::ptr::addr_of_mut!(stats).cast()),
            size_of::<TOKEN_STATISTICS>() as u32,
            &mut size,
        )?;
    }
    Ok((
        stats.AuthenticationId.LowPart,
        stats.AuthenticationId.HighPart,
    ))
}

pub(super) fn allowed(
    source: &Source,
    window: Option<crate::capture::Target>,
    split: bool,
) -> bool {
    let Endpoint::Application { pid } = source.endpoint else {
        return false;
    };
    !split
        && source.created.is_some()
        && !matches!(window,Some(crate::capture::Target::Window{pid:p,..}) if p==pid)
}

impl Image {
    pub(super) fn capture(target: &Target) -> Result<Self> {
        let Target::Process {
            pid,
            exclude: false,
            handle,
        } = target
        else {
            bail!("Expected a single application")
        };
        let (path, created) = catalog::process_image(*pid)?;
        // The library verifies local drive, ordinary directories, no junctions
        // or symlinks. Do not retain a file lock that could block an update.
        let f = crate::library::scene_file(Path::new(&path))?;
        let (file, links) = crate::library::file_info(&f)?;
        let meta = f.metadata()?;
        ensure!(
            links == 1
                && meta.last_write_time() <= created
                && meta.creation_time() <= created
                && target.alive(),
            "Application image changed"
        );
        Ok(Self {
            path,
            file,
            login: login(handle)?,
        })
    }

    fn unique(&self, candidates: &[(u32, u64)], exit: u64, image: &Self) -> bool {
        matches!(candidates,[(_,born)] if *born>exit && exit>0) && self == image
    }

    pub(super) fn replacement(&self, previous: &Target, peers: &[u32]) -> Result<Target> {
        let Target::Process {
            handle,
            exclude: false,
            ..
        } = previous
        else {
            bail!("Expected an application")
        };
        let mut exit = FILETIME::default();
        // SAFETY: the original, terminated process object is held throughout.
        unsafe {
            GetProcessTimes(
                HANDLE(handle.as_raw_handle()),
                &mut FILETIME::default(),
                &mut exit,
                &mut FILETIME::default(),
                &mut FILETIME::default(),
            )?;
        }
        let exit = u64::from(exit.dwHighDateTime) << 32 | u64::from(exit.dwLowDateTime);
        let name = Path::new(&self.path)
            .file_name()
            .and_then(|n| n.to_str())
            .context("No application name")?;
        let mut possible = Vec::new();
        let tree = process_tree(|entry| {
            let end = entry
                .szExeFile
                .iter()
                .position(|u| *u == 0)
                .unwrap_or(entry.szExeFile.len());
            if entry.szExeFile[..end]
                .iter()
                .copied()
                .eq(name.encode_utf16())
            {
                possible.push(entry.th32ProcessID);
            }
        })?;
        let mut candidates = Vec::new();
        for pid in possible {
            let (path, stamp) = catalog::process_image(pid)?;
            if path == self.path {
                candidates.push((pid, stamp));
            }
        }
        let [(pid, stamp)] = candidates.as_slice() else {
            bail!("No unique application instance")
        };
        let mut apps = vec![*pid];
        apps.extend(peers.iter().copied().filter(|p| tree.contains_key(p)));
        distinct_apps(&apps, &tree)?;
        let mut source = Source::new("Application", Endpoint::Application { pid: *pid });
        source.created = Some(*stamp);
        let next = Target::pin(&source, &mut vec![])?;
        ensure!(
            self.unique(&candidates, exit, &Self::capture(&next)?),
            "Application identity changed"
        );
        Ok(next)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    #[ignore = "runs private Windows helper processes, no audio devices"]
    fn replacement_uses_the_original_file_and_rejects_concurrent_instances() -> Result<()> {
        use std::{
            io::Read,
            os::windows::process::CommandExt,
            process::{Command, Stdio},
        };
        const CHILD: &str = "SILUNE_TEST_RESTART_CHILD";
        if std::env::var_os(CHILD).is_some() {
            // The test runner closes the pipe when it waits or exits.
            let _ = std::io::stdin().read(&mut [0u8; 1]);
            return Ok(());
        }
        let folder = tempfile::tempdir()?;
        let path = folder.path().join("silune-test-restart.exe");
        std::fs::copy(std::env::current_exe()?, &path)?;
        let launch = || {
            Command::new(&path)
                .args(["--ignored", "--exact", "wasapi::restart::tests::replacement_uses_the_original_file_and_rejects_concurrent_instances"])
                .env(CHILD, "1")
                .stdin(Stdio::piped())
                .stdout(Stdio::null())
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn()
        };
        let mut first = launch()?;
        let pid = first.id();
        let mut source = Source::new("App", Endpoint::Application { pid });
        let stamp = catalog::process(pid)?.1;
        source.created = Some(stamp + 1);
        assert!(Target::pin(&source, &mut vec![]).is_err());
        source.created = Some(stamp);
        let previous = Target::pin(&source, &mut vec![])?;
        let image = Image::capture(&previous)?;
        assert!(first.wait()?.success());
        assert!(!previous.alive());
        // The replacement must start at a strictly later Windows clock tick.
        std::thread::sleep(Duration::from_millis(32));
        let mut second = launch()?;
        let next = image.replacement(&previous, &[])?;
        assert_eq!(next.pid(), Some(second.id()));
        assert!(next.alive());
        assert!(image.replacement(&previous, &[std::process::id()]).is_err());
        let mut third = launch()?;
        assert!(image.replacement(&previous, &[]).is_err());
        assert!(third.wait()?.success());
        assert!(second.wait()?.success());
        Ok(())
    }

    #[test]
    fn restart_requires_a_unique_new_instance_same_file_path_and_login() {
        let app = Image {
            path: r"C:\Games\App.exe".into(),
            file: vec![1, 2],
            login: (4, 5),
        };
        let unique =
            |matches: &[(u32, u64)], candidate: &Image| app.unique(matches, 100, candidate);
        assert!(unique(&[(8, 101)], &app));
        assert!(!unique(&[], &app));
        assert!(!unique(&[(8, 90)], &app));
        assert!(!unique(&[(8, 101), (9, 102)], &app));
        for other in [
            Image {
                path: r"C:\Other\App.exe".into(),
                ..app.clone()
            },
            Image {
                file: vec![2, 3],
                ..app.clone()
            },
            Image {
                login: (1, 1),
                ..app.clone()
            },
        ] {
            assert!(!unique(&[(8, 101)], &other));
        }
    }
    #[test]
    fn restart_never_moves_window_or_split_audio_or_overlaps_another_tree() {
        let window = Some(crate::capture::Target::Window { handle: 1, pid: 8 });
        let mut app = Source::new("App", Endpoint::Application { pid: 8 });
        assert!(!allowed(&app, None, false));
        app.created = Some(7);
        assert!(allowed(&app, None, false));
        assert!(!allowed(&app, window, false));
        assert!(!allowed(&app, None, true));
        app.endpoint = Endpoint::OtherApplications { exclude_pid: 8 };
        assert!(!allowed(&app, None, false));
        let tree = ProcessTree::from([(8, 1), (9, 8), (10, 9), (11, 1)]);
        assert!(distinct_apps(&[8, 10], &tree).is_err());
        assert!(distinct_apps(&[8, 8], &tree).is_err());
        assert!(distinct_apps(&[8, 11], &tree).is_ok());
    }
}
