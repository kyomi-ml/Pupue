use super::model::{preset, quality, Control, Model, Sound, PRESETS};
use crate::capture;
use anyhow::{ensure, Result};
use std::path::PathBuf;
use windows::{
    core::{w, HRESULT, HSTRING},
    Win32::{
        Foundation::*,
        System::Com::*,
        UI::{Shell::*, WindowsAndMessaging::*},
    },
};

struct Menu(HMENU);
impl Menu {
    fn new() -> Result<Self> {
        // SAFETY: this RAII object takes sole ownership of the HMENU.
        Ok(Self(unsafe { CreatePopupMenu()? }))
    }
    fn line(&self, id: usize, name: &str, selected: bool) -> Result<()> {
        let mut flags = MF_STRING;
        if selected {
            flags |= MF_CHECKED;
        }
        if id == 0 {
            flags |= MF_DISABLED;
        }
        let clean = name.replace('&', "&&").replace(['\t', '\n', '\r'], " ");
        // SAFETY: AppendMenuW copies this temporary string.
        unsafe {
            AppendMenuW(self.0, flags, id, &HSTRING::from(clean))?;
        }
        Ok(())
    }
    fn separator(&self) -> Result<()> {
        // SAFETY: separators do not require a menu string.
        unsafe {
            AppendMenuW(self.0, MF_SEPARATOR, 0, None)?;
        }
        Ok(())
    }
    fn select(&self, w: HWND, c: Control) -> Result<usize> {
        // SAFETY: the button is a child of w. Command IDs are local to this
        // popup and TPM_NONOTIFY prevents accidental double dispatch.
        unsafe {
            let button = GetDlgItem(Some(w), c as i32)?;
            let mut r = RECT::default();
            GetWindowRect(button, &mut r)?;
            Ok(TrackPopupMenu(
                self.0,
                TPM_RETURNCMD | TPM_NONOTIFY | TPM_LEFTALIGN,
                r.left,
                r.bottom,
                None,
                w,
                None,
            )
            .0 as usize)
        }
    }
}
impl Drop for Menu {
    fn drop(&mut self) {
        // SAFETY: menu is no longer being tracked.
        unsafe {
            let _ = DestroyMenu(self.0);
        }
    }
}

fn choose_folder(w: HWND) -> Result<Option<PathBuf>> {
    // SAFETY: invoked on the window STA. The shell's allocated path is
    // copied and unconditionally freed before propagating conversion errors.
    unsafe {
        let dialog: IFileOpenDialog =
            CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
        dialog.SetOptions(
            FOS_PICKFOLDERS | FOS_FORCEFILESYSTEM | FOS_PATHMUSTEXIST | FOS_DONTADDTORECENT,
        )?;
        match dialog.Show(Some(w)) {
            Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => return Ok(None),
            r => r?,
        }
        let item = dialog.GetResult()?;
        let path = item.GetDisplayName(SIGDN_FILESYSPATH)?;
        let result = path.to_string();
        CoTaskMemFree(Some(path.0.cast()));
        Ok(Some(PathBuf::from(result?)))
    }
}

pub fn choose_source(m: &mut Model, w: HWND) -> Result<()> {
    let menu = Menu::new()?;
    let mut list = capture::monitors()?;
    let count = list.len();
    let prefix = m.tr("Экран", "Display");
    for s in &mut list {
        s.label = format!("{prefix} {}", s.label);
    }
    list.extend(capture::windows()?);
    for (i, s) in list.iter().enumerate() {
        if i == count {
            menu.separator()?;
            menu.line(0, m.tr("Окна и игры", "Windows and games"), false)?;
        }
        let name = s.label.chars().take(80).collect::<String>();
        menu.line(
            i + 1,
            &name,
            m.source.as_ref().is_some_and(|x| x.target == s.target),
        )?;
    }
    ensure!(!list.is_empty(), "No capture sources");
    if let Some(s) = list.get(menu.select(w, Control::Source)?.wrapping_sub(1)) {
        m.select_source(s.clone());
    }
    Ok(())
}

pub fn activate(m: &mut Model, w: HWND, c: Control) -> Result<()> {
    if !m.available(c) {
        return Ok(());
    }
    match c {
        Control::Close => {
            if m.client.is_some() {
                if !m.closing {
                    m.closing = true;
                    m.stop()?;
                }
            } else {
                m.closing = true;
            }
        }
        Control::Minimize => {
            // SAFETY: only the Studio window is minimized.
            unsafe {
                let _ = ShowWindow(w, SW_MINIMIZE);
            }
        }
        Control::Expand => {
            m.expanded = !m.expanded;
        }
        Control::Source => choose_source(m, w)?,
        Control::Quality => {
            let menu = Menu::new()?;
            for i in 0..PRESETS.len() {
                let name = quality(preset(i));
                menu.line(i + 1, &name, name == quality(m.prefs.video))?;
            }
            menu.separator()?;
            menu.line(
                50,
                m.tr("Показывать курсор", "Include pointer"),
                m.prefs.cursor,
            )?;
            let id = menu.select(w, c)?;
            if id == 50 {
                m.prefs.cursor = !m.prefs.cursor;
            } else if id > 0 && id <= PRESETS.len() {
                m.prefs.video = preset(id - 1);
            } else {
                return Ok(());
            }
            m.persist()?;
        }
        Control::Sound => {
            let menu = Menu::new()?;
            let mut options = vec![Sound::Off, Sound::Output];
            if m.app_pid().is_some() {
                options.extend([Sound::App, Sound::Split]);
            }
            for (i, s) in options.iter().enumerate() {
                menu.line(i + 1, m.sound_label(*s), m.sound == *s)?;
            }
            menu.separator()?;
            menu.line(
                0,
                m.tr("Разделение дорожек · Авто", "Separate tracks · Auto"),
                false,
            )?;
            if let Some(&s) = options.get(menu.select(w, c)?.wrapping_sub(1)) {
                m.sound = s;
            }
        }
        Control::Mic => {
            let menu = Menu::new()?;
            menu.line(1, m.tr("Выключен", "Off"), !m.mic)?;
            menu.line(
                2,
                m.tr("Микрофон по умолчанию", "Default microphone"),
                m.mic,
            )?;
            match menu.select(w, c)? {
                1 => m.mic = false,
                2 => m.mic = true,
                _ => {}
            }
        }
        Control::Destination => {
            if let Some(folder) = choose_folder(w)? {
                m.prefs.directory = Some(folder);
                m.persist()?;
            }
        }
        Control::Folder => {
            m.ensure_dir()?;
            // SAFETY: opening an existing directory, never executable input.
            let folder = HSTRING::from(m.folder().as_os_str());
            let code =
                unsafe { ShellExecuteW(Some(w), w!("open"), &folder, None, None, SW_SHOWNORMAL) };
            ensure!(code.0 as usize > 32, "Cannot open the recording folder");
        }
        Control::Lab => m.start(true)?,
        Control::Primary if m.active() => m.stop()?,
        Control::Primary if m.source.is_none() => choose_source(m, w)?,
        Control::Primary => m.start(false)?,
        Control::Pause => m.pause()?,
    }
    Ok(())
}
