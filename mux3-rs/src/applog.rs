//! Append-only diagnostic logs, mirroring the C server's `/home/super/*.log`
//! files. Log line formats — including historical typos ("lcoal", "devation",
//! "printcyle") — are preserved byte-for-byte so logs stay diffable against
//! the C version. The directory defaults to `/home/super` and can be
//! overridden with `MUX3_LOG_DIR` (the C version crashed with a NULL `FILE *`
//! when the directory was missing; we report on stderr and keep running).

use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::PathBuf;

/// Receive-loop log (missing/retransmit diagnostics).
pub const MUX_LOG: &str = "mux_3.log";
/// SHM writer-thread log (sequence + SHM DC dumps, rotated at 100 MB).
pub const MUX3_LOG: &str = "mux3.log";
/// Linux vs. TwinCAT clock comparison (every 5000 frames).
pub const TIME_COMPARE_LOG: &str = "mux3_time_compare.log";
/// DC-time deviation diagnostics (frames not 6 ms apart).
pub const DC_LOG: &str = "mux3_dc.log";
/// Unhandled panic reports (timestamp, thread, location, message, backtrace).
pub const PANIC_LOG: &str = "mux3_panic.log";

/// Default log directory of the C server.
pub const DEFAULT_LOG_DIR: &str = "/home/super";

#[derive(Clone, Debug)]
pub struct Logger {
    dir: PathBuf,
}

impl Default for Logger {
    fn default() -> Self {
        Self::new()
    }
}

impl Logger {
    /// Logger for `$MUX3_LOG_DIR` (default `/home/super`).
    pub fn new() -> Logger {
        let dir = std::env::var_os("MUX3_LOG_DIR").unwrap_or_else(|| DEFAULT_LOG_DIR.into());
        Logger { dir: PathBuf::from(dir) }
    }

    /// Logger for an explicit directory.
    pub fn with_dir(dir: impl Into<PathBuf>) -> Logger {
        Logger { dir: dir.into() }
    }

    /// Full path of `file` inside this logger's directory.
    pub fn path(&self, file: &str) -> PathBuf {
        self.dir.join(file)
    }

    /// Append `text` to `dir/file`, creating it if needed, returning any I/O
    /// error without writing to stderr. Suitable for use inside a panic hook.
    pub fn try_append(&self, file: &str, text: &str) -> io::Result<()> {
        let mut f = OpenOptions::new().create(true).append(true).open(self.path(file))?;
        f.write_all(text.as_bytes())
    }

    /// Append `text` to `dir/file`, creating it if needed.
    /// Returns `false` (after logging to stderr) when the file cannot be used.
    ///
    /// Like the C server (`fopen`/`fclose` per entry) the file is opened per
    /// entry: entries are rare (gaps, deviations, one per 3 s batch), and
    /// nothing is lost if the file is rotated externally.
    pub fn append(&self, file: &str, text: &str) -> bool {
        let path = self.path(file);
        let mut f = match OpenOptions::new().create(true).append(true).open(&path) {
            Ok(f) => f,
            Err(e) => {
                eprintln!("mux3: cannot open {}: {e}", path.display());
                return false;
            }
        };
        match f.write_all(text.as_bytes()) {
            Ok(()) => true,
            Err(e) => {
                eprintln!("mux3: cannot write {}: {e}", path.display());
                false
            }
        }
    }

    /// Delete `dir/file` once it exceeds `limit` bytes (the C writer thread
    /// removed `mux3.log` past 100 MB — rotation by deletion).
    pub fn rotate_if_over(&self, file: &str, limit: u64) {
        let path = self.dir.join(file);
        if let Ok(meta) = std::fs::metadata(&path) {
            if meta.len() > limit {
                let _ = std::fs::remove_file(&path);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::*;

    /// Fresh log directory, unique per test and test run.
    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("mux3-applog-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");
        dir
    }

    fn read(dir: &Path, file: &str) -> String {
        std::fs::read_to_string(dir.join(file)).expect("read log")
    }

    #[test]
    fn append_creates_and_appends() {
        let dir = scratch("append");
        let log = Logger::with_dir(&dir);
        assert!(log.append(MUX_LOG, "one\n"));
        assert!(log.append(MUX_LOG, "two\n"));
        assert!(log.append(MUX3_LOG, "other file\n"));
        assert_eq!(read(&dir, MUX_LOG), "one\ntwo\n");
        assert_eq!(read(&dir, MUX3_LOG), "other file\n");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn rotate_removes_only_when_over_limit() {
        let dir = scratch("rotate");
        let log = Logger::with_dir(&dir);
        assert!(log.append(MUX3_LOG, "0123456789")); // 10 bytes
        log.rotate_if_over(MUX3_LOG, 10); // C: `size > limit` — not over yet
        assert!(dir.join(MUX3_LOG).exists());
        log.rotate_if_over(MUX3_LOG, 9);
        assert!(!dir.join(MUX3_LOG).exists());
        log.rotate_if_over("never-created.log", 0); // missing file: no-op
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn unusable_directory_is_reported_not_fatal() {
        let log = Logger::with_dir("/nonexistent-mux3-log-dir/x");
        assert!(!log.append(MUX_LOG, "text"));
    }
}
