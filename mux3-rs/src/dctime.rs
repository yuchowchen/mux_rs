//! TwinCAT DC time conversion helpers — replaces `Linuxtimestamp.h`.
//!
//! TwinCAT DC time is nanoseconds since 2000-01-01T00:00:00Z. The original C
//! code folded a UTC+8 (CST) offset into the epoch constant:
//! `946656000000000000 + 28800000000000 == 946684800000000000`.

use std::mem::MaybeUninit;
use std::time::{SystemTime, UNIX_EPOCH};

/// Unix nanoseconds of the TwinCAT DC epoch (2000-01-01T00:00:00Z).
pub const DC_EPOCH_UNIX_NS: u64 = 946_684_800_000_000_000;

/// Current wall clock in Unix nanoseconds (0 if the clock is before 1970).
pub fn unix_ns_now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_nanos() as u64)
        .unwrap_or(0)
}

/// Express Unix nanoseconds in the TwinCAT DC frame of reference.
#[inline]
pub fn unix_ns_to_dc(unix_ns: u64) -> u64 {
    unix_ns.wrapping_sub(DC_EPOCH_UNIX_NS)
}

/// TwinCAT DC nanoseconds -> Unix nanoseconds.
#[inline]
pub fn dc_to_unix_ns(dc: u64) -> u64 {
    dc.wrapping_add(DC_EPOCH_UNIX_NS)
}

/// TwinCAT DC nanoseconds -> Unix milliseconds (matches the C code's
/// `GetTimeAndDate((offsets + dwDataTime) / 1000000)`).
#[inline]
pub fn dc_to_unix_ms(dc: u64) -> u64 {
    dc_to_unix_ns(dc) / 1_000_000
}

/// Apply the server's clock adjustment: `frameDCtime2 = frameDCtime1 - dT`
/// with the C expression's `uint64_t` (wrapping) arithmetic.
#[inline]
pub fn adjust_dc(dc: u64, d_t: i64) -> u64 {
    dc.wrapping_sub(d_t as u64)
}

/// `asctime(localtime(now))`.
pub fn asctime_now() -> String {
    asctime_from_unix_ms(unix_ns_now() / 1_000_000)
}

/// `asctime(localtime(unix_ms / 1000))` — same
/// `"Www Mmm dd hh:mm:ss yyyy\n"` format as C `asctime()`.
pub fn asctime_from_unix_ms(unix_ms: u64) -> String {
    let secs = unix_ms / 1000;
    let t = secs as libc::time_t;
    let mut tm = MaybeUninit::<libc::tm>::uninit();
    // SAFETY: `t`/`tm` are valid locals; localtime_r needs no locking and
    // initialises `tm` on success (its contents on failure are not read).
    let info = unsafe { libc::localtime_r(&t, tm.as_mut_ptr()) };
    if info.is_null() {
        return format!("<invalid time {secs}>\n");
    }
    // SAFETY: `localtime_r` returned non-NULL, so `tm` is initialised.
    asctime(unsafe { tm.assume_init() })
}

/// C `asctime()` formatting of a broken-down local time:
/// `"%.3s %.3s%3d %.2d:%.2d:%.2d %d\n"` — day right-justified in 3.
fn asctime(tm: libc::tm) -> String {
    const WDAYS: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
    const MONTHS: [&str; 12] = [
        "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
    ];
    let wday = tm.tm_wday.rem_euclid(7) as usize;
    let mon = tm.tm_mon.rem_euclid(12) as usize;
    format!(
        "{} {}{:>3} {:02}:{:02}:{:02} {}\n",
        WDAYS[wday],
        MONTHS[mon],
        tm.tm_mday,
        tm.tm_hour,
        tm.tm_min,
        tm.tm_sec,
        1900 + tm.tm_year
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A zeroed `libc::tm` with the fields `asctime()` uses set.
    fn tm(wday: i32, mon: i32, mday: i32, hour: i32, min: i32, sec: i32, year: i32) -> libc::tm {
        let mut tm: libc::tm = unsafe { MaybeUninit::zeroed().assume_init() };
        tm.tm_wday = wday;
        tm.tm_mon = mon;
        tm.tm_mday = mday;
        tm.tm_hour = hour;
        tm.tm_min = min;
        tm.tm_sec = sec;
        tm.tm_year = year;
        tm
    }

    #[test]
    fn dc_epoch_is_2000_01_01() {
        assert_eq!(DC_EPOCH_UNIX_NS, 946_656_000_000_000_000 + 28_800_000_000_000);
        assert_eq!(DC_EPOCH_UNIX_NS, 946_684_800 * 1_000_000_000);
        assert_eq!(unix_ns_to_dc(DC_EPOCH_UNIX_NS), 0);
    }

    #[test]
    fn dc_round_trip() {
        let ns = 1_765_700_000_123_456_789;
        assert_eq!(dc_to_unix_ns(unix_ns_to_dc(ns)), ns);
        assert_eq!(dc_to_unix_ns(15_000_000_000), DC_EPOCH_UNIX_NS + 15_000_000_000);
        // Truncating division, as in C; the epoch is a whole number of ms.
        assert_eq!(dc_to_unix_ms(1_501_999_999), DC_EPOCH_UNIX_NS / 1_000_000 + 1501);
    }

    #[test]
    fn adjust_dc_wraps_like_c_unsigned_arithmetic() {
        assert_eq!(adjust_dc(1_000, 300), 700);
        assert_eq!(adjust_dc(1_000, -300), 1_300);
        assert_eq!(adjust_dc(1, 3), u64::MAX - 1);
        // Same result as the `(frame_dc as i64).wrapping_sub(d_t) as u64` form.
        for (dc, d_t) in [(u64::MAX, 1), (0, -1), (7, 1 << 40), (1 << 63, -(1 << 62))] {
            assert_eq!(adjust_dc(dc, d_t), (dc as i64).wrapping_sub(d_t) as u64);
        }
    }

    #[test]
    fn asctime_matches_c_format() {
        // "%.3s %.3s%3d %.2d:%.2d:%.2d %d\n": the day is right-justified in 3.
        assert_eq!(asctime(tm(6, 0, 1, 0, 0, 0, 100)), "Sat Jan  1 00:00:00 2000\n");
        assert_eq!(asctime(tm(4, 11, 31, 23, 59, 59, 125)), "Thu Dec 31 23:59:59 2025\n");
        assert_eq!(asctime(tm(0, 0, 10, 12, 7, 5, 0)), "Sun Jan 10 12:07:05 1900\n");
    }

    #[test]
    fn asctime_now_ends_with_newline_and_has_c_length() {
        // "Www Mmm dd hh:mm:ss yyyy\n" = 24 characters + newline.
        let s = asctime_now();
        assert_eq!(s.len(), 25);
        assert!(s.ends_with('\n'));
    }
}
