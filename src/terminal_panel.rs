//! Compact terminal panel for the native runtime.
//!
//! The original Python panel used a full-screen VT canvas with shimmering
//! gradients and per-row diffing. This port keeps the same interaction model
//! (alternate screen, raw keys, framed sections, logs and hotkey footer) with a
//! simpler, reliable renderer. Non-interactive stdout is left untouched; only
//! explicit reports are printed there.

use std::collections::VecDeque;
use std::io::{self, IsTerminal, Write};
use std::path::PathBuf;
use std::time::Duration;

use crossterm::cursor::{Hide, MoveTo, Show};
use crossterm::event::{self, Event, KeyCode, KeyEvent, KeyEventKind, KeyModifiers};
use crossterm::terminal::{
    disable_raw_mode, enable_raw_mode, size, Clear, ClearType, EnterAlternateScreen,
    LeaveAlternateScreen,
};
use crossterm::{execute, queue};

/// One label / value row. Tone is "good", "warn", "error", "muted" or None.
#[derive(Debug, Clone)]
pub struct Row {
    pub label: String,
    pub value: String,
    pub tone: Option<&'static str>,
}

impl Row {
    pub fn new(label: impl Into<String>, value: impl Into<String>) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            tone: None,
        }
    }
    pub fn toned(label: impl Into<String>, value: impl Into<String>, tone: &'static str) -> Self {
        Self {
            label: label.into(),
            value: value.into(),
            tone: Some(tone),
        }
    }
}

pub fn interactive_available() -> bool {
    io::stdin().is_terminal() && io::stdout().is_terminal()
}

fn fit(text: &str, width: usize) -> String {
    if width == 0 {
        return String::new();
    }
    let mut out = String::new();
    let mut used = 0usize;
    for c in text.chars() {
        if c == '\n' || c == '\r' {
            out.push(' ');
            used += 1;
        } else if c == '\t' {
            for _ in 0..4 {
                if used + 1 >= width {
                    break;
                }
                out.push(' ');
                used += 1;
            }
        } else if c.is_control() {
            continue;
        } else {
            let w = unicode_width::UnicodeWidthChar::width(c).unwrap_or(1);
            if used + w >= width {
                break;
            }
            out.push(c);
            used += w;
        }
    }
    out
}

fn tone_sgr(tone: Option<&str>) -> &'static str {
    match tone {
        Some("good") => "\x1b[38;5;114m",
        Some("warn") => "\x1b[38;5;221m",
        Some("error") => "\x1b[38;5;203m",
        Some("brand") => "\x1b[38;5;80m",
        Some("muted") => "\x1b[38;5;245m",
        _ => "\x1b[0m",
    }
}

pub struct TerminalPanel {
    interactive: bool,
    stdout: io::Stdout,
    active: bool,
    pub logs: VecDeque<(String, String)>,
    last_draw: Option<std::time::Instant>,
    tray: Option<crate::tray::Tray>,
    tray_config_path: PathBuf,
    tray_reports_path: PathBuf,
    tray_status: String,
    tray_tooltip: String,
}

impl TerminalPanel {
    /// Legacy full-screen terminal panel (kept for library tests only; the
    /// runner never calls it).
    pub fn open() -> io::Result<Self> {
        let interactive = interactive_available();
        let mut panel = Self::empty(interactive);
        if interactive {
            enable_raw_mode()?;
            execute!(panel.stdout, EnterAlternateScreen, Hide)?;
            panel.active = true;
        }
        Ok(panel)
    }

    fn empty(interactive: bool) -> Self {
        Self {
            interactive,
            stdout: io::stdout(),
            active: false,
            logs: VecDeque::new(),
            last_draw: None,
            tray: None,
            tray_config_path: PathBuf::new(),
            tray_reports_path: PathBuf::new(),
            tray_status: String::new(),
            tray_tooltip: String::new(),
        }
    }

    /// Headless mode for finite runs: no TUI and no tray.
    pub fn open_headless() -> Self {
        Self::empty(false)
    }

    /// Default interactive mode: only a notification-area icon and its menu.
    /// No console window, no TUI, no application window.
    pub fn open_tray(config_path: PathBuf, reports_path: PathBuf) -> Result<Self, String> {
        crate::tray::hide_console_window();
        let tray = crate::tray::Tray::new()?;
        let mut panel = Self::empty(true);
        panel.tray = Some(tray);
        panel.tray_config_path = config_path;
        panel.tray_reports_path = reports_path;
        // Explain the tray-only UI once after the first launch. The marker is
        // an implementation detail; a failed write only means it is shown again.
        let marker = crate::paths::app_data_dir().join("onboarding-v1");
        if !marker.exists() {
            if let Some(tray) = panel.tray.as_mut() {
                tray.notify(
                    "Pupue — первый запуск",
                    "Pupue запущен в трее. ПКМ по иконке — меню: пауза, триггер, гейт, отчёт, прошивка. Нет иконки? Включи её в скрытых значках Windows. Настройки — config.json (меню «Открыть config.json»).",
                );
            }
            if let Some(parent) = marker.parent() {
                let _ = std::fs::create_dir_all(parent);
            }
            let _ = std::fs::write(&marker, "onboarding-v1\n");
        }
        Ok(panel)
    }

    pub fn is_tray(&self) -> bool {
        self.tray.is_some()
    }

    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    pub fn push_log(&mut self, message: impl Into<String>, level: &str) {
        let message = message.into();
        if let Some(tray) = self.tray.as_mut() {
            if level == "WARN" || level == "ERROR" {
                let title = if level == "ERROR" {
                    "Pupue — ошибка"
                } else {
                    "Pupue — внимание"
                };
                tray.notify_level(level, title, &message);
            } else if message.contains("Отчёт сохранён") {
                tray.notify("Pupue — отчёт", &message);
            }
        }
        self.logs.push_back((level.to_string(), message));
        while self.logs.len() > 30 {
            self.logs.pop_front();
        }
    }

    /// Draw the full panel. Returns Ok(()) in non-interactive mode as a no-op.
    pub fn render(
        &mut self,
        title: &str,
        rows: &[Row],
        shortcuts: &str,
        heading: &str,
    ) -> io::Result<()> {
        if self.tray.is_some() {
            let now = std::time::Instant::now();
            if let Some(last) = self.last_draw {
                if now.duration_since(last) < Duration::from_millis(250) {
                    return Ok(());
                }
            }
            self.last_draw = Some(now);
            let status = rows
                .first()
                .map(|row| format!("{}: {}", row.label, row.value))
                .unwrap_or_else(|| title.to_string());
            let mut tip = format!(
                "Pupue {} · {}",
                crate::VERSION,
                rows.first().map(|r| r.value.as_str()).unwrap_or(title)
            );
            let mut shown = 0usize;
            for row in rows.iter() {
                if shown < 4 || row.label.contains("Клики") {
                    tip.push_str(&format!("\n{}: {}", row.label, row.value));
                    shown += 1;
                    if shown >= 5 {
                        break;
                    }
                }
            }
            self.tray_status = status;
            self.tray_tooltip = tip.clone();
            if let Some(tray) = self.tray.as_mut() {
                tray.update_tooltip(&tip);
            }
            return Ok(());
        }
        if !self.interactive {
            return Ok(());
        }
        let now = std::time::Instant::now();
        if let Some(last) = self.last_draw {
            if now.duration_since(last) < Duration::from_millis(50) {
                return Ok(());
            }
        }
        self.last_draw = Some(now);
        let (cols, lines) = size().unwrap_or((100, 30));
        let width = cols.max(40) as usize;
        let height = lines.max(12) as usize;
        let mut text = String::new();
        text.push_str("\x1b[38;5;80m");
        text.push_str(&fit(&format!("  Pupue {}", crate::VERSION), width));
        text.push_str("\x1b[0m");
        text.push('\n');
        let title_line = format!("  {title}");
        text.push_str("\x1b[1m");
        text.push_str(&fit(&title_line, width));
        text.push_str("\x1b[0m\n");
        text.push_str(&fit(
            &format!("  {}", "─".repeat(width.saturating_sub(4))),
            width,
        ));
        text.push('\n');
        if !heading.is_empty() {
            text.push_str("\x1b[1m\x1b[38;5;80m");
            text.push_str(&fit(&format!("  {heading}"), width));
            text.push_str("\x1b[0m\n");
        }

        // Reserve room for logs and the footer. Rows get priority, logs are
        // trimmed from the oldest when the terminal is short.
        let footer_lines = (shortcuts.chars().count() / width.saturating_sub(4) + 1).min(3);
        let log_budget = 4usize.min(height.saturating_sub(rows.len() + 6 + footer_lines));
        let max_rows = height.saturating_sub(5 + log_budget + footer_lines);
        let label_w = rows
            .iter()
            .map(|r| r.label.chars().count())
            .max()
            .unwrap_or(8)
            .clamp(8, 26);
        for row in rows.iter().take(max_rows) {
            let label = fit(&row.label, label_w);
            let value_w = width.saturating_sub(label_w + 10);
            let value = fit(&row.value, value_w);
            text.push_str("\x1b[38;5;245m  ");
            text.push_str(&label);
            text.push_str(" \x1b[0m ");
            text.push_str(tone_sgr(row.tone));
            text.push_str(&value);
            text.push_str("\x1b[0m\n");
        }
        if log_budget > 0 && !self.logs.is_empty() {
            text.push_str(&fit(
                &format!("  {}", "─".repeat(width.saturating_sub(4))),
                width,
            ));
            text.push('\n');
            let start = self.logs.len().saturating_sub(log_budget);
            for (level, message) in self.logs.iter().skip(start) {
                let tone = match level.as_str() {
                    "ERROR" => Some("error"),
                    "WARN" => Some("warn"),
                    "DEBUG" => Some("muted"),
                    _ => None,
                };
                let line = format!("  [{level}] {message}");
                text.push_str(tone_sgr(tone));
                text.push_str(&fit(&line, width));
                text.push_str("\x1b[0m\n");
            }
        }
        text.push_str(&fit(
            &format!("  {}", "─".repeat(width.saturating_sub(4))),
            width,
        ));
        text.push('\n');
        text.push_str("\x1b[38;5;245m");
        text.push_str(&fit(&format!("  {shortcuts}"), width));
        text.push_str("\x1b[0m");
        queue!(self.stdout, Clear(ClearType::All), MoveTo(0, 0))?;
        self.stdout.write_all(text.as_bytes())?;
        self.stdout.flush()?;
        Ok(())
    }

    /// Non-blocking key read. Returns None when no key is pending.
    pub fn poll_key(&mut self) -> io::Result<Option<KeyEvent>> {
        if self.tray.is_some() {
            loop {
                let Some(command) = self.tray.as_mut().and_then(|tray| tray.poll()) else {
                    return Ok(None);
                };
                let key_char = match command {
                    crate::tray::TrayCommand::Pause => Some('p'),
                    crate::tray::TrayCommand::Trigger => Some('t'),
                    crate::tray::TrayCommand::NextGate => Some('g'),
                    crate::tray::TrayCommand::Report => Some('r'),
                    crate::tray::TrayCommand::Flash => Some('f'),
                    crate::tray::TrayCommand::Exit => Some('q'),
                    crate::tray::TrayCommand::OpenConfig => {
                        crate::tray::shell_open(&self.tray_config_path);
                        None
                    }
                    crate::tray::TrayCommand::OpenReports => {
                        crate::tray::shell_open(&self.tray_reports_path);
                        None
                    }
                    crate::tray::TrayCommand::OpenFlashLog => {
                        let path = crate::paths::app_data_dir().join("flash.log");
                        if !path.exists() {
                            if let Some(parent) = path.parent() {
                                let _ = std::fs::create_dir_all(parent);
                            }
                            let _ = std::fs::OpenOptions::new()
                                .create(true)
                                .append(true)
                                .open(&path);
                        }
                        crate::tray::shell_open(&path);
                        None
                    }
                    crate::tray::TrayCommand::SupportBundle => {
                        let profile = self.tray_config_path.clone();
                        match crate::doctor::write_support_bundle(&profile) {
                            Ok(path) => {
                                crate::sounds::play(crate::sounds::Sound::Success);
                                if let Some(tray) = self.tray.as_mut() {
                                    tray.notify(
                                        "Pupue — support bundle",
                                        &format!("Сохранено: {}", path.display()),
                                    );
                                }
                            }
                            Err(error) => {
                                if let Some(tray) = self.tray.as_mut() {
                                    tray.notify_level("ERROR", "Pupue — support bundle", &error);
                                }
                            }
                        }
                        None
                    }
                    crate::tray::TrayCommand::CheckUpdates => {
                        crate::tray::set_ui_blocked(true);
                        let outcome = crate::update_check::check_latest();
                        crate::tray::set_ui_blocked(false);
                        match outcome {
                            Ok(Some(release)) => {
                                crate::sounds::play(crate::sounds::Sound::UpdateReady);
                                if let Some(tray) = self.tray.as_mut() {
                                    tray.notify(
                                        "Pupue — доступно обновление",
                                        &format!(
                                            "Версия {}. Скачайте MSI или ZIP в GitHub Releases — пункт «Открыть GitHub Releases».",
                                            release.version
                                        ),
                                    );
                                }
                            }
                            Ok(None) => {
                                if let Some(tray) = self.tray.as_mut() {
                                    tray.notify(
                                        "Pupue — обновления",
                                        &format!(
                                            "Установлена актуальная версия {}.",
                                            crate::VERSION
                                        ),
                                    );
                                }
                            }
                            Err(error) => {
                                if let Some(tray) = self.tray.as_mut() {
                                    tray.notify_level(
                                        "ERROR",
                                        "Pupue — проверка обновлений",
                                        &error,
                                    );
                                }
                            }
                        }
                        None
                    }
                    crate::tray::TrayCommand::ToggleSound => Some('m'),
                    crate::tray::TrayCommand::ToggleAutostart => {
                        let was = crate::autostart::is_enabled();
                        match crate::autostart::set_enabled(!was) {
                            Ok(()) => {
                                crate::sounds::play(crate::sounds::Sound::Success);
                                if let Some(tray) = self.tray.as_mut() {
                                    tray.notify(
                                        "Pupue — автозапуск",
                                        if was {
                                            "Автозапуск выключен."
                                        } else {
                                            "Автозапуск включён."
                                        },
                                    );
                                }
                            }
                            Err(error) => {
                                if let Some(tray) = self.tray.as_mut() {
                                    tray.notify_level("ERROR", "Pupue — автозапуск", &error);
                                }
                            }
                        }
                        None
                    }
                    crate::tray::TrayCommand::OpenReleases => {
                        crate::tray::shell_open(std::path::Path::new(
                            crate::update_check::RELEASES_PAGE,
                        ));
                        None
                    }
                    crate::tray::TrayCommand::ShowStatus => {
                        let body = self.tray_tooltip.clone();
                        if let Some(tray) = self.tray.as_mut() {
                            tray.notify("Pupue — состояние", &body);
                        }
                        None
                    }
                    crate::tray::TrayCommand::Help => {
                        let body = "Меню иконки Pupue: пауза, триггер, следующая кнопка-гейт, диагностический отчёт, config.json, папка отчётов, flash.log, support bundle, прошивка, проверка обновлений, GitHub Releases, звуки, автозапуск и закрытие. Пункт «Закрыть Pupue» отправляет STOP плате, закрывает HID и удаляет иконку. Состояние — во всплывающей подсказке.";
                        if let Some(tray) = self.tray.as_mut() {
                            tray.notify("Pupue — как пользоваться", body);
                        }
                        None
                    }
                };
                if let Some(ch) = key_char {
                    return Ok(Some(KeyEvent::new(KeyCode::Char(ch), KeyModifiers::NONE)));
                }
            }
        }
        if !self.interactive {
            return Ok(None);
        }
        while event::poll(Duration::ZERO)? {
            if let Event::Key(key) = event::read()? {
                if key.kind == KeyEventKind::Press || key.kind == KeyEventKind::Repeat {
                    return Ok(Some(key));
                }
            }
        }
        Ok(None)
    }

    pub fn close(&mut self) {
        if let Some(tray) = self.tray.take() {
            crate::sounds::play_sync(crate::sounds::Sound::AppClose);
            drop(tray);
            self.active = false;
            return;
        }
        if self.active {
            let _ = execute!(self.stdout, Show, LeaveAlternateScreen);
            let _ = disable_raw_mode();
            self.active = false;
            let _ = writeln!(self.stdout);
        }
    }
}

impl Drop for TerminalPanel {
    fn drop(&mut self) {
        self.close();
    }
}

/// Convenience for help text key checks.
pub fn key_is(key: KeyEvent, c: char) -> bool {
    matches!(key.code, KeyCode::Char(ch) if ch.eq_ignore_ascii_case(&c))
}

pub fn key_ctrl_c(key: KeyEvent) -> bool {
    key.modifiers.contains(KeyModifiers::CONTROL)
        && matches!(key.code, KeyCode::Char('c') | KeyCode::Char('C'))
}
