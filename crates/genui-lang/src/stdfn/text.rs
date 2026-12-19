//! Text and number formatting, in US English as the original does.

use std::sync::OnceLock;

use regex::Regex;

use super::decimal::Decimal;
use super::{read, text_value, too_long, too_many, Args, MAX_ITEMS, R};
use crate::eval::MAX_STRING_BYTES;
use crate::number::{is_js_whitespace, js_round, number_to_string};
use crate::value::Value;

pub fn call(name: &str, a: &Args) -> R {
    match name {
        "Format" => format_number(a),
        "Join" => join(a),
        "Plural" => {
            let (n, word) = (a.num("n")?, a.text("word")?);
            let count = if n.is_finite() {
                plain(n, 0, 2)
            } else {
                number_to_string(n).replace("Infinity", "\u{221e}")
            };
            Ok(text_value(match a.opt_text("plural") {
                _ if n.abs() == 1.0 => format!("{count} {word}"),
                Some(p) => format!("{count} {p}"),
                None => format!("{count} {word}s"),
            }))
        }
        "Pad" => pad(a),
        "Upper" => Ok(text_value(a.text("text")?.to_uppercase())),
        "Lower" => Ok(text_value(a.text("text")?.to_lowercase())),
        "Trim" => Ok(text_value(a.text("text")?.trim_matches(is_js_whitespace))),
        "Capitalize" => {
            static FIRST: OnceLock<Option<Regex>> = OnceLock::new();
            // JavaScript's `\s`, spelled out: Rust's has other characters.
            let re = FIRST.get_or_init(|| {
                Regex::new(
                    r#"(^|[\t\n\x0B\x0C\r \u{A0}\u{1680}\u{2000}-\u{200A}\u{2028}\u{2029}\u{202F}\u{205F}\u{3000}\u{FEFF}\-(/"])(\p{L})"#,
                )
                .ok()
            });
            let re = re.as_ref().ok_or("the pattern does not compile")?;
            let out = re.replace_all(a.text("text")?, |c: &regex::Captures<'_>| {
                format!("{}{}", &c[1], c[2].to_uppercase())
            });
            Ok(text_value(out))
        }
        "Split" => {
            let (text, sep) = (a.text("text")?, a.opt_text("sep").unwrap_or(","));
            let mut out = Vec::new();
            let mut add = |part: &str| {
                let part = part.trim_matches(is_js_whitespace);
                if !part.is_empty() {
                    out.push(text_value(part));
                }
                out.len() <= MAX_ITEMS
            };
            let fits = if sep.is_empty() {
                text.char_indices()
                    .all(|(i, c)| add(&text[i..i + c.len_utf8()]))
            } else {
                text.split(sep).all(&mut add)
            };
            if fits {
                Ok(Value::Array(out))
            } else {
                Err(too_many())
            }
        }
        "Replace" => {
            let (text, find, to) = (a.text("text")?, a.text("find")?, a.text("replacement")?);
            if find.is_empty() {
                return Ok(text_value(text));
            }
            // Sized first: a megabyte of "a" times a megabyte of replacement must not be built.
            let grown = text.matches(find).count().saturating_mul(to.len());
            if grown > MAX_STRING_BYTES {
                return Err(too_long());
            }
            Ok(text_value(text.replace(find, to)))
        }
        "Duration" => duration(a),
        "Default" => {
            let empty = match a.opt("value") {
                None => true,
                Some(Value::Str(s)) => s.is_empty(),
                Some(Value::Num(n)) => n.is_nan(),
                Some(_) => false,
            };
            let fallback = a.any("fallback")?;
            Ok(if empty { fallback } else { a.any("value")? }.clone())
        }
        _ => Err(format!("no implementation for @{name}")),
    }
}

fn sign(n: f64) -> &'static str {
    // Zero too: the original prints "-0" for a small loss, which says it is not a gain.
    if n.is_sign_negative() {
        "-"
    } else {
        ""
    }
}

/// `n` with commas and from `min` to `max` decimals.
fn plain(n: f64, min: usize, max: i32) -> String {
    let d = Decimal::shortest(n).round(max);
    format!("{}{}", sign(n), d.plain(min, 4))
}

fn format_number(a: &Args) -> R {
    let value = a.num("value")?;
    if !value.is_finite() {
        return Err("value is not a finite number".into());
    }
    let decimals = match a.opt_num("decimals") {
        Some(d) if d.is_nan() => return Err("decimals is not a number".into()),
        d => d.map(|d| d.trunc().clamp(0.0, 10.0) as i32),
    };
    let currency = a.opt_text("currency");
    // `decimals` caps the digits. Only currency pads to it, so 600 never reads "600.0".
    Ok(text_value(match a.opt_text("kind").unwrap_or("number") {
        "currency" => {
            let d = decimals.unwrap_or(2);
            let body = Decimal::shortest(value).round(d).plain(d as usize, 4);
            format!("{}{}{body}", sign(value), symbol(currency))
        }
        "percent" => format!("{}%", plain(value, 0, decimals.unwrap_or(1))),
        "compact" => {
            let money = currency.filter(|c| !c.is_empty()).map(|c| symbol(Some(c)));
            format!(
                "{}{}{}",
                sign(value),
                money.unwrap_or_default(),
                compact(value, decimals.unwrap_or(1))
            )
        }
        _ => plain(value, 0, decimals.unwrap_or(2)),
    }))
}

/// 12.3K, 1.2M. Rounding can reach the next unit: 999,950 is 1M, not 1000K.
fn compact(value: f64, places: i32) -> String {
    let d = Decimal::shortest(value);
    let mut unit = ((d.int_len() - 1).max(0) / 3).min(4);
    let mut shown = d.clone().shift(unit * 3).round(places);
    if shown.int_len() > 3 && unit < 4 {
        unit += 1;
        shown = d.shift(unit * 3).round(places);
    }
    let suffix = ["", "K", "M", "B", "T"][unit as usize];
    format!("{}{suffix}", shown.plain(0, 5))
}

/// A currency's US English symbol, with a space after one that ends in a letter. Text that is
/// no code reads as USD.
fn symbol(code: Option<&str>) -> String {
    let upper = code.unwrap_or("USD").to_uppercase();
    let code = if upper.len() == 3 && upper.bytes().all(|b| b.is_ascii_uppercase()) {
        upper.as_str()
    } else {
        "USD"
    };
    let s = match code {
        "USD" => "$",
        "AUD" => "A$",
        "BRL" => "R$",
        "CAD" => "CA$",
        "CNY" => "CN\u{a5}",
        "EUR" => "\u{20ac}",
        "GBP" => "\u{a3}",
        "HKD" => "HK$",
        "ILS" => "\u{20aa}",
        "INR" => "\u{20b9}",
        "JPY" => "\u{a5}",
        "KRW" => "\u{20a9}",
        "MXN" => "MX$",
        "NZD" => "NZ$",
        "PHP" => "\u{20b1}",
        "TWD" => "NT$",
        "VND" => "\u{20ab}",
        "XAF" => "FCFA",
        "XCD" => "EC$",
        "XCG" => "Cg.",
        "XOF" => "F\u{202f}CFA",
        "XPF" => "CFPF",
        "XXX" => "\u{a4}",
        // The newest locale data has a sign for SAR (U+20C1) that most fonts cannot draw.
        other => other,
    };
    if s.ends_with(|c: char| c.is_alphabetic() || c == '.') {
        format!("{s}\u{a0}")
    } else {
        s.to_string()
    }
}

/// `JSON.stringify` of plain data.
fn json_text(v: &Value, out: &mut String) {
    let quoted = |s: &str| serde_json::to_string(s).unwrap_or_default();
    match v {
        Value::Bool(b) => *out += if *b { "true" } else { "false" },
        Value::Num(n) if n.is_finite() => *out += &number_to_string(*n),
        Value::Str(s) | Value::Binding(s) => *out += &quoted(s),
        Value::Array(a) => {
            out.push('[');
            for (i, x) in a.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                json_text(x, out);
            }
            out.push(']');
        }
        Value::Object(m) => {
            out.push('{');
            for (i, (k, x)) in m.iter().enumerate() {
                if i > 0 {
                    out.push(',');
                }
                *out += &quoted(k);
                out.push(':');
                json_text(x, out);
            }
            out.push('}');
        }
        _ => *out += "null",
    }
}

fn join(a: &Args) -> R {
    let sep = a.opt_text("sep").unwrap_or(", ");
    let field = a.opt_text("field").unwrap_or("");
    let mut out = String::new();
    let mut first = true;
    for item in a.list("list")? {
        let v = read(item, field);
        if v.is_nullish() {
            continue;
        }
        if !first {
            out += sep;
        }
        first = false;
        match v {
            Value::Str(s) => out += &s,
            Value::Bool(_) | Value::Num(_) | Value::Binding(_) => out += &v.to_js_string(),
            v => json_text(&v, &mut out),
        }
        if out.len() > MAX_STRING_BYTES {
            return Err(too_long());
        }
    }
    Ok(text_value(out))
}

fn pad(a: &Args) -> R {
    let value = a.any("value")?.to_js_string();
    let fill = a.opt_text("char").filter(|c| !c.is_empty()).unwrap_or("0");
    // Counted in UTF-16 units, as `padStart` does.
    let units: Vec<u16> = value.encode_utf16().collect();
    let target = a.num("length")?.trunc().clamp(0.0, 1000.0) as usize;
    let missing = target.saturating_sub(units.len());
    if missing == 0 {
        return Ok(text_value(value));
    }
    let padded: Vec<u16> = fill
        .encode_utf16()
        .cycle()
        .take(missing)
        .chain(units)
        .collect();
    Ok(text_value(String::from_utf16_lossy(&padded)))
}

fn duration(a: &Args) -> R {
    let seconds = a.num("seconds")?;
    if !seconds.is_finite() {
        return Err("seconds is not a finite number".into());
    }
    let sign = if seconds < 0.0 { "-" } else { "" };
    let total = js_round(seconds.abs());
    let h = (total / 3600.0).floor();
    let m = ((total % 3600.0) / 60.0).floor() as u32;
    let s = (total % 60.0) as u32;
    let hours = number_to_string(h);
    Ok(text_value(if a.opt_text("style") == Some("clock") {
        if h > 0.0 {
            format!("{sign}{hours}:{m:02}:{s:02}")
        } else {
            format!("{sign}{m}:{s:02}")
        }
    } else if h > 0.0 {
        match m {
            0 => format!("{sign}{hours}h"),
            _ => format!("{sign}{hours}h {m}m"),
        }
    } else if m > 0 {
        match s {
            0 => format!("{sign}{m}m"),
            _ => format!("{sign}{m}m {s:02}s"),
        }
    } else {
        format!("{sign}{s}s")
    }))
}

/// JavaScript's `x.toFixed(places)`.
pub fn to_fixed_text(x: f64, places: i32) -> String {
    if x.abs() >= 1e21 {
        return number_to_string(x);
    }
    let d = Decimal::exact(x).round(places);
    // (-0).toFixed() has no sign, but a small loss keeps it.
    let sign = if x < 0.0 { "-" } else { "" };
    format!("{sign}{}", d.plain(places.max(0) as usize, usize::MAX))
}

/// JavaScript's `x.toLocaleString("en-US", options)`. What it would print differently is an
/// error: another language, or an option genui does not know.
pub fn format_locale(x: f64, args: &[Value]) -> Result<String, String> {
    match args.first() {
        None | Some(Value::Null) => {}
        Some(Value::Str(s)) if s == "en-US" || s == "en" => {}
        Some(_) => return Err("only \"en-US\" is supported".into()),
    }
    let none = indexmap::IndexMap::new();
    let options = match args.get(1) {
        None | Some(Value::Null) => &none,
        Some(Value::Object(o)) => o,
        Some(_) => return Err("options must be an object".into()),
    };
    let (mut style, mut code, mut min, mut max) = ("decimal", None, None, None);
    for (k, v) in options {
        match (k.as_str(), v) {
            (_, Value::Null) => {}
            ("style", Value::Str(s)) => style = s,
            ("currency", Value::Str(s)) => code = Some(s.as_str()),
            ("minimumFractionDigits", Value::Num(n)) if (0.0..=20.0).contains(n) => min = Some(*n),
            ("maximumFractionDigits", Value::Num(n)) if (0.0..=20.0).contains(n) => max = Some(*n),
            _ => return Err(format!("the option `{k}` is not supported")),
        }
    }
    let (low, high): (f64, f64) = match style {
        "decimal" => (0.0, 3.0),
        "percent" => (0.0, 0.0),
        // Yen, won and the like have no smaller coin.
        "currency" => match code.map(str::to_uppercase).as_deref() {
            None => return Err("a currency needs `currency`".into()),
            Some("JPY" | "KRW" | "VND" | "XAF" | "XOF" | "XPF") => (0.0, 0.0),
            Some(_) => (2.0, 2.0),
        },
        s => return Err(format!("the style `{s}` is not supported")),
    };
    let (min, max) = match (min, max) {
        (Some(a), Some(b)) if a > b => return Err("the digits are out of order".into()),
        (Some(a), b) => (a, b.unwrap_or(high.max(a))),
        (None, b) => {
            let b = b.unwrap_or(high);
            (low.min(b), b)
        }
    };
    let shift = if style == "percent" { 2 } else { 0 };
    let body = Decimal::shortest(x)
        .shift(-shift)
        .round(max as i32)
        .plain(min as usize, 4);
    Ok(match style {
        "percent" => format!("{}{body}%", sign(x)),
        "currency" => format!("{}{}{body}", sign(x), symbol(code)),
        _ => format!("{}{body}", sign(x)),
    })
}
