//! Cherubim's log: every line stamped with the date and time, printed to the
//! console and appended to a file, so a run can be read back afterwards.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::Path;
use std::sync::Mutex;
use std::time::{SystemTime, UNIX_EPOCH};

struct Log {
    file: Option<File>,
    utc_offset_min: i64,
}

static LOG: Mutex<Log> = Mutex::new(Log { file: None, utc_offset_min: 0 });

/// Append to `path` from now on, stamping times `utc_offset_min` minutes from UTC.
pub fn open(path: &Path, utc_offset_min: i64) -> std::io::Result<()> {
    let file = OpenOptions::new().create(true).append(true).open(path)?;
    let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
    *log = Log { file: Some(file), utc_offset_min };
    Ok(())
}

/// "2026-12-05 22:45:01 +0900" for a Unix time.
pub fn stamp(unix_secs: u64, utc_offset_min: i64) -> String {
    let local = (unix_secs as i64 + utc_offset_min * 60).max(0) as u64;
    let (y, mo, d, h, mi, s) = crate::http::civil(local);
    let (sign, off) = if utc_offset_min < 0 { ('-', -utc_offset_min) } else { ('+', utc_offset_min) };
    format!("{y:04}-{mo:02}-{d:02} {h:02}:{mi:02}:{s:02} {sign}{:02}{:02}", off / 60, off % 60)
}

pub fn line(msg: &str) {
    let mut log = LOG.lock().unwrap_or_else(|e| e.into_inner());
    let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs();
    let text = format!("[{}] {msg}", stamp(now, log.utc_offset_min));
    eprintln!("{text}");
    if let Some(f) = log.file.as_mut() {
        // A full disk must not stop the server; the console still has the line.
        let _ = writeln!(f, "{text}").and_then(|_| f.flush());
    }
}

/// `eprintln!` that also stamps the line and keeps it in the log file.
#[macro_export]
macro_rules! log {
    ($($t:tt)*) => { $crate::logging::line(&format!($($t)*)) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn stamps_with_offset() {
        assert_eq!(stamp(0, 0), "1970-01-01 00:00:00 +0000");
        assert_eq!(stamp(0, 9 * 60), "1970-01-01 09:00:00 +0900");
        assert_eq!(stamp(86400, -330), "1970-01-01 18:30:00 -0530");
    }
}
