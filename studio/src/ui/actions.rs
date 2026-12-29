use super::model::{preset, quality, Control, Model, Sound, PRESETS};
use super::{
    fields,
    keys::{Keys, Set},
};
use crate::{
    capture,
    convert::Crop,
    video::{Acceleration, Video},
};
use anyhow::{ensure, Context, Result};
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
    if (2..=8).contains(&count) {
        let target = capture::Target::displays(&list)?;
        list.push(capture::Source {
            target,
            label: format!("{} · {count}", m.tr("Все экраны", "All displays")),
        });
    }
    for i in 0..count {
        if let capture::Target::Monitor { handle } = list[i].target {
            list.push(capture::Source {
                target: capture::Target::Duplicate { handle },
                label: format!(
                    "{} · DXGI · {}",
                    list[i].label,
                    m.tr("курсор зависит от драйвера", "driver-managed cursor")
                ),
            });
        }
    }
    let count = list.len();
    list.extend(capture::windows()?);
    if m.active() && matches!(m.sound, Sound::App | Sound::Split) {
        let pid = m.app_pid();
        list.retain(|s| matches!(s.target,capture::Target::Window{pid:p,..} if Some(p)==pid));
        menu.line(
            0,
            m.tr(
                "Со звуком выбранного приложения",
                "Using selected application audio",
            ),
            false,
        )?;
    }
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
    let region = list.len() + 1;
    if m.source.is_some() {
        menu.separator()?;
        menu.line(
            region,
            m.tr("Область источника…", "Crop source…"),
            m.crop.is_some(),
        )?;
        menu.line(
            region + 1,
            m.tr("Весь источник", "Full source"),
            m.crop.is_none(),
        )?;
    }
    let id = menu.select(w, Control::Source)?;
    if id == region {
        edit_crop(m, w)?;
    } else if id == region + 1 {
        if let Some(source) = m.source.clone() {
            m.bind(source, None)?;
        }
    } else if let Some(s) = list.get(id.wrapping_sub(1)) {
        let crop = if m.source.as_ref().is_some_and(|x| x.target == s.target) {
            m.crop
        } else {
            None
        };
        m.bind(s.clone(), crop)?;
    }
    Ok(())
}

fn edit_crop(m: &mut Model, w: HWND) -> Result<()> {
    let (width, height) = m
        .source
        .as_ref()
        .context("Select a capture source")?
        .target
        .dimensions()?;
    let r = m
        .crop
        .filter(|r| r.checked(width, height).is_ok())
        .unwrap_or(Crop {
            x: 0,
            y: 0,
            width,
            height,
        });
    let create = |[x, y, width, height]: [u32; 4]| Crop {
        x,
        y,
        width,
        height,
    };
    let hint = format!(
        "{} · {width} × {height} px",
        m.tr("Размер источника", "Source size")
    );
    let invalid = m.tr(
        "Область выходит за границы источника.",
        "The crop must fit the source.",
    );
    if let Some(v) = fields::edit(
        w,
        m.ru,
        m.tr("Область захвата", "Capture region"),
        if m.ru {
            ["Слева, px", "Сверху, px", "Ширина, px", "Высота, px"]
        } else {
            ["Left, px", "Top, px", "Width, px", "Height, px"]
        },
        [r.x, r.y, r.width, r.height],
        (&hint, invalid),
        |v| create(v).checked(width, height).is_ok(),
    )? {
        m.bind(
            m.source.clone().context("Missing crop source")?,
            Some(create(v)),
        )?;
    }
    Ok(())
}
fn edit_quality(m: &mut Model, w: HWND) -> Result<bool> {
    let v = m.prefs.video;
    let create = |[width, height, fps, kbps]: [u32; 4]| Video {
        width,
        height,
        fps,
        kbps,
        encoder: v.encoder,
    };
    let hint = m.tr(
        "Чётные стороны, до 4096 × 2160. От 1 до 240 FPS.",
        "Even sides up to 4096 × 2160. From 1 to 240 FPS.",
    );
    let invalid = m.tr(
        "Проверьте размер, FPS и битрейт от 128 до 200 000.",
        "Check dimensions, FPS and bitrate from 128 to 200,000.",
    );
    let Some(data) = fields::edit(
        w,
        m.ru,
        m.tr("Качество видео", "Video quality"),
        if m.ru {
            [
                "Ширина, px",
                "Высота, px",
                "Кадры в секунду",
                "Битрейт, кбит/с",
            ]
        } else {
            [
                "Width, px",
                "Height, px",
                "Frames per second",
                "Bitrate, kbit/s",
            ]
        },
        [v.width, v.height, v.fps, v.kbps],
        (hint, invalid),
        |data| create(data).validate().is_ok(),
    )?
    else {
        return Ok(false);
    };
    m.prefs.video = create(data).validate()?;
    Ok(true)
}

fn more(m: &mut Model, w: HWND, keys: &mut Keys) -> Result<()> {
    let menu = Menu::new()?;
    menu.line(
        0,
        &format!("Silune Studio · {}", env!("CARGO_PKG_VERSION")),
        false,
    )?;
    if !m.note.is_empty() {
        menu.line(0, &m.note, false)?;
    }
    if !m.detail.is_empty() {
        menu.line(0, &m.detail, false)?;
    }
    menu.separator()?;
    menu.line(
        0,
        m.tr(
            "F8 запись  ·  F9 пауза  ·  F10 снимок",
            "F8 record  ·  F9 pause  ·  F10 screenshot",
        ),
        false,
    )?;
    for (id, name, value) in [
        (
            1,
            m.tr("Горячие клавиши выключены", "Shortcuts off"),
            Set::Off,
        ),
        (2, "Ctrl + Alt + F8 / F9 / F10", Set::ControlAlt),
        (3, "Ctrl + Shift + F8 / F9 / F10", Set::ControlShift),
    ] {
        menu.line(id, name, m.prefs.shortcuts == value)?;
    }
    let choice = match menu.select(w, Control::More)? {
        1 => Set::Off,
        2 => Set::ControlAlt,
        3 => Set::ControlShift,
        _ => return Ok(()),
    };
    keys.set(choice)
        .context(m.tr("Сочетание занято", "Shortcut unavailable"))?;
    let old = std::mem::replace(&mut m.prefs.shortcuts, choice);
    if let Err(e) = m.persist() {
        m.prefs.shortcuts = old;
        keys.set(old)?;
        return Err(e);
    }
    Ok(())
}

pub fn activate(m: &mut Model, w: HWND, c: Control, keys: &mut Keys) -> Result<()> {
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
        Control::Snapshot => m.snapshot()?,
        Control::More => more(m, w, keys)?,
        Control::Quality => {
            let menu = Menu::new()?;
            for i in 0..PRESETS.len() {
                let name = quality(preset(i));
                menu.line(i + 1, &name, name == quality(m.prefs.video))?;
            }
            menu.separator()?;
            menu.line(
                51,
                m.tr("Разрешение, FPS и битрейт…", "Resolution, FPS and bitrate…"),
                false,
            )?;
            menu.line(
                52,
                m.tr("Кодирование на процессоре", "Software encoding"),
                m.prefs.video.encoder == Acceleration::Software,
            )?;
            if m.source
                .as_ref()
                .is_some_and(|s| matches!(s.target, capture::Target::Duplicate { .. }))
            {
                menu.line(
                    0,
                    m.tr(
                        "DXGI · курсор зависит от драйвера",
                        "DXGI · driver-managed cursor",
                    ),
                    false,
                )?;
            } else {
                menu.line(
                    50,
                    m.tr("Показывать курсор", "Include pointer"),
                    m.prefs.cursor,
                )?;
            }
            let id = menu.select(w, c)?;
            if id == 50 {
                m.prefs.cursor = !m.prefs.cursor;
            } else if id == 51 {
                if !edit_quality(m, w)? {
                    return Ok(());
                }
            } else if id == 52 {
                m.prefs.video.encoder = match m.prefs.video.encoder {
                    Acceleration::Hardware => Acceleration::Software,
                    Acceleration::Software => Acceleration::Hardware,
                };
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
