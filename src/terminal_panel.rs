//! Compact terminal panel for the native runtime.
//!
//! The original Python panel used a full-screen VT canvas with shimmering
//! gradients and per-row diffing. This port keeps the same interaction model
//! (alternate screen, raw keys, framed sections, logs and hotkey footer) with a
//! simpler, reliable renderer. Non-interactive stdout is left untouched; only
//! explicit reports are printed there.

use std::collections::VecDeque;
use std::io::{self, IsTerminal, Write};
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
}

impl TerminalPanel {
    pub fn open() -> io::Result<Self> {
        let interactive = interactive_available();
        let mut panel = Self {
            interactive,
            stdout: io::stdout(),
            active: false,
            logs: VecDeque::new(),
            last_draw: None,
        };
        if interactive {
            enable_raw_mode()?;
            execute!(panel.stdout, EnterAlternateScreen, Hide)?;
            panel.active = true;
        }
        Ok(panel)
    }

    pub fn is_interactive(&self) -> bool {
        self.interactive
    }

    pub fn push_log(&mut self, message: impl Into<String>, level: &str) {
        self.logs.push_back((level.to_string(), message.into()));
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
