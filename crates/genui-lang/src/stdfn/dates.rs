//! Calendar dates. `YYYY-MM-DD` is a day with no time zone; a timestamp or an ISO date-time is
//! read in the user's zone, which the app supplies (`Env::offsets`).

use super::{text_value, Args, Env, R};
use crate::number::is_js_whitespace;
use crate::value::Value;

const DAY: i64 = 86_400_000;
/// The largest instant an ECMAScript `Date` holds.
pub const MAX_MS: f64 = 8.64e15;

const MONTHS: [&str; 12] = [
    "January",
    "February",
    "March",
    "April",
    "May",
    "June",
    "July",
    "August",
    "September",
    "October",
    "November",
    "December",
];
// 1970-01-01 was a Thursday.
const WEEKDAYS: [&str; 7] = [
    "Thursday",
    "Friday",
    "Saturday",
    "Sunday",
    "Monday",
    "Tuesday",
    "Wednesday",
];

#[derive(Debug, Clone, PartialEq)]
pub enum DateError {
    Invalid(String),
    /// Not the model's mistake: callers that skip bad dates must still report this one.
    NoZone,
}

impl From<DateError> for String {
    fn from(e: DateError) -> String {
        match e {
            DateError::Invalid(s) => {
                let s: String = s.chars().take(40).collect();
                format!("invalid date \"{s}\"")
            }
            DateError::NoZone => "the app did not set a time zone".into(),
        }
    }
}

/// A calendar day (days since 1970-01-01) and, for a timestamp, the wall clock in the user's
/// zone (milliseconds since 1970-01-01 00:00 there).
#[derive(Debug, Clone, Copy)]
pub struct Parsed {
    pub day: i64,
    local: Option<i64>,
}

/// Days since 1970-01-01 of a proleptic Gregorian date. `m` is 1 to 12.
fn days(y: i64, m: i64, d: i64) -> i64 {
    // Howard Hinnant's algorithm: years start in March, so a leap day is the last one.
    let y = if m <= 2 { y - 1 } else { y };
    let era = y.div_euclid(400);
    let yoe = y - era * 400;
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + doy - 719_468
}

/// Year, month (1 to 12) and day of a day number.
pub fn civil(day: i64) -> (i64, i64, i64) {
    let z = day + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let (d, m) = (doy - (153 * mp + 2) / 5 + 1, (mp + 2) % 12 + 1);
    (yoe + era * 400 + i64::from(m <= 2), m, d)
}

fn month_len(y: i64, m: i64) -> i64 {
    match m {
        2 if (y % 4 == 0 && y % 100 != 0) || y % 400 == 0 => 29,
        2 => 28,
        4 | 6 | 9 | 11 => 30,
        _ => 31,
    }
}

/// The first day of a month, counting months past December into later years.
pub fn month_start(y: i64, m: i64) -> i64 {
    days(y + (m - 1).div_euclid(12), (m - 1).rem_euclid(12) + 1, 1)
}

/// Days since the Monday of the week.
pub fn since_monday(day: i64) -> i64 {
    (day + 3).rem_euclid(7)
}

/// `toISOString().slice(0, 10)`: a year outside 0 to 9999 takes seven characters, so its day
/// is cut off, as in the original.
pub fn iso_day(day: i64) -> Result<String, String> {
    if (day * DAY) as f64 > MAX_MS || ((day * DAY) as f64) < -MAX_MS {
        return Err("the date is out of range".into());
    }
    let (y, m, d) = civil(day);
    Ok(if (0..=9999).contains(&y) {
        format!("{y:04}-{m:02}-{d:02}")
    } else {
        let sign = if y < 0 { '-' } else { '+' };
        format!("{sign}{:06}-{m:02}", y.abs())
    })
}

impl Env {
    /// The zone's offset at an instant, in milliseconds.
    fn offset(&self, ms: i64) -> Result<i64, DateError> {
        let i = self.offsets.partition_point(|(from, _)| *from <= ms as f64);
        let at = self.offsets.get(i.saturating_sub(1));
        at.map(|(_, minutes)| (minutes * 60_000.0).round() as i64)
            .ok_or(DateError::NoZone)
    }

    /// The instant of a wall clock time. A time that happens twice is the first; one the clock
    /// skips counts on from the offset before the change. ECMA-262 says the same.
    fn instant(&self, local: i64) -> Result<i64, DateError> {
        let before = self.offset(local - DAY)?;
        let after = self.offset(local + DAY)?;
        let late = local - after;
        Ok(
            if self.offset(local - before)? != before && self.offset(late)? == after {
                late
            } else {
                local - before
            },
        )
    }
}

pub fn parse(env: &Env, v: &Value) -> Result<Parsed, DateError> {
    match v {
        Value::Num(n) => at_instant(env, n.trunc(), || crate::number::number_to_string(*n)),
        Value::Str(s) => parse_text(env, s),
        v => Err(DateError::Invalid(v.to_js_string())),
    }
}

fn at_instant(env: &Env, ms: f64, shown: impl Fn() -> String) -> Result<Parsed, DateError> {
    if ms.is_nan() || ms.abs() > MAX_MS {
        return Err(DateError::Invalid(shown()));
    }
    let local = ms as i64 + env.offset(ms as i64)?;
    let day = local.div_euclid(DAY);
    // The first instant is a day earlier west of Greenwich, and that day has no `Date`.
    if ((day * DAY) as f64) < -MAX_MS {
        return Err(DateError::Invalid(shown()));
    }
    Ok(Parsed {
        day,
        local: Some(local),
    })
}

fn parse_text(env: &Env, s: &str) -> Result<Parsed, DateError> {
    let invalid = || DateError::Invalid(s.to_string());
    let t = s.trim_matches(is_js_whitespace);
    // A plain date first. `Date.UTC` reads years 0 to 99 as 1900 to 1999, and so does this.
    let b = t.as_bytes();
    if b.len() == 10 && b[4] == b'-' && b[7] == b'-' {
        let parts = (digits(&t[..4]), digits(&t[5..7]), digits(&t[8..]));
        if let (Some(y), Some(m), Some(d)) = parts {
            let y = if y < 100 { 1900 + y } else { y };
            if !(1..=12).contains(&m) || d < 1 || d > month_len(y, m) {
                return Err(invalid());
            }
            return Ok(Parsed {
                day: days(y, m, d),
                local: None,
            });
        }
    }
    let (local, offset) = iso_time(t).or_else(|| written(t)).ok_or_else(invalid)?;
    let ms = match offset {
        Some(minutes) => local - minutes * 60_000,
        None => env.instant(local)?,
    };
    at_instant(env, ms as f64, || s.to_string())
}

fn digits(s: &str) -> Option<i64> {
    (!s.is_empty() && s.len() <= 9 && s.bytes().all(|b| b.is_ascii_digit()))
        .then(|| s.parse().ok())
        .flatten()
}

/// `hh:mm[:ss[.fff]]` as milliseconds. 24:00 is the end of the day.
fn clock(s: &str) -> Option<i64> {
    let (hms, frac) = s.split_once('.').unwrap_or((s, "0"));
    let two = |p: &str| (p.len() == 2).then(|| digits(p)).flatten();
    let mut parts = hms.split(':');
    let (h, m) = (two(parts.next()?)?, two(parts.next()?)?);
    let sec = match parts.next() {
        Some(p) => two(p)?,
        None if s.contains('.') => return None,
        None => 0,
    };
    if parts.next().is_some() || frac.is_empty() || !frac.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    let ms: i64 = format!("{frac:0<3}").get(..3)?.parse().ok()?;
    let total = ((h * 60 + m) * 60 + sec) * 1000 + ms;
    (m < 60 && sec < 60 && total <= DAY).then_some(total)
}

/// The ECMAScript date-time format, as a wall clock and its offset in minutes. A date alone
/// is UTC; a time without an offset is in the user's zone (`None`).
fn iso_time(t: &str) -> Option<(i64, Option<i64>)> {
    let year_len = match t.as_bytes().first()? {
        b'+' | b'-' => 7,
        _ => 4,
    };
    let (y, rest) = (t.get(..year_len)?, t.get(year_len..)?);
    let year = match y.as_bytes()[0] {
        b'+' => digits(&y[1..])?,
        // Year -0 is not a year.
        b'-' => -digits(&y[1..]).filter(|y| *y != 0)?,
        _ => digits(y)?,
    };
    let (date, time) = match rest.find(['T', 't', ' ']) {
        Some(i) => (&rest[..i], Some(&rest[i + 1..])),
        None => (rest, None),
    };
    let field = |s: &str| (s.len() == 2).then(|| digits(s)).flatten();
    let (m, d) = match date.as_bytes() {
        [] => (1, 1),
        [b'-', _, _] => (field(&date[1..])?, 1),
        [b'-', _, _, b'-', _, _] => (field(date.get(1..3)?)?, field(date.get(4..)?)?),
        _ => return None,
    };
    // With a time, engines let February 30 run on into March. Without one it is refused above.
    let last = if time.is_some() {
        31
    } else {
        month_len(year, m)
    };
    if !(1..=12).contains(&m) || d < 1 || d > last {
        return None;
    }
    let start = days(year, m, d) * DAY;
    let Some(time) = time else {
        return Some((start, Some(0)));
    };
    let (time, offset) = if let Some(t) = time.strip_suffix(['Z', 'z']) {
        (t, Some(0))
    } else if let Some(i) = time.find(['+', '-']) {
        (&time[..i], Some(zone_offset(&time[i..])?))
    } else {
        (time, None)
    };
    Some((start + clock(time)?, offset))
}

/// `+hh:mm` or `+hhmm` in minutes.
fn zone_offset(s: &str) -> Option<i64> {
    let sign = match s.as_bytes().first()? {
        b'+' => 1,
        b'-' => -1,
        _ => return None,
    };
    let d = s[1..].replace(':', "");
    let n = (d.len() == 4).then(|| digits(&d)).flatten()?;
    (n / 100 < 24 && n % 100 < 60).then_some(sign * (n / 100 * 60 + n % 100))
}

/// Dates as people and mail headers write them: `10/9/2026`, `October 9, 2026 9:30 PM`,
/// `Fri, 09 Oct 2026 21:30:00 GMT`. JavaScript leaves these to each engine, and engines guess
/// (`"garbage 2026"` is a date to some), so anything else is refused.
fn written(t: &str) -> Option<(i64, Option<i64>)> {
    let t = t.replace(',', " ");
    let mut words: Vec<&str> = t.split_whitespace().collect();
    if words.len() > 8 {
        return None;
    }
    let named = |w: &str, names: &[&str]| {
        let w = w.trim_end_matches('.').to_ascii_lowercase();
        let hit = |n: &&str| w.len() >= 3 && n.to_ascii_lowercase().starts_with(&w);
        names.iter().position(hit)
    };
    if named(words.first()?, &WEEKDAYS).is_some() {
        words.remove(0);
    }
    let year = |w: &str| {
        let y = digits(w)?;
        match w.len() {
            2 => Some(if y < 50 { 2000 + y } else { 1900 + y }),
            4 => Some(y),
            _ => None,
        }
    };
    let (y, m, d, used) = if words.first()?.contains('/') {
        let p: Vec<&str> = words[0].split('/').collect();
        let [a, b, c] = p[..] else { return None };
        // Month first, as in the US; 2026/10/9 puts the year first.
        let (m, d, y) = if a.len() == 4 { (b, c, a) } else { (a, b, c) };
        (year(y)?, digits(m)?, digits(d)?, 1)
    } else {
        let [a, b, y, ..] = words[..] else {
            return None;
        };
        let (month, day) = match named(a, &MONTHS) {
            Some(m) => (m, b),
            None => (named(b, &MONTHS)?, a),
        };
        let day = day.trim_end_matches(|c: char| c.is_ascii_alphabetic());
        (year(y)?, month as i64 + 1, digits(day)?, 3)
    };
    if !(1..=12).contains(&m) || d < 1 || d > month_len(y, m) {
        return None;
    }
    let mut ms = days(y, m, d) * DAY;
    let mut rest = words[used..]
        .iter()
        .copied()
        .filter(|w| *w != "at")
        .peekable();
    if let Some(time) = rest.next() {
        let padded = if time.find(':') == Some(1) {
            format!("0{time}")
        } else {
            time.to_string()
        };
        let mut c = clock(&padded)?;
        if let Some(half) = rest
            .peek()
            .map(|w| w.to_ascii_lowercase())
            .filter(|w| w == "am" || w == "pm")
        {
            rest.next();
            let hour = c / 3_600_000;
            if !(1..=12).contains(&hour) {
                return None;
            }
            c += (if hour == 12 { -12 } else { 0 } + if half == "pm" { 12 } else { 0 }) * 3_600_000;
        }
        ms += c;
    }
    let offset = match rest.next() {
        None => None,
        Some("GMT" | "UTC" | "Z") => Some(0),
        Some(w) => Some(zone_offset(
            w.strip_prefix("GMT")
                .or_else(|| w.strip_prefix("UTC"))
                .unwrap_or(w),
        )?),
    };
    rest.next().is_none().then_some((ms, offset))
}

fn format_date(p: Parsed, style: &str) -> R {
    let (y, m, d) = civil(p.day);
    // Years before 1 count back as BC, and US English leaves the era out.
    let y = if y > 0 { y } else { 1 - y };
    let month = MONTHS[(m - 1) as usize];
    let weekday = WEEKDAYS[p.day.rem_euclid(7) as usize];
    let time = {
        let minutes = p.local.map_or(0, |l| l.rem_euclid(DAY) / 60_000);
        let (h, min) = (minutes / 60, minutes % 60);
        let half = if h < 12 { "AM" } else { "PM" };
        format!("{}:{min:02} {half}", (h + 11) % 12 + 1)
    };
    Ok(text_value(match style {
        "iso" => iso_day(p.day)?,
        "short" => format!("{} {d}", &month[..3]),
        "long" => format!("{weekday}, {month} {d}, {y}"),
        "weekday" => weekday[..3].to_string(),
        "month" => format!("{} {y}", &month[..3]),
        "time" => time,
        "datetime" => format!("{} {d} at {time}", &month[..3]),
        _ => format!("{} {d}, {y}", &month[..3]),
    }))
}

pub fn call(env: &Env, name: &str, a: &Args) -> R {
    let now = || env.now_ms.ok_or("the app did not set the current time");
    let date = |k: &str| -> Result<Parsed, String> { Ok(parse(env, a.any(k)?)?) };
    // A whole number of days or months small enough that no sum overflows.
    let count = |k: &str| -> Result<i64, String> {
        let n = a.num(k)?.trunc();
        if n.abs() <= 1e9 {
            Ok(n as i64)
        } else {
            Err(format!("`{k}` is out of range"))
        }
    };
    match name {
        "Now" => {
            let ms = now()? as i64;
            let (y, m, d) = civil(ms.div_euclid(DAY));
            let t = ms.rem_euclid(DAY);
            let year = match y {
                0..=9999 => format!("{y:04}"),
                y if y < 0 => format!("-{:06}", -y),
                y => format!("+{y:06}"),
            };
            Ok(text_value(format!(
                "{year}-{m:02}-{d:02}T{:02}:{:02}:{:02}.{:03}Z",
                t / 3_600_000,
                t / 60_000 % 60,
                t / 1000 % 60,
                t % 1000
            )))
        }
        "Today" => Ok(text_value(iso_day(
            parse(env, &Value::Num(now()?)).map_err(String::from)?.day,
        )?)),
        "FormatDate" => format_date(date("date")?, a.opt_text("style").unwrap_or("date")),
        "AddDays" => Ok(text_value(iso_day(date("date")?.day + count("days")?)?)),
        "AddMonths" => {
            let (y, m, d) = civil(date("date")?.day);
            let first = month_start(y, m + count("months")?);
            let (y, m, _) = civil(first);
            Ok(text_value(iso_day(first + d.min(month_len(y, m)) - 1)?))
        }
        "DaysBetween" => Ok(Value::Num((date("to")?.day - date("from")?.day) as f64)),
        "MonthsBetween" => {
            let (y1, m1, d1) = civil(date("from")?.day);
            let (y2, m2, d2) = civil(date("to")?.day);
            let mut n = (y2 - y1) * 12 + (m2 - m1);
            if n > 0 && d2 < d1 {
                n -= 1;
            }
            if n < 0 && d2 > d1 {
                n += 1;
            }
            Ok(Value::Num(n as f64))
        }
        "StartOf" => {
            let day = date("date")?.day;
            let (y, m, _) = civil(day);
            Ok(text_value(iso_day(match a.text("unit")? {
                "week" => day - since_monday(day),
                "month" => month_start(y, m),
                _ => month_start(y, 1),
            })?))
        }
        _ => Err(format!("no implementation for @{name}")),
    }
}
