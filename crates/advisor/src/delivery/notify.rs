//! Local notifications (Build 6): a line on this machine's notification centre, only if
//! you turn them on in `settings.toml`. A note carries counts, never the text of a
//! record, and goes nowhere but this machine.

use std::process::Command;

/// One local notification.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Note {
    pub title: String,
    pub body: String,
}

/// What shows a note on this machine.
pub trait Notify {
    fn send(&self, note: &Note) -> Result<(), String>;
}

/// Shows nothing.
#[derive(Clone, Copy, Debug, Default)]
pub struct Silent;

impl Notify for Silent {
    fn send(&self, _: &Note) -> Result<(), String> {
        Ok(())
    }
}

/// The operating system's own notifications: `osascript` on macOS, `notify-send` on
/// Linux. Elsewhere, nothing is shown.
#[derive(Clone, Copy, Debug, Default)]
pub struct Desktop;

impl Notify for Desktop {
    fn send(&self, note: &Note) -> Result<(), String> {
        let mut command = if cfg!(target_os = "macos") {
            let script = format!(
                "display notification {} with title {}",
                quoted(&note.body),
                quoted(&note.title)
            );
            let mut c = Command::new("osascript");
            c.arg("-e").arg(script);
            c
        } else if cfg!(target_os = "linux") {
            let mut c = Command::new("notify-send");
            c.arg(&note.title).arg(&note.body);
            c
        } else {
            return Err("local notifications are not supported here".into());
        };
        let status = command
            .status()
            .map_err(|e| format!("the notification could not be shown: {e}"))?;
        if status.success() {
            Ok(())
        } else {
            Err(format!("the notification could not be shown: {status}"))
        }
    }
}

/// An AppleScript string: quotes and backslashes escaped.
fn quoted(text: &str) -> String {
    format!("\"{}\"", text.replace('\\', "\\\\").replace('"', "\\\""))
}
