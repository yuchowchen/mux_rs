//! Process-wide panic hook that writes structured crash reports (timestamp,
//! PID, thread, source location, message, and backtrace) to both `stderr` and
//! `$MUX3_LOG_DIR/mux3_panic.log`.
//!
//! Uses a dedicated panic log file rather than `mux_3.log` so normal logs stay
//! byte-for-byte diffable against the C server, and avoids panicking I/O calls
//! (`eprintln!`) inside the hook so a closed stderr pipe cannot abort before
//! the report is written to disk.

use std::any::Any;
use std::backtrace::{Backtrace, BacktraceStatus};
use std::fmt::Write as _;
use std::io::{self, Write as _};
use std::panic::{self, Location};
use std::thread;

use crate::applog::{self, Logger};
use crate::dctime;

/// Install the panic hook for `program`, logging unhandled panics to `stderr`
/// and `log`'s [`applog::PANIC_LOG`].
pub fn install(program: &'static str, log: Logger) {
    panic::set_hook(Box::new(move |info| {
        let bt = Backtrace::force_capture();
        let report = format_report(program, payload_message(info.payload()), info.location(), &bt);

        let mut stderr = io::stderr().lock();
        let _ = stderr.write_all(report.as_bytes());
        if let Err(e) = log.try_append(applog::PANIC_LOG, &report) {
            let path = log.path(applog::PANIC_LOG);
            let _ = writeln!(stderr, "{program}: cannot write {}: {e}", path.display());
        }
        let _ = stderr.flush();
    }));
}

fn payload_message(payload: &(dyn Any + Send)) -> &str {
    if let Some(s) = payload.downcast_ref::<&str>() {
        s
    } else if let Some(s) = payload.downcast_ref::<String>() {
        s.as_str()
    } else {
        "<non-string panic payload>"
    }
}

fn format_report(
    program: &str,
    message: &str,
    location: Option<&Location<'_>>,
    backtrace: &Backtrace,
) -> String {
    let time = dctime::asctime_now();
    let current = thread::current();
    let thread_name = current.name().unwrap_or("<unnamed>");
    let pid = std::process::id();

    let mut report = String::with_capacity(512);
    let _ = writeln!(report, "==================== PANIC ====================");
    let _ = writeln!(report, "Time:     {}", time.trim_end());
    let _ = writeln!(report, "Program:  {program} (pid {pid})");
    let _ = writeln!(report, "Thread:   {thread_name} ({:?})", current.id());
    match location {
        Some(loc) => {
            let _ = writeln!(report, "Location: {}:{}:{}", loc.file(), loc.line(), loc.column());
        }
        None => {
            let _ = writeln!(report, "Location: <unknown>");
        }
    }
    let _ = writeln!(report, "Message:  {message}");
    let _ = writeln!(report, "Backtrace:");
    if backtrace.status() == BacktraceStatus::Captured {
        let _ = write!(report, "{backtrace}");
        if !report.ends_with('\n') {
            report.push('\n');
        }
    } else {
        let _ = writeln!(report, "  <unavailable>");
    }
    let _ = writeln!(report, "===============================================");
    report
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn payload_message_extracts_str_string_and_other() {
        let static_str: &(dyn Any + Send) = &"boom";
        assert_eq!(payload_message(static_str), "boom");

        let owned = String::from("owned boom");
        let owned_ref: &(dyn Any + Send) = &owned;
        assert_eq!(payload_message(owned_ref), "owned boom");

        let number: &(dyn Any + Send) = &42u32;
        assert_eq!(payload_message(number), "<non-string panic payload>");
    }

    #[test]
    fn format_report_includes_metadata_and_backtrace() {
        let bt = Backtrace::force_capture();
        let report = format_report("mux3", "test panic", Some(Location::caller()), &bt);
        assert!(report.contains("==================== PANIC ===================="));
        assert!(report.contains("Program:  mux3 (pid "));
        assert!(report.contains("Location: "));
        assert!(report.contains("Message:  test panic"));
        assert!(report.contains("Backtrace:\n"));
        assert!(report.ends_with("===============================================\n"));
    }

    #[test]
    fn installed_hook_writes_panic_log_on_panic() {
        let dir = std::env::temp_dir().join(format!("mux3-panichook-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).expect("create scratch dir");

        let prev = panic::take_hook();
        install("mux3-test", Logger::with_dir(&dir));

        let res = thread::Builder::new()
            .name("panic-worker".to_string())
            .spawn(|| panic!("simulated crash"))
            .expect("spawn thread")
            .join();

        panic::set_hook(prev);
        assert!(res.is_err());

        let content = std::fs::read_to_string(dir.join(applog::PANIC_LOG))
            .expect("panic log should exist");
        assert!(content.contains("Program:  mux3-test (pid "));
        assert!(content.contains("Thread:   panic-worker ("));
        assert!(content.contains("Message:  simulated crash"));
        assert!(content.contains("Backtrace:\n"));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
