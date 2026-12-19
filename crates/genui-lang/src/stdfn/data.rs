//! Shape rows for charts.

use std::cmp::Ordering;
use std::collections::BTreeMap;

use indexmap::IndexMap;

use super::decimal::to_fixed;
use super::{dates, finite, read, text_value, to_num, Args, Env, MAX_ITEMS, R};
use crate::number::{is_js_whitespace, number_to_string};
use crate::value::Value;

/// Most cells `@Pivot` builds. More could not be paid for, and must not be allocated first.
const MAX_CELLS: usize = 100_000;

pub fn call(env: &Env, name: &str, a: &Args) -> R {
    match name {
        "GroupBy" => {
            let agg = Agg::of(a);
            Ok(Value::Array(
                groups(a.list("rows")?, a.text("key")?)
                    .into_iter()
                    .map(|(k, rows)| pair(k.value(), agg.over(&rows)))
                    .collect(),
            ))
        }
        "Pivot" => pivot(a),
        "Top" => {
            let (rows, field) = (a.list("rows")?, a.text("field")?);
            let asc = a.opt_text("direction") == Some("asc");
            let mut ranked: Vec<(Option<f64>, &Value)> =
                rows.iter().map(|r| (to_num(&read(r, field)), r)).collect();
            // `to_num` gives finite numbers only, so this order is total. Rows without a
            // number go last, and the sort is stable.
            ranked.sort_by(|(x, _), (y, _)| match (x, y) {
                (Some(x), Some(y)) if asc => x.partial_cmp(y).unwrap_or(Ordering::Equal),
                (Some(x), Some(y)) => y.partial_cmp(x).unwrap_or(Ordering::Equal),
                _ => x.is_none().cmp(&y.is_none()),
            });
            let n = a.num("n")?.max(0.0) as usize;
            Ok(Value::Array(
                ranked.into_iter().take(n).map(|(_, r)| r.clone()).collect(),
            ))
        }
        "Between" => {
            let field = a.text("field")?;
            let (min, max) = (a.opt("min").map(Key::new), a.opt("max").map(Key::new));
            let mut out = Vec::new();
            for row in a.list("rows")? {
                let v = read(row, field);
                if v.is_nullish() {
                    continue;
                }
                let v = Key::new(&v);
                let from = match &min {
                    Some(m) => v.compare(m, env)? != Ordering::Less,
                    None => true,
                };
                if from
                    && match &max {
                        Some(m) => v.compare(m, env)? != Ordering::Greater,
                        None => true,
                    }
                {
                    out.push(row.clone());
                }
            }
            Ok(Value::Array(out))
        }
        "Bucket" => bucket(env, a),
        "Cumulative" => {
            let (rows, field) = (a.list("rows")?, a.text("field")?);
            let mut total = 0.0;
            Ok(map_field(rows, field, |_, v| {
                total += v;
                total
            }))
        }
        "MovingAvg" => {
            let (rows, field) = (a.list("rows")?, a.text("field")?);
            let w = a.num("window")?.trunc();
            if w.is_nan() || w < 1.0 {
                return Err("window must be at least 1".into());
            }
            let w = w as usize;
            let values: Vec<f64> = rows
                .iter()
                .map(|r| to_num(&read(r, field)).unwrap_or(0.0))
                .collect();
            Ok(map_field(rows, field, |i, _| {
                let span = &values[(i + 1).saturating_sub(w)..=i];
                span.iter().sum::<f64>() / span.len() as f64
            }))
        }
        "Change" => match a.num("previous")? {
            // No previous value is normal while data loads, so it is null without an error.
            0.0 => Ok(Value::Null),
            previous => finite((a.num("current")? - previous) / previous.abs() * 100.0),
        },
        "Histogram" => histogram(a),
        "Stats" => {
            let values = a.numbers("values")?;
            let n = values.len();
            let mut sorted = values.clone();
            sorted.sort_by(f64::total_cmp);
            let mean = values.iter().sum::<f64>() / n.max(1) as f64;
            let spread: f64 = values.iter().map(|v| (v - mean) * (v - mean)).sum();
            let (min, max, median) = match n {
                0 => (0.0, 0.0, 0.0),
                _ if n % 2 == 1 => (sorted[0], sorted[n - 1], sorted[n / 2]),
                _ => {
                    let middle = (sorted[n / 2 - 1] + sorted[n / 2]) / 2.0;
                    (sorted[0], sorted[n - 1], middle)
                }
            };
            Ok(object([
                ("count", n as f64),
                ("min", min),
                ("max", max),
                ("mean", mean),
                ("median", median),
                ("stdev", (spread / n.max(1) as f64).sqrt()),
            ]))
        }
        _ => Err(format!("no implementation for @{name}")),
    }
}

fn object<const N: usize>(entries: [(&str, f64); N]) -> Value {
    Value::Object(
        entries
            .into_iter()
            .map(|(k, v)| (k.to_string(), Value::Num(v)))
            .collect(),
    )
}

fn pair(key: Value, value: f64) -> Value {
    Value::Object(IndexMap::from([
        ("key".to_string(), key),
        ("value".to_string(), Value::Num(value)),
    ]))
}

/// How a group becomes one number.
struct Agg<'a> {
    how: &'a str,
    field: &'a str,
}

impl<'a> Agg<'a> {
    fn of(a: &Args<'a>) -> Self {
        let field = a.opt_text("field").unwrap_or("");
        let default = if field.is_empty() { "count" } else { "sum" };
        Agg {
            how: a.opt_text("agg").unwrap_or(default),
            field,
        }
    }

    fn over(&self, rows: &[&Value]) -> f64 {
        if self.how == "count" {
            return rows.len() as f64;
        }
        let values: Vec<f64> = rows
            .iter()
            .filter_map(|r| to_num(&read(r, self.field)))
            .collect();
        if values.is_empty() {
            return 0.0;
        }
        let sum = || values.iter().sum::<f64>();
        match self.how {
            "avg" => sum() / values.len() as f64,
            "min" => values.iter().copied().fold(f64::INFINITY, f64::min),
            "max" => values.iter().copied().fold(f64::NEG_INFINITY, f64::max),
            _ => sum(),
        }
    }
}

/// A group's key. The number 1 and the text "1" are two groups, as in a JavaScript `Map`.
#[derive(PartialEq, Eq, Hash, Clone)]
enum GroupKey {
    /// Bits of the number, with -0 as 0.
    Num(u64),
    Text(String),
}

impl GroupKey {
    fn new(v: &Value) -> Self {
        match v {
            Value::Num(n) => GroupKey::Num((n + 0.0).to_bits()),
            v if v.is_nullish() => GroupKey::Text("Unknown".into()),
            Value::Str(s) if s.is_empty() => GroupKey::Text("Unknown".into()),
            v => GroupKey::Text(v.to_js_string()),
        }
    }

    fn value(&self) -> Value {
        match self {
            GroupKey::Num(b) => Value::Num(f64::from_bits(*b)),
            GroupKey::Text(s) => text_value(s.as_str()),
        }
    }

    fn name(&self) -> String {
        match self {
            GroupKey::Num(b) => number_to_string(f64::from_bits(*b)),
            GroupKey::Text(s) => s.clone(),
        }
    }
}

/// Rows by key, in first-seen order.
fn groups<'v>(
    rows: impl IntoIterator<Item = &'v Value>,
    key: &str,
) -> IndexMap<GroupKey, Vec<&'v Value>> {
    let mut out: IndexMap<GroupKey, Vec<&Value>> = IndexMap::new();
    for row in rows {
        out.entry(GroupKey::new(&read(row, key)))
            .or_default()
            .push(row);
    }
    out
}

fn pivot(a: &Args) -> R {
    let (rows, row_key, col_key) = (a.list("rows")?, a.text("rowKey")?, a.text("colKey")?);
    let agg = Agg::of(a);
    let cols: Vec<String> = groups(rows, col_key).keys().map(GroupKey::name).collect();
    let by_row = groups(rows, row_key);
    if cols.len().saturating_mul(by_row.len()) > MAX_CELLS {
        return Err(format!("more than {MAX_CELLS} cells"));
    }
    Ok(Value::Array(
        by_row
            .into_iter()
            .map(|(k, members)| {
                let mut out = IndexMap::from([("key".to_string(), k.value())]);
                for c in &cols {
                    out.insert(c.clone(), Value::Num(0.0));
                }
                for (c, cell) in groups(members, col_key) {
                    out.insert(c.name(), Value::Num(agg.over(&cell)));
                }
                Value::Object(out)
            })
            .collect(),
    ))
}

/// A value to order by: read once, so a long bound is not converted again for each row.
struct Key {
    num: Option<f64>,
    iso: bool,
    value: Value,
    text: Vec<u16>,
}

impl Key {
    fn new(v: &Value) -> Self {
        let iso = match v {
            Value::Str(s) => {
                let b = s.trim_matches(is_js_whitespace).as_bytes();
                b.len() >= 10
                    && b[..10].iter().enumerate().all(|(i, c)| match i {
                        4 | 7 => *c == b'-',
                        _ => c.is_ascii_digit(),
                    })
            }
            _ => false,
        };
        Key {
            num: to_num(v),
            iso,
            value: v.clone(),
            text: v.to_js_string().encode_utf16().collect(),
        }
    }

    /// Numbers by value, a date against a date or a timestamp by day, anything else as text.
    fn compare(&self, o: &Key, env: &Env) -> Result<Ordering, String> {
        if let (Some(x), Some(y)) = (self.num, o.num) {
            return Ok(x.partial_cmp(&y).unwrap_or(Ordering::Equal));
        }
        let dated = |k: &Key| k.iso || k.num.is_some();
        if (self.iso || o.iso) && dated(self) && dated(o) {
            match (dates::parse(env, &self.value), dates::parse(env, &o.value)) {
                (Ok(x), Ok(y)) => return Ok(x.day.cmp(&y.day)),
                // Text order would be a quiet wrong answer here.
                (Err(dates::DateError::NoZone), _) | (_, Err(dates::DateError::NoZone)) => {
                    return Err(dates::DateError::NoZone.into())
                }
                _ => {}
            }
        }
        Ok(self.text.cmp(&o.text))
    }
}

fn bucket(env: &Env, a: &Args) -> R {
    let (field, unit) = (a.text("dateField")?, a.text("unit")?);
    let mut periods: BTreeMap<i64, Vec<&Value>> = BTreeMap::new();
    for row in a.list("rows")? {
        let day = match dates::parse(env, &read(row, field)) {
            Ok(p) => p.day,
            Err(dates::DateError::NoZone) => return Err(dates::DateError::NoZone.into()),
            Err(_) => continue,
        };
        let start = match unit {
            "week" => day - dates::since_monday(day),
            "month" => {
                let (y, m, _) = dates::civil(day);
                dates::month_start(y, m)
            }
            _ => day,
        };
        periods.entry(start).or_default().push(row);
    }
    let next = |start: i64| match unit {
        "week" => start + 7,
        "month" => {
            let (y, m, _) = dates::civil(start);
            dates::month_start(y, m + 1)
        }
        _ => start + 1,
    };
    let agg = Agg::of(a);
    let fill = matches!(agg.how, "sum" | "count");
    let mut out: Vec<Value> = Vec::new();
    let mut expected = None;
    for (start, rows) in &periods {
        // Empty periods count as 0 only where 0 is true: an average of nothing is not 0.
        while fill && expected.is_some_and(|e| e < *start) {
            let e = expected.unwrap_or(*start);
            out.push(pair(label(e, unit)?, 0.0));
            expected = Some(next(e));
            if out.len() > MAX_ITEMS {
                break;
            }
        }
        out.push(pair(label(*start, unit)?, agg.over(rows)));
        expected = Some(next(*start));
        if out.len() > MAX_ITEMS {
            return Err(format!("more than {MAX_ITEMS} periods"));
        }
    }
    Ok(Value::Array(out))
}

fn label(start: i64, unit: &str) -> R {
    let iso = dates::iso_day(start)?;
    Ok(text_value(match unit {
        "month" => iso.get(..7).unwrap_or(&iso),
        _ => &iso,
    }))
}

/// Copy of each row with `field` replaced; field "" maps a list of numbers.
fn map_field(rows: &[Value], field: &str, mut f: impl FnMut(usize, f64) -> f64) -> Value {
    Value::Array(
        rows.iter()
            .enumerate()
            .map(|(i, row)| {
                let v = Value::Num(f(i, to_num(&read(row, field)).unwrap_or(0.0)));
                match row {
                    _ if field.is_empty() => v,
                    Value::Object(m) => {
                        let mut m = m.clone();
                        m.insert(field.to_string(), v);
                        Value::Object(m)
                    }
                    _ => Value::Object(IndexMap::from([(field.to_string(), v)])),
                }
            })
            .collect(),
    )
}

fn histogram(a: &Args) -> R {
    let values = a.numbers("values")?;
    let n = a.num("bins")?.trunc();
    if !(1.0..=500.0).contains(&n) {
        return Err("bins must be from 1 to 500".into());
    }
    let edge = |k: &str, pick: fn(f64, f64) -> f64, empty: f64| {
        a.opt_num(k)
            .or_else(|| values.iter().copied().reduce(pick))
            .unwrap_or(empty)
    };
    let lo = edge("min", f64::min, 0.0);
    let mut hi = edge("max", f64::max, 1.0);
    if hi <= lo {
        hi = lo + 1.0;
    }
    let width = (hi - lo) / n;
    // Enough decimals to tell the bins apart. A width of 0 or infinity has none.
    let decimals = (1.0 - width.log10().floor()).max(0.0);
    if !width.is_finite() || decimals > 100.0 {
        return Err("the range cannot be split into bins".into());
    }
    let mut counts = vec![0.0; n as usize];
    for v in values.iter().filter(|v| **v >= lo && **v <= hi) {
        counts[((v - lo) / width).floor().min(n - 1.0) as usize] += 1.0;
    }
    Ok(Value::Array(
        counts
            .into_iter()
            .enumerate()
            .map(|(i, c)| {
                let start = to_fixed(lo + i as f64 * width, decimals as i32);
                pair(text_value(number_to_string(start)), c)
            })
            .collect(),
    ))
}
