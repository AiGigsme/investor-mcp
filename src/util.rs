//! Small shared helpers: number parsing, URL encoding, UTC date/time math.

use serde_json::Value;
use std::time::{SystemTime, UNIX_EPOCH};

/// Full-day NYSE/Nasdaq holidays. Unscheduled closures are not modeled.
pub fn is_market_holiday(date: &str) -> bool {
    let Some((y, m, d)) = parse_date(date) else {
        return false;
    };
    let day = days_from_civil(y, m, d);
    let wd = weekday_from_days(day);
    // Saturday holidays close Friday (except New Year's Day), Sunday ones Monday.
    let observed = |hm: u32, hd: u32| {
        let h = days_from_civil(y, hm, hd);
        match weekday_from_days(h) {
            6 if hm != 1 => day == h - 1,
            0 => day == h + 1,
            _ => day == h,
        }
    };
    let nth_monday = |n: u32| wd == 1 && (d - 1) / 7 + 1 == n;
    // Good Friday, from the anonymous Gregorian Easter algorithm.
    let (a, b, c) = (y % 19, y / 100, y % 100);
    let h = (19 * a + b - b / 4 - (b - (b + 8) / 25 + 1) / 3 + 15) % 30;
    let l = (32 + 2 * (b % 4) + 2 * (c / 4) - h - c % 4) % 7;
    let k = h + l - 7 * ((a + 11 * h + 22 * l) / 451) + 114;
    let easter = days_from_civil(y, (k / 31) as u32, (k % 31 + 1) as u32);
    observed(1, 1)
        || (m == 1 && nth_monday(3))
        || (m == 2 && nth_monday(3))
        || day == easter - 2
        || (m == 5 && wd == 1 && d > 24)
        || observed(6, 19)
        || observed(7, 4)
        || (m == 9 && nth_monday(1))
        || (m == 11 && wd == 4 && (d - 1) / 7 + 1 == 4)
        || observed(12, 25)
}

/// Round to 6 decimal places and replace non-finite values with 0.
pub fn clean(x: f64) -> f64 {
    if x.is_finite() {
        let r = (x * 1_000_000.0).round() / 1_000_000.0;
        if r == 0.0 {
            0.0
        } else {
            r
        }
    } else {
        0.0
    }
}

/// Round to a fixed number of decimal places; non-finite values become 0.
pub fn round_to(x: f64, digits: i32) -> f64 {
    if !x.is_finite() {
        return 0.0;
    }
    let m = 10f64.powi(digits);
    let r = (x * m).round() / m;
    if r == 0.0 {
        0.0
    } else {
        r
    }
}

pub fn clamp(x: f64, lo: f64, hi: f64) -> f64 {
    if x < lo {
        lo
    } else if x > hi {
        hi
    } else {
        x
    }
}

/// Read a number from a JSON value that may be a number or a numeric string.
pub fn as_f64(v: &Value) -> Option<f64> {
    match v {
        Value::Number(n) => n.as_f64().filter(|x| x.is_finite()),
        Value::String(s) => s.trim().parse::<f64>().ok().filter(|x| x.is_finite()),
        _ => None,
    }
}

pub fn vf(v: &Value, key: &str) -> Option<f64> {
    v.get(key).and_then(as_f64)
}

pub fn vs(v: &Value, key: &str) -> Option<String> {
    v.get(key).and_then(|x| x.as_str()).map(|s| s.to_string())
}

/// Percent-encode a query component.
pub fn urlencode(s: &str) -> String {
    let mut out = String::with_capacity(s.len() * 2);
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{b:02X}")),
        }
    }
    out
}

/// Truncate to at most `max` characters, appending an ellipsis when cut.
pub fn truncate_chars(s: &str, max: usize) -> String {
    if s.chars().count() <= max {
        return s.to_string();
    }
    let mut out: String = s.chars().take(max.saturating_sub(1)).collect();
    out.push('…');
    out
}

/// Write bytes atomically to a file with owner-only permissions (0600 file /
/// 0700 parent directory on Unix). Creates parent directories as needed.
pub fn write_private_atomic(path: &std::path::Path, bytes: &[u8]) -> Result<(), String> {
    use std::fs;
    use std::io::Write;
    if let Some(parent) = path.parent() {
        fs::create_dir_all(parent)
            .map_err(|e| format!("could not create {}: {e}", parent.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = fs::set_permissions(parent, fs::Permissions::from_mode(0o700));
        }
    }
    let name = path.file_name().and_then(|x| x.to_str()).unwrap_or("file");
    let tmp = path.with_file_name(format!(".{name}.tmp-{}", std::process::id()));
    let result = (|| -> Result<(), String> {
        let mut f = fs::File::create(&tmp)
            .map_err(|e| format!("could not create {}: {e}", tmp.display()))?;
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let _ = f.set_permissions(fs::Permissions::from_mode(0o600));
        }
        f.write_all(bytes)
            .map_err(|e| format!("could not write {}: {e}", tmp.display()))?;
        f.sync_all().ok();
        drop(f);
        fs::rename(&tmp, path).map_err(|e| format!("could not replace {}: {e}", path.display()))?;
        Ok(())
    })();
    if result.is_err() {
        let _ = fs::remove_file(&tmp);
    }
    result
}

pub fn now_unix() -> f64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs_f64())
        .unwrap_or(0.0)
}

/// Days since 1970-01-01 for a proleptic Gregorian date (Howard Hinnant's algorithm).
pub fn days_from_civil(y: i64, m: u32, d: u32) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = if y >= 0 { y } else { y - 399 } / 400;
    let yoe = y - era * 400;
    let mp = (m as i64 + 9) % 12;
    let doy = (153 * mp + 2) / 5 + d as i64 - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Inverse of `days_from_civil`: returns (year, month, day).
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let m = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (y + if m <= 2 { 1 } else { 0 }, m, d)
}

/// Parse "YYYY-MM-DD" into (year, month, day).
pub fn parse_date(s: &str) -> Option<(i64, u32, u32)> {
    let s = s.trim();
    let mut it = s.split('-');
    let y: i64 = it.next()?.parse().ok()?;
    let m: u32 = it.next()?.parse().ok()?;
    let d: u32 = it.next()?.parse().ok()?;
    if !(1..=12).contains(&m) || !(1..=31).contains(&d) {
        return None;
    }
    Some((y, m, d))
}

/// Parse an ISO-8601 timestamp (e.g. `2026-12-27T01:00:00Z`) or a bare date
/// (`2026-12-27`, treated as midnight UTC) into Unix seconds.
pub fn parse_iso_unix(s: &str) -> Option<f64> {
    let s = s.trim();
    if s.len() < 10 {
        return None;
    }
    let (y, m, d) = parse_date(&s[..10])?;
    let base = days_from_civil(y, m, d) as f64 * 86_400.0;
    if s.len() == 10 {
        return Some(base);
    }
    let rest = s[10..].trim_start_matches(['T', 't', ' ']);
    // Split an optional numeric timezone offset from the time portion.
    let (time_part, offset_secs) = match rest.find(['+', '-']) {
        Some(i) if i > 0 => {
            let tz = &rest[i..];
            let sign = if tz.starts_with('-') { -1.0 } else { 1.0 };
            let hm: Vec<&str> = tz[1..].split(':').collect();
            let hh: f64 = hm.first().and_then(|x| x.parse().ok()).unwrap_or(0.0);
            let mm: f64 = hm.get(1).and_then(|x| x.parse().ok()).unwrap_or(0.0);
            (&rest[..i], sign * (hh * 3600.0 + mm * 60.0))
        }
        Some(0) => {
            // Negative timezone offset with no time (unusual); treat as UTC.
            (rest, 0.0)
        }
        _ => (rest.trim_end_matches(['Z', 'z']), 0.0),
    };
    let mut parts = time_part.split(':');
    let hh: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let mm: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    let ss: f64 = parts.next().and_then(|x| x.parse().ok()).unwrap_or(0.0);
    Some(base + hh * 3600.0 + mm * 60.0 + ss - offset_secs)
}

pub fn ymd_from_unix(ts: f64) -> (i64, u32, u32) {
    civil_from_days((ts / 86_400.0).floor() as i64)
}

/// Current UTC date as (year, month, day).
pub fn today_ymd() -> (i64, u32, u32) {
    ymd_from_unix(now_unix())
}

/// Whole days from today's UTC date to a target `YYYY-MM-DD` date.
pub fn days_until_date(date: &str, now_ts: f64) -> Option<i64> {
    let (y, m, d) = parse_date(date)?;
    let target = days_from_civil(y, m, d);
    let (ny, nm, nd) = ymd_from_unix(now_ts);
    let today = days_from_civil(ny, nm, nd);
    Some(target - today)
}

pub fn format_iso(ts: f64) -> String {
    let days = (ts / 86_400.0).floor() as i64;
    let rem = ts - days as f64 * 86_400.0;
    let (y, m, d) = civil_from_days(days);
    let total = rem.floor() as i64;
    let (hh, mm, ss) = (total / 3600, (total % 3600) / 60, total % 60);
    format!("{y:04}-{m:02}-{d:02}T{hh:02}:{mm:02}:{ss:02}Z")
}

pub fn now_iso() -> String {
    format_iso(now_unix())
}

/// Decode the handful of HTML/XML entities found in feeds and social posts.
pub fn decode_entities(s: &str) -> String {
    let mut out = s
        .replace("&amp;", "&")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&#x27;", "'")
        .replace("&apos;", "'")
        .replace("&nbsp;", " ");
    // Numeric entities: &#NN; and &#xHH;
    while let Some(start) = out.find("&#") {
        let Some(semi_rel) = out[start..].find(';') else {
            break;
        };
        let end = start + semi_rel;
        let body = &out[start + 2..end];
        let decoded = if let Some(hex) = body.strip_prefix(['x', 'X']) {
            u32::from_str_radix(hex, 16).ok().and_then(char::from_u32)
        } else {
            body.parse::<u32>().ok().and_then(char::from_u32)
        };
        match decoded {
            Some(c) => out.replace_range(start..=end, &c.to_string()),
            None => break,
        }
    }
    out
}

// ---------- US/Eastern market-time helpers ----------

/// Weekday for a day count since the Unix epoch: 0 = Sunday … 6 = Saturday.
pub fn weekday_from_days(days: i64) -> u32 {
    (days + 4).rem_euclid(7) as u32
}

pub fn weekday_name(weekday: u32) -> &'static str {
    match weekday % 7 {
        0 => "Sunday",
        1 => "Monday",
        2 => "Tuesday",
        3 => "Wednesday",
        4 => "Thursday",
        5 => "Friday",
        _ => "Saturday",
    }
}

/// Day-of-month of the Nth given weekday (0=Sun) in a month.
fn nth_weekday_of_month(year: i64, month: u32, weekday: u32, n: u32) -> u32 {
    let first_wd = weekday_from_days(days_from_civil(year, month, 1));
    let delta = (weekday + 7 - first_wd) % 7;
    1 + delta + (n - 1) * 7
}

/// UTC offset in seconds for US Eastern Time (EST = -5h, EDT = -4h).
/// DST runs from the 2nd Sunday of March 02:00 EST to the 1st Sunday of
/// November 02:00 EDT.
pub fn eastern_offset_seconds(unix: f64) -> i64 {
    let year = ymd_from_unix(unix).0;
    let start_day = nth_weekday_of_month(year, 3, 0, 2);
    let start_ts = days_from_civil(year, 3, start_day) as f64 * 86_400.0 + 7.0 * 3600.0;
    let end_day = nth_weekday_of_month(year, 11, 0, 1);
    let end_ts = days_from_civil(year, 11, end_day) as f64 * 86_400.0 + 6.0 * 3600.0;
    if unix >= start_ts && unix < end_ts {
        -4 * 3600
    } else {
        -5 * 3600
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EasternTime {
    pub date: String,
    pub year: i64,
    pub month: u32,
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub weekday: u32,
    pub minutes_of_day: u32,
}

/// Convert Unix seconds into US/Eastern wall-clock fields.
pub fn eastern_time(unix: f64) -> EasternTime {
    let local = unix + eastern_offset_seconds(unix) as f64;
    let days = (local / 86_400.0).floor() as i64;
    let secs = (local - days as f64 * 86_400.0).floor() as i64;
    let (year, month, day) = civil_from_days(days);
    let hour = (secs / 3600) as u32;
    let minute = ((secs % 3600) / 60) as u32;
    let second = (secs % 60) as u32;
    EasternTime {
        date: format!("{year:04}-{month:02}-{day:02}"),
        year,
        month,
        day,
        hour,
        minute,
        second,
        weekday: weekday_from_days(days),
        minutes_of_day: hour * 60 + minute,
    }
}

/// e.g. `2026-12-26 21:50 ET`
pub fn format_eastern(unix: f64) -> String {
    let et = eastern_time(unix);
    format!("{} {:02}:{:02} ET", et.date, et.hour, et.minute)
}

/// Add calendar days to a `YYYY-MM-DD` date.
pub fn date_add_days(date: &str, days: i64) -> Option<String> {
    let (y, m, d) = parse_date(date)?;
    let (ny, nm, nd) = civil_from_days(days_from_civil(y, m, d) + days);
    Some(format!("{ny:04}-{nm:02}-{nd:02}"))
}

/// Weekday of a `YYYY-MM-DD` date (0 = Sunday … 6 = Saturday).
pub fn date_weekday(date: &str) -> Option<u32> {
    let (y, m, d) = parse_date(date)?;
    Some(weekday_from_days(days_from_civil(y, m, d)))
}

/// Number of calendar days from `from` to `to` (`to - from`).
pub fn days_between(from: &str, to: &str) -> Option<i64> {
    let (y1, m1, d1) = parse_date(from)?;
    let (y2, m2, d2) = parse_date(to)?;
    Some(days_from_civil(y2, m2, d2) - days_from_civil(y1, m1, d1))
}

/// Previous weekday strictly before `date` (weekends skipped; holidays not modeled).
pub fn previous_weekday(date: &str) -> Option<String> {
    let mut cur = date_add_days(date, -1)?;
    for _ in 0..10 {
        if matches!(date_weekday(&cur), Some(1..=5)) {
            return Some(cur);
        }
        cur = date_add_days(&cur, -1)?;
    }
    None
}

/// Next weekday strictly after `date` (weekends skipped; holidays not modeled).
pub fn next_weekday(date: &str) -> Option<String> {
    let mut cur = date_add_days(date, 1)?;
    for _ in 0..10 {
        if matches!(date_weekday(&cur), Some(1..=5)) {
            return Some(cur);
        }
        cur = date_add_days(&cur, 1)?;
    }
    None
}

/// Next US trading session strictly after `date` (weekends and modeled
/// exchange holidays skipped).
pub fn next_trading_session(date: &str) -> Option<String> {
    let mut d = next_weekday(date)?;
    for _ in 0..12 {
        if !is_market_holiday(&d) {
            return Some(d);
        }
        d = next_weekday(&d)?;
    }
    Some(d)
}

/// The next US trading weekday in ET (weekends and modeled exchange holidays
/// skipped). After 16:00 ET on a trading day the next trading day is returned.
/// Returns `(session_date, is_today)`.
pub fn next_session_date(unix: f64) -> (String, bool) {
    let et = eastern_time(unix);
    let mut add = 0i64;
    loop {
        let wd = (et.weekday as i64 + add).rem_euclid(7) as u32;
        if add == 0 && (1..=5).contains(&wd) && et.hour >= 16 {
            add += 1;
            continue;
        }
        if (1..=5).contains(&wd) {
            let target = date_add_days(&et.date, add).unwrap_or_else(|| et.date.clone());
            if is_market_holiday(&target) {
                add += 1;
                continue;
            }
            return (target, add == 0);
        }
        add += 1;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn market_holidays() {
        for d in [
            "2026-01-01",
            "2026-01-19",
            "2026-02-16",
            "2026-04-03",
            "2026-05-25",
            "2026-06-19",
            "2026-07-03",
            "2026-09-07",
            "2026-11-26",
            "2026-12-25",
            "2027-01-01",
            "2027-03-26",
            "2027-06-18",
            "2027-07-05",
            "2027-12-24",
        ] {
            assert!(is_market_holiday(d), "{d}");
        }
        // 2022-01-01 fell on a Saturday and markets opened on Friday.
        for d in ["2026-12-28", "2021-12-31", "2026-07-06", "2027-05-24"] {
            assert!(!is_market_holiday(d), "{d}");
        }
    }

    #[test]
    fn civil_roundtrip_and_epoch() {
        assert_eq!(days_from_civil(1970, 1, 1), 0);
        assert_eq!(days_from_civil(2000, 1, 1), 10_957);
        for z in [-1000, 0, 10_957, 20_000, 25_000] {
            let (y, m, d) = civil_from_days(z);
            assert_eq!(days_from_civil(y, m, d), z);
        }
        assert_eq!(civil_from_days(0), (1970, 1, 1));
    }

    #[test]
    fn iso_parsing_handles_offsets_and_fractions() {
        assert_eq!(parse_iso_unix("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(parse_iso_unix("1970-01-01T01:00:00+01:00"), Some(0.0));
        assert_eq!(parse_iso_unix("1970-01-01T00:00:00.5Z"), Some(0.5));
        assert_eq!(
            parse_iso_unix("2026-12-27"),
            Some(86_400.0 * days_from_civil(2026, 12, 27) as f64)
        );
        assert!(parse_iso_unix("nope").is_none());
    }

    #[test]
    fn format_iso_roundtrips() {
        let ts = 1_798_337_400.0;
        let s = format_iso(ts);
        assert_eq!(parse_iso_unix(&s), Some(ts));
    }

    #[test]
    fn urlencode_and_truncate() {
        assert_eq!(urlencode("a b+c/d&e"), "a%20b%2Bc%2Fd%26e");
        assert_eq!(truncate_chars("hello", 10), "hello");
        assert_eq!(truncate_chars("hello world", 6), "hello…");
    }

    #[test]
    fn numeric_helpers() {
        assert_eq!(as_f64(&serde_json::json!("1.5")), Some(1.5));
        assert_eq!(as_f64(&serde_json::json!(2)), Some(2.0));
        assert_eq!(as_f64(&serde_json::json!(null)), None);
        assert_eq!(round_to(1.23456, 2), 1.23);
        assert_eq!(clean(f64::NAN), 0.0);
    }

    #[test]
    fn entities_decode() {
        assert_eq!(
            decode_entities("it&#39;s &amp; ok &#x1F600;"),
            "it's & ok 😀"
        );
    }

    #[test]
    fn eastern_time_handles_est_edt_and_weekends() {
        // 2026-12-27T02:50Z = Saturday 21:50 EST
        let sat = parse_iso_unix("2026-12-27T02:50:00Z").unwrap();
        let et = eastern_time(sat);
        assert_eq!(et.date, "2026-12-26");
        assert_eq!(et.hour, 21);
        assert_eq!(et.weekday, 6);
        assert_eq!(eastern_offset_seconds(sat), -5 * 3600);
        assert_eq!(next_session_date(sat), ("2026-12-28".to_string(), false));
        // Monday 10:00 EST is today's session
        let mon = parse_iso_unix("2026-12-28T15:00:00Z").unwrap();
        assert_eq!(next_session_date(mon), ("2026-12-28".to_string(), true));
        // Monday 16:30 EST rolls to Tuesday
        let mon_late = parse_iso_unix("2026-12-28T21:30:00Z").unwrap();
        assert_eq!(
            next_session_date(mon_late),
            ("2026-12-29".to_string(), false)
        );
        // Friday after close rolls over the weekend to Monday
        let fri_late = parse_iso_unix("2026-12-26T00:30:00Z").unwrap(); // Fri 19:30 EST
        assert_eq!(
            next_session_date(fri_late),
            ("2026-12-28".to_string(), false)
        );
        // Summer: EDT (-4)
        let jul = parse_iso_unix("2026-07-15T16:00:00Z").unwrap();
        let etj = eastern_time(jul);
        assert_eq!(etj.hour, 12);
        assert_eq!(eastern_offset_seconds(jul), -4 * 3600);
        // Day before DST start is still EST; DST start 2026-03-08 02:00 EST = 07:00Z
        assert_eq!(
            eastern_offset_seconds(parse_iso_unix("2026-03-08T06:59:00Z").unwrap()),
            -5 * 3600
        );
        assert_eq!(
            eastern_offset_seconds(parse_iso_unix("2026-03-08T07:00:00Z").unwrap()),
            -4 * 3600
        );
        assert_eq!(format_eastern(sat), "2026-12-26 21:50 ET");
        assert_eq!(date_add_days("2026-12-28", 7).unwrap(), "2027-01-04");
        // Holidays are skipped: Thu 2026-12-31 after close -> Mon 2027-01-04
        // (Fri Jan 1 is New Year's Day, then the weekend).
        let new_year_eve_late = parse_iso_unix("2026-12-31T22:30:00Z").unwrap(); // 17:30 EST
        assert_eq!(
            next_session_date(new_year_eve_late),
            ("2027-01-04".to_string(), false)
        );
        // Thursday 10:00 EST on New Year's Eve is still today's session.
        let new_year_eve_open = parse_iso_unix("2026-12-31T15:00:00Z").unwrap();
        assert_eq!(
            next_session_date(new_year_eve_open),
            ("2026-12-31".to_string(), true)
        );
    }
}
