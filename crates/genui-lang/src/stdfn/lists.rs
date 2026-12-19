//! Edit lists held in `$variables`.

use std::collections::HashSet;

use super::decimal::to_precision;
use super::{read, same, too_many, Args, StdHost, MAX_ITEMS, R};
use crate::number::number_to_string;
use crate::value::Value;

pub fn call(host: &StdHost, name: &str, a: &Args) -> R {
    if name == "Range" {
        return range(a);
    }
    // `@Includes` and `@Slice` also take text.
    if let Some(s) = a.opt_text("list") {
        return match name {
            "Includes" => Ok(Value::Bool(s.contains(&a.any("item")?.to_js_string()))),
            "Slice" => {
                // JavaScript counts UTF-16 units; half of a pair becomes U+FFFD.
                let units: Vec<u16> = s.encode_utf16().collect();
                let (from, to) = bounds(a, units.len())?;
                Ok(Value::Str(String::from_utf16_lossy(&units[from..to])))
            }
            _ => Err("`list` is not a list".into()),
        };
    }
    let list = a.list("list")?;
    let out: Vec<Value> = match name {
        "Append" | "Prepend" => {
            let item = std::slice::from_ref(a.any("item")?);
            if name == "Append" {
                join(list, item)?
            } else {
                join(item, list)?
            }
        }
        "Concat" => join(list, a.list("more")?)?,
        "Remove" => {
            let (field, value) = (a.text("field")?, a.any("value")?);
            keep(list, |x| !same(&read(x, field), value))
        }
        "RemoveAt" => {
            let at = a.num("index")?.trunc();
            let at = if at < 0.0 { list.len() as f64 + at } else { at };
            let mut i = 0.0;
            keep(list, |_| {
                i += 1.0;
                i - 1.0 != at
            })
        }
        "Update" => {
            let (field, value) = (a.text("field")?, a.any("value")?);
            let (set, to) = (a.text("setField")?, a.any("setValue")?);
            list.iter()
                .map(|x| match x {
                    Value::Object(m) if same(&read(x, field), value) => {
                        let mut m = m.clone();
                        m.insert(set.to_string(), to.clone());
                        Value::Object(m)
                    }
                    _ => x.clone(),
                })
                .collect()
        }
        "Toggle" => {
            let item = a.any("item")?;
            let rest = keep(list, |x| !same(x, item));
            if rest.len() < list.len() {
                rest
            } else {
                join(list, std::slice::from_ref(item))?
            }
        }
        "Includes" => {
            let item = a.any("item")?;
            return Ok(Value::Bool(list.iter().any(|x| same(x, item))));
        }
        "Find" => {
            let (field, value) = (a.text("field")?, a.any("value")?);
            let found = list.iter().find(|x| same(&read(x, field), value));
            return Ok(found.cloned().unwrap_or(Value::Null));
        }
        "IndexOf" => {
            let item = a.any("item")?;
            let i = list.iter().position(|x| same(x, item));
            return Ok(Value::Num(i.map_or(-1.0, |i| i as f64)));
        }
        "Take" => {
            let n = a.num("n")?.trunc();
            if n >= 0.0 {
                list[..index(n, list.len())].to_vec()
            } else {
                list[index(n, list.len())..].to_vec()
            }
        }
        "Slice" => {
            let (from, to) = bounds(a, list.len())?;
            list[from..to].to_vec()
        }
        "Unique" => {
            let mut seen = HashSet::new();
            keep(list, |x| seen.insert(identity(x)))
        }
        "Reverse" => list.iter().rev().cloned().collect(),
        "Pick" => {
            return Ok(match list.len() {
                0 => Value::Null,
                n => list[host.pick(n)?].clone(),
            })
        }
        "Shuffle" => {
            let mut out = list.to_vec();
            for i in (1..out.len()).rev() {
                let j = host.pick(i + 1)?;
                out.swap(i, j);
            }
            out
        }
        "Flatten" => {
            let total: usize = list
                .iter()
                .map(|x| match x {
                    Value::Array(v) => v.len(),
                    _ => 1,
                })
                .sum();
            if total > MAX_ITEMS {
                return Err(too_many());
            }
            list.iter()
                .flat_map(|x| match x {
                    Value::Array(v) => v.as_slice(),
                    _ => std::slice::from_ref(x),
                })
                .cloned()
                .collect()
        }
        "Chunk" => {
            let n = a.num("size")?.trunc();
            if n.is_nan() || n < 1.0 {
                return Err("size must be 1 or more".into());
            }
            // A float past usize saturates, which is one chunk.
            list.chunks(n as usize)
                .map(|c| Value::Array(c.to_vec()))
                .collect()
        }
        _ => return Err(format!("no implementation for @{name}")),
    };
    Ok(Value::Array(out))
}

fn join(a: &[Value], b: &[Value]) -> Result<Vec<Value>, String> {
    if a.len() + b.len() > MAX_ITEMS {
        return Err(too_many());
    }
    Ok([a, b].concat())
}

fn keep(list: &[Value], mut f: impl FnMut(&Value) -> bool) -> Vec<Value> {
    list.iter().filter(|x| f(x)).cloned().collect()
}

/// `Array.prototype.slice`'s reading of an index: negative counts from the end.
fn index(i: f64, len: usize) -> usize {
    let len = len as f64;
    if i.is_nan() {
        0
    } else if i < 0.0 {
        (len + i).max(0.0) as usize
    } else {
        i.min(len) as usize
    }
}

fn bounds(a: &Args, len: usize) -> Result<(usize, usize), String> {
    let from = index(a.num("start")?.trunc(), len);
    let to = a.opt_num("end").map_or(len, |e| index(e.trunc(), len));
    Ok((from, to.max(from)))
}

/// Text that is equal for the values [`same`] calls equal, so `@Unique` needs no comparison of
/// every pair. At the top level any two simple values with the same text are one.
fn identity(v: &Value) -> String {
    match v {
        Value::Array(_) | Value::Object(_) | Value::Element(_) | Value::Action(_) => {
            let mut out = String::from("{");
            write_identity(v, &mut out);
            out
        }
        _ => format!("={}", v.to_js_string()),
    }
}

fn write_identity(v: &Value, out: &mut String) {
    // Lengths keep `["a", "b"]` apart from `["a,b"]`.
    let entries = |m: &indexmap::IndexMap<String, Value>, out: &mut String| {
        let mut keys: Vec<&String> = m.keys().collect();
        keys.sort();
        for k in keys {
            *out += &format!("{}:{k}", k.len());
            write_identity(&m[k], out);
        }
    };
    match v {
        Value::Null | Value::Dropped => out.push('n'),
        Value::Bool(b) => out.push(if *b { 't' } else { 'f' }),
        Value::Num(n) => {
            let s = number_to_string(*n);
            *out += &format!("s{}:{s}", s.len());
        }
        Value::Str(s) | Value::Binding(s) => *out += &format!("s{}:{s}", s.len()),
        Value::Array(a) => {
            *out += &format!("[{}:", a.len());
            a.iter().for_each(|x| write_identity(x, out));
        }
        Value::Object(m) => {
            *out += &format!("{{{}:", m.len());
            entries(m, out);
        }
        Value::Element(e) => {
            *out += &format!("<{} {}:", e.type_name, e.props.len());
            entries(&e.props, out);
        }
        Value::Action(_) => out.push('a'),
    }
}

fn range(a: &Args) -> R {
    let (start, end) = (a.num("start")?, a.num("end")?);
    let step = a.opt_num("step").unwrap_or(1.0);
    if step == 0.0 || !step.is_finite() {
        return Err("step must be a non-zero number".into());
    }
    let count = ((end - start) / step).ceil().max(0.0);
    if count > MAX_ITEMS as f64 {
        return Err(too_many());
    }
    let whole = start.fract() == 0.0 && step.fract() == 0.0;
    Ok(Value::Array(
        (0..count as usize)
            .map(|i| {
                let x = start + i as f64 * step;
                // Rounding keeps fractional steps clean: 0.1 * 3 is 0.30000000000000004.
                Value::Num(if whole { x } else { to_precision(x, 12) })
            })
            .collect(),
    ))
}
