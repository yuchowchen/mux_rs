use chrono::{DateTime, NaiveDateTime, Utc};

/// Convert milliseconds since epoch to a formatted time string
pub fn get_time_and_date(milliseconds: u64) -> String {
    let seconds = (milliseconds / 1000) as i64;
    let naive = NaiveDateTime::from_timestamp_opt(seconds, 0).unwrap_or_default();
    let datetime: DateTime<Utc> = DateTime::from_naive_utc_and_offset(naive, Utc);
    datetime.format("%Y-%m-%d %H:%M:%S UTC").to_string()
}

/// Convert nanoseconds since 2000-01-01 to DateTime
/// The C code uses: 946656000000000000 (2000-01-01 in nanoseconds) + 28800000000000 (8 hour offset)
pub fn dc_time_to_datetime(nanoseconds: u64) -> String {
    const YEAR_2000_NS: u64 = 946656000000000000;
    const OFFSET_8H_NS: u64 = 28800000000000;
    
    let unix_ns = YEAR_2000_NS + OFFSET_8H_NS + nanoseconds;
    let seconds = (unix_ns / 1000000000) as i64;
    let subsec_nanos = (unix_ns % 1000000000) as u32;
    
    let naive = NaiveDateTime::from_timestamp_opt(seconds, subsec_nanos).unwrap_or_default();
    let datetime: DateTime<Utc> = DateTime::from_naive_utc_and_offset(naive, Utc);
    datetime.format("%Y-%m-%d %H:%M:%S.%3f UTC").to_string()
}

/// Get current DC time in nanoseconds (since 2000-01-01 with 8 hour offset)
pub fn get_current_dc_time() -> u64 {
    const YEAR_2000_NS: u64 = 946656000000000000;
    const OFFSET_8H_NS: u64 = 28800000000000;
    
    let now = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap();
    let unix_ns = now.as_secs() * 1000000000 + now.subsec_nanos() as u64;
    
    unix_ns.saturating_sub(YEAR_2000_NS).saturating_sub(OFFSET_8H_NS)
}
