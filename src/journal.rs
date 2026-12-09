//! The serve log lines also go to the systemd journal (Linux), so they can be read afterwards:
//! `journalctl --user -u xentool-openxen`. The screen's log panel only keeps the last lines
//! and nothing of it survives (2026-12-09: a session could not be traced back).
//!
//! One datagram per line to journald's socket, non-blocking, from the screen thread, never
//! from the hot loop: when the journal is not there or busy, the line is dropped. Elsewhere
//! (Windows, macOS, no systemd) this does nothing.

/// The journal's native format for one line: `KEY=value` lines; the message on one line.
#[cfg_attr(not(target_os = "linux"), allow(dead_code))]
pub fn entry(identifier: &str, message: &str) -> Vec<u8> {
    let message: String = message.chars().map(|c| if c == '\n' || c == '\r' { ' ' } else { c }).collect();
    format!("MESSAGE={}\nSYSLOG_IDENTIFIER={identifier}\nPRIORITY=6\n", message.trim_end()).into_bytes()
}

#[cfg(target_os = "linux")]
pub struct Journal {
    sock: Option<std::os::unix::net::UnixDatagram>,
}

#[cfg(target_os = "linux")]
impl Journal {
    pub fn open() -> Self {
        let sock = std::os::unix::net::UnixDatagram::unbound().ok().and_then(|s| {
            s.set_nonblocking(true).ok()?;
            s.connect("/run/systemd/journal/socket").ok()?;
            Some(s)
        });
        Self { sock }
    }

    pub fn line(&self, message: &str) {
        if let Some(s) = &self.sock {
            let _ = s.send(&entry("xentool", message));
        }
    }
}

#[cfg(not(target_os = "linux"))]
pub struct Journal;

#[cfg(not(target_os = "linux"))]
impl Journal {
    pub fn open() -> Self {
        Self
    }

    pub fn line(&self, _message: &str) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn one_line_in_the_journal_format() {
        assert_eq!(entry("xentool", "layout: a\nb \n"), b"MESSAGE=layout: a b\nSYSLOG_IDENTIFIER=xentool\nPRIORITY=6\n".to_vec());
    }

    #[test]
    fn without_a_journal_lines_are_dropped_quietly() {
        Journal::open().line("nothing listens in a test, or the journal takes it");
    }
}
