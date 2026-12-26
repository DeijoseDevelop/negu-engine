//! Implementación `#![no_std]` de `Date` (`ADR-0046`): aritmética civil
//! exacta (algoritmo de Howard Hinnant), `TimeClip`, parseo ISO-8601/básico y
//! formateo en UTC-0. El reloj de pared se inyecta desde el host en `VmContext`.

extern crate alloc;

use alloc::format;
use alloc::string::String;

pub const MS_PER_SECOND: f64 = 1_000.0;
pub const MS_PER_MINUTE: f64 = 60_000.0;
pub const MS_PER_HOUR: f64 = 3_600_000.0;
pub const MS_PER_DAY: f64 = 86_400_000.0;
pub const MAX_TIME_MS: f64 = 8.64e15;

const DAY_NAMES: [&str; 7] = ["Sun", "Mon", "Tue", "Wed", "Thu", "Fri", "Sat"];
const MONTH_NAMES: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

#[inline]
pub fn time_clip(t: f64) -> f64 {
    if !t.is_finite() || t.abs() > MAX_TIME_MS {
        return f64::NAN;
    }
    let n = crate::math::trunc(t);
    if n == 0.0 { 0.0 } else { n }
}

/// Convierte una fecha civil `(año, mes 1..=12, día 1..=31)` a días desde `1970-01-01`.
#[inline]
pub fn days_from_civil(y: i64, m: i64, d: i64) -> i64 {
    let y = y - if m <= 2 { 1 } else { 0 };
    let era = y.div_euclid(400);
    let yoe = y.rem_euclid(400);
    let m_adj = if m > 2 { m - 3 } else { m + 9 };
    let doy = (153 * m_adj + 2) / 5 + d - 1;
    let doe = yoe * 365 + yoe / 4 - yoe / 100 + doy;
    era * 146_097 + doe - 719_468
}

/// Convierte días desde `1970-01-01` a `(año, mes 1..=12, día 1..=31)`.
#[inline]
pub fn civil_from_days(z: i64) -> (i64, u32, u32) {
    let z = z + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = y + if m <= 2 { 1 } else { 0 };
    (y, m as u32, d as u32)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DateParts {
    pub year: i64,
    /// `0..=11` (convención JS).
    pub month: u32,
    /// `1..=31`.
    pub date: u32,
    /// `0..=6` (0 = domingo).
    pub day: u32,
    pub hour: u32,
    pub minute: u32,
    pub second: u32,
    pub ms: u32,
}

pub fn decompose(t: f64) -> Option<DateParts> {
    if !t.is_finite() {
        return None;
    }
    let ms_total = crate::math::trunc(t) as i64;
    let days = ms_total.div_euclid(86_400_000);
    let tod = ms_total.rem_euclid(86_400_000);
    let (year, month1, date) = civil_from_days(days);
    let day = (days + 4).rem_euclid(7) as u32;
    let hour = (tod / 3_600_000) as u32;
    let rem = tod % 3_600_000;
    let minute = (rem / 60_000) as u32;
    let rem = rem % 60_000;
    let second = (rem / 1_000) as u32;
    let ms = (rem % 1_000) as u32;
    Some(DateParts {
        year,
        month: month1 - 1,
        date,
        day,
        hour,
        minute,
        second,
        ms,
    })
}

pub fn make_time(hour: f64, min: f64, sec: f64, ms: f64) -> f64 {
    if !hour.is_finite() || !min.is_finite() || !sec.is_finite() || !ms.is_finite() {
        return f64::NAN;
    }
    let h = crate::math::trunc(hour);
    let m = crate::math::trunc(min);
    let s = crate::math::trunc(sec);
    let milli = crate::math::trunc(ms);
    h * MS_PER_HOUR + m * MS_PER_MINUTE + s * MS_PER_SECOND + milli
}

pub fn make_day(year: f64, month: f64, date: f64) -> f64 {
    if !year.is_finite() || !month.is_finite() || !date.is_finite() {
        return f64::NAN;
    }
    let y = crate::math::trunc(year);
    let m = crate::math::trunc(month);
    let dt = crate::math::trunc(date);
    let ym = y + crate::math::floor(m / 12.0);
    if !ym.is_finite() || ym.abs() > 1e8 {
        return f64::NAN;
    }
    let mm = ((m % 12.0) + 12.0) % 12.0;
    let base_days = days_from_civil(ym as i64, mm as i64 + 1, 1) as f64;
    base_days + dt - 1.0
}

#[inline]
pub fn make_date(day: f64, time: f64) -> f64 {
    if !day.is_finite() || !time.is_finite() {
        return f64::NAN;
    }
    day * MS_PER_DAY + time
}

pub fn format_iso_year(y: i64) -> String {
    if (0..=9999).contains(&y) {
        format!("{y:04}")
    } else if y < 0 {
        format!("-{:06}", y.unsigned_abs())
    } else {
        format!("+{y:06}")
    }
}

pub fn to_iso_string(t: f64) -> Option<String> {
    let p = decompose(t)?;
    Some(format!(
        "{}-{:02}-{:02}T{:02}:{:02}:{:02}.{:03}Z",
        format_iso_year(p.year),
        p.month + 1,
        p.date,
        p.hour,
        p.minute,
        p.second,
        p.ms
    ))
}

pub fn to_utc_string(t: f64) -> String {
    let Some(p) = decompose(t) else {
        return String::from("Invalid Date");
    };
    let y_str = if p.year < 0 {
        format!("-{:04}", p.year.unsigned_abs())
    } else {
        format!("{:04}", p.year)
    };
    format!(
        "{}, {:02} {} {} {:02}:{:02}:{:02} GMT",
        DAY_NAMES[p.day as usize],
        p.date,
        MONTH_NAMES[p.month as usize],
        y_str,
        p.hour,
        p.minute,
        p.second
    )
}

pub fn to_date_string(t: f64) -> String {
    let Some(p) = decompose(t) else {
        return String::from("Invalid Date");
    };
    format!(
        "{} {} {:02} {:04}",
        DAY_NAMES[p.day as usize], MONTH_NAMES[p.month as usize], p.date, p.year
    )
}

pub fn to_time_string(t: f64) -> String {
    let Some(p) = decompose(t) else {
        return String::from("Invalid Date");
    };
    format!(
        "{:02}:{:02}:{:02} GMT+0000 (Coordinated Universal Time)",
        p.hour, p.minute, p.second
    )
}

pub fn to_string(t: f64) -> String {
    if !t.is_finite() {
        return String::from("Invalid Date");
    }
    format!("{} {}", to_date_string(t), to_time_string(t))
}

fn parse_digits(bytes: &[u8], pos: &mut usize, count: usize) -> Option<i64> {
    if *pos + count > bytes.len() {
        return None;
    }
    let mut val = 0i64;
    for _ in 0..count {
        let b = bytes[*pos];
        if !b.is_ascii_digit() {
            return None;
        }
        val = val * 10 + (b - b'0') as i64;
        *pos += 1;
    }
    Some(val)
}

fn parse_iso_8601(s: &str) -> Option<f64> {
    let b = s.as_bytes();
    let mut pos = 0usize;
    let year = if matches!(b.first(), Some(b'+' | b'-')) {
        let neg = b[0] == b'-';
        pos += 1;
        let y = parse_digits(b, &mut pos, 6)?;
        if neg && y == 0 {
            return None;
        }
        if neg { -y } else { y }
    } else {
        parse_digits(b, &mut pos, 4)?
    };
    let mut month = 1i64;
    let mut day = 1i64;
    if b.get(pos) == Some(&b'-') {
        pos += 1;
        month = parse_digits(b, &mut pos, 2)?;
        if !(1..=12).contains(&month) {
            return None;
        }
        if b.get(pos) == Some(&b'-') {
            pos += 1;
            day = parse_digits(b, &mut pos, 2)?;
            if !(1..=31).contains(&day) {
                return None;
            }
        }
    }
    let mut hour = 0i64;
    let mut min = 0i64;
    let mut sec = 0i64;
    let mut ms = 0i64;
    let mut tz_offset_ms = 0i64;
    if pos < b.len() {
        if !matches!(b[pos], b'T' | b't' | b' ') {
            return None;
        }
        pos += 1;
        hour = parse_digits(b, &mut pos, 2)?;
        if b.get(pos) != Some(&b':') {
            return None;
        }
        pos += 1;
        min = parse_digits(b, &mut pos, 2)?;
        if hour > 24 || min > 59 || (hour == 24 && min != 0) {
            return None;
        }
        if b.get(pos) == Some(&b':') {
            pos += 1;
            sec = parse_digits(b, &mut pos, 2)?;
            if sec > 59 || (hour == 24 && sec != 0) {
                return None;
            }
            if b.get(pos) == Some(&b'.') {
                pos += 1;
                let frac_start = pos;
                let mut scale = 100i64;
                while pos < b.len() && b[pos].is_ascii_digit() {
                    if scale > 0 {
                        ms += ((b[pos] - b'0') as i64) * scale;
                        scale /= 10;
                    }
                    pos += 1;
                }
                if pos == frac_start {
                    return None;
                }
                if hour == 24 && ms != 0 {
                    return None;
                }
            }
        }
        if pos < b.len() {
            match b[pos] {
                b'Z' | b'z' => pos += 1,
                b'+' | b'-' => {
                    let sign = if b[pos] == b'+' { 1i64 } else { -1i64 };
                    pos += 1;
                    let tzh = parse_digits(b, &mut pos, 2)?;
                    let tzm = if b.get(pos) == Some(&b':') {
                        pos += 1;
                        parse_digits(b, &mut pos, 2)?
                    } else if pos + 2 <= b.len() && b[pos].is_ascii_digit() {
                        parse_digits(b, &mut pos, 2)?
                    } else {
                        0
                    };
                    if tzh > 23 || tzm > 59 {
                        return None;
                    }
                    // ISO `Z+02:00` significa tiempo local = UTC + 2h -> UTC = local - 2h.
                    tz_offset_ms = sign * (tzh * 3_600_000 + tzm * 60_000);
                }
                _ => return None,
            }
        }
    }
    if pos != b.len() {
        return None;
    }
    let d = make_day(year as f64, (month - 1) as f64, day as f64);
    let tm = make_time(hour as f64, min as f64, sec as f64, ms as f64);
    Some(time_clip(make_date(d, tm) - tz_offset_ms as f64))
}

fn month_from_name(s: &str) -> Option<i64> {
    let low = s.to_ascii_lowercase();
    for (idx, m) in MONTH_NAMES.iter().enumerate() {
        if low.starts_with(&m.to_ascii_lowercase()) {
            return Some(idx as i64);
        }
    }
    None
}

fn parse_rfc_like(s: &str) -> Option<f64> {
    // Soporta variantes habituales como "Thu, 01 Jan 1970 00:00:00 GMT" o "Jan 1, 1970".
    let tokens: alloc::vec::Vec<&str> = s
        .split(|c: char| c.is_ascii_whitespace() || c == ',' || c == '/')
        .filter(|t| !t.is_empty())
        .collect();
    if tokens.len() < 3 {
        return None;
    }
    let mut year: Option<i64> = None;
    let mut month: Option<i64> = None;
    let mut day: Option<i64> = None;
    let mut hour = 0i64;
    let mut min = 0i64;
    let mut sec = 0i64;
    for tok in tokens {
        if let Some(m) = month_from_name(tok) {
            month = Some(m);
            continue;
        }
        if tok.contains(':') {
            let mut parts = tok.split(':');
            hour = parts.next()?.parse().ok()?;
            min = parts.next()?.parse().ok()?;
            if let Some(sp) = parts.next() {
                sec = sp.parse().ok()?;
            }
            continue;
        }
        if let Ok(n) = tok.parse::<i64>() {
            if tok.len() >= 4 || n > 31 {
                year = Some(n);
            } else if day.is_none() && !(year.is_none() && month.is_none() && n <= 12) {
                day = Some(n);
            } else if month.is_none() && (1..=12).contains(&n) {
                month = Some(n - 1);
            } else if day.is_none() {
                day = Some(n);
            } else if year.is_none() {
                year = Some(if (0..=99).contains(&n) { 1900 + n } else { n });
            }
        }
    }
    let y = year?;
    let m = month?;
    let d = day.unwrap_or(1);
    if !(1..=31).contains(&d) || hour > 24 || min > 59 || sec > 59 {
        return None;
    }
    Some(time_clip(make_date(
        make_day(y as f64, m as f64, d as f64),
        make_time(hour as f64, min as f64, sec as f64, 0.0),
    )))
}

pub fn parse_date_str(input: &str) -> f64 {
    let s = input.trim();
    if s.is_empty() {
        return f64::NAN;
    }
    if let Some(t) = parse_iso_8601(s) {
        return t;
    }
    parse_rfc_like(s).unwrap_or(f64::NAN)
}
