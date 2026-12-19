//! The operations JSX pages add (`jsx::JsOp`). Every one charges the budget for what it builds
//! and checks a size before building it. A value of the wrong type is null and an error, where
//! JavaScript would throw.

use std::cmp::Ordering;

use indexmap::IndexMap;

use super::{merge_sort_by, Evaluator, MAX_ARRAY, MAX_STEPS, MAX_STRING_BYTES};
use crate::jsx::{Iter, JsOp};
use crate::number::js_round;
use crate::parser::{BinOp, Expr};
use crate::stdfn::{format_locale, to_fixed_text};
use crate::value::{string_cost, Value};

/// JavaScript's `===`, except that two objects are equal when their content is: an item read
/// from a list is a copy here.
fn same(a: &Value, b: &Value) -> bool {
    use Value::*;
    let entries = |a: &IndexMap<String, Value>, b: &IndexMap<String, Value>| {
        a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
    };
    match (a, b) {
        (Null | Dropped, Null | Dropped) => true,
        (Bool(a), Bool(b)) => a == b,
        (Num(a), Num(b)) => a == b,
        (Str(a), Str(b)) => a == b,
        (Array(a), Array(b)) => a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y)),
        (Object(a), Object(b)) => entries(a, b),
        _ => false,
    }
}

fn num(n: f64) -> Value {
    Value::Num(if n.is_finite() { n } else { 0.0 })
}

/// JavaScript orders text by UTF-16 unit.
fn text_order(a: &str, b: &str) -> Ordering {
    if a.is_ascii() && b.is_ascii() {
        return a.cmp(b);
    }
    a.encode_utf16().cmp(b.encode_utf16())
}

fn kind(v: &Value) -> &'static str {
    match v {
        Value::Null | Value::Dropped => "nothing",
        Value::Bool(_) => "true or false",
        Value::Num(_) => "a number",
        Value::Str(_) => "a string",
        Value::Array(_) => "a list",
        Value::Object(_) => "an object",
        _ => "an element",
    }
}

/// `slice(from, to)` positions in something `len` long.
fn range(len: usize, from: Option<&Value>, to: Option<&Value>) -> (usize, usize) {
    let at = |v: Option<&Value>, other: usize| match v {
        None | Some(Value::Null) => other,
        Some(v) => {
            let n = v.to_number().trunc();
            if n < 0.0 {
                (len as f64 + n).max(0.0) as usize
            } else {
                n.min(len as f64) as usize
            }
        }
    };
    let (a, b) = (at(from, 0), at(to, len));
    (a, b.max(a))
}

/// Part of a string by UTF-16 position, as JavaScript counts.
fn units(s: &str, from: usize, to: usize) -> String {
    if s.is_ascii() {
        return s[from..to].to_string();
    }
    let u: Vec<u16> = s.encode_utf16().skip(from).take(to - from).collect();
    String::from_utf16_lossy(&u)
}

fn unit_len(s: &str) -> usize {
    if s.is_ascii() {
        s.len()
    } else {
        s.encode_utf16().count()
    }
}

/// The number at the start of a string, as `parseFloat` reads it.
fn leading_number(s: &str, whole: bool) -> f64 {
    let t = s.trim_start_matches(crate::number::is_js_whitespace);
    let b = t.as_bytes();
    let mut i = usize::from(matches!(b.first(), Some(b'-' | b'+')));
    let digits = |mut i: usize| {
        while b.get(i).is_some_and(u8::is_ascii_digit) {
            i += 1;
        }
        i
    };
    i = digits(i);
    if !whole {
        if b.get(i) == Some(&b'.') {
            i = digits(i + 1);
        }
        if matches!(b.get(i), Some(b'e' | b'E')) {
            let from = i + 1 + usize::from(matches!(b.get(i + 1), Some(b'-' | b'+')));
            let end = digits(from);
            if end > from {
                i = end;
            }
        }
    }
    t[..i].parse().unwrap_or(0.0)
}

impl Evaluator<'_> {
    /// `v`, once its size is paid for.
    fn paid(&mut self, v: Value) -> Value {
        if self.charge(v.size_capped(MAX_STEPS)) {
            v
        } else {
            Value::Null
        }
    }

    fn fits(&mut self, bytes: usize) -> bool {
        if bytes > MAX_STRING_BYTES {
            self.size_limit(
                "string",
                format!("a string grew past {MAX_STRING_BYTES} bytes"),
            );
            return false;
        }
        self.charge(string_cost(bytes))
    }

    fn push_capped(&mut self, out: &mut Vec<Value>, v: Value) -> bool {
        if out.len() >= MAX_ARRAY {
            self.size_limit(
                "array",
                format!("a list passed {MAX_ARRAY} items; the rest is left out"),
            );
            return false;
        }
        out.push(v);
        true
    }

    fn flatten(&mut self, v: Value, out: &mut Vec<Value>) {
        match v {
            Value::Null | Value::Dropped | Value::Bool(_) => {}
            Value::Array(a) => {
                for x in a {
                    self.flatten(x, out);
                    if out.len() >= MAX_ARRAY {
                        break;
                    }
                }
            }
            v => {
                self.push_capped(out, v);
            }
        }
    }

    fn wrong(&mut self, what: &str, v: &Value) -> Value {
        self.runtime_error(format!("{what} does not work on {}", kind(v)));
        Value::Null
    }

    fn with_local<T>(&mut self, locals: Vec<(String, Value)>, f: impl FnOnce(&mut Self) -> T) -> T {
        let kept = self.locals.len();
        self.locals.extend(locals);
        let r = f(self);
        self.locals.truncate(kept);
        r
    }

    pub(super) fn js(&mut self, op: &JsOp, args: &[Expr]) -> Value {
        let arg = |i: usize| args.get(i).unwrap_or(&Expr::Null);
        match op {
            JsOp::Value => self.val(arg(0)),
            JsOp::Children => {
                let mut out = Vec::new();
                for a in args {
                    let v = self.val(a);
                    self.flatten(v, &mut out);
                }
                Value::Array(out)
            }
            JsOp::Text | JsOp::Concat => {
                let mut out = String::new();
                for a in args {
                    let v = self.val(a);
                    let mut parts = Vec::new();
                    if *op == JsOp::Text {
                        self.flatten(v, &mut parts);
                    } else if !v.is_nullish() {
                        parts.push(v);
                    }
                    for p in parts {
                        if matches!(p, Value::Element(_) | Value::Action(_)) {
                            return self.wrong("text", &p);
                        }
                        let s = p.to_js_string();
                        if !self.fits(out.len() + s.len()) {
                            return Value::Null;
                        }
                        out.push_str(&s);
                    }
                }
                Value::Str(out)
            }
            JsOp::Show(n) => {
                let v = self.val(arg(0));
                let mut items = Vec::new();
                self.flatten(v, &mut items);
                let mut out = Vec::new();
                for v in items {
                    let v = match v {
                        Value::Element(_) => v,
                        Value::Str(_) | Value::Num(_) => {
                            let s = Value::Str(v.to_js_string());
                            self.with_local(vec![(n.clone(), s)], |ev| ev.val(arg(1)))
                        }
                        v => self.wrong("a page", &v),
                    };
                    out.push(v);
                }
                Value::Array(out)
            }
            JsOp::Let(n) => {
                let v = self.val(arg(0));
                self.with_local(vec![(n.clone(), v)], |ev| ev.eval(arg(1)))
            }
            JsOp::Iter(kind, item, index) => self.iter(*kind, item, index, arg(0), arg(1)),
            JsOp::Reduce(acc, item, index) => {
                let items = match self.val(arg(0)) {
                    Value::Array(a) => a,
                    Value::Null => return self.val(arg(1)),
                    v => return self.wrong("`.reduce`", &v),
                };
                let mut sum = self.val(arg(1));
                for (i, v) in items.into_iter().enumerate() {
                    let locals = vec![
                        (acc.clone(), sum),
                        (item.clone(), v),
                        (index.clone(), Value::Num(i as f64)),
                    ];
                    sum = self.with_local(locals, |ev| ev.val(arg(2)));
                    if self.limit_hit {
                        return Value::Null;
                    }
                }
                sum
            }
            JsOp::SortBy(a, b) => {
                let items = match self.val(arg(0)) {
                    Value::Array(a) => a,
                    Value::Null => return Value::Null,
                    v => return self.wrong("`.sort`", &v),
                };
                let sorted = merge_sort_by(items, &mut |x: &Value, y: &Value| {
                    let cost = x.size_capped(MAX_STEPS) + y.size_capped(MAX_STEPS);
                    if self.limit_hit || !self.charge(cost) {
                        return Ordering::Equal;
                    }
                    let locals = vec![(a.clone(), x.clone()), (b.clone(), y.clone())];
                    let n = self.with_local(locals, |ev| ev.val(arg(1))).to_number();
                    n.partial_cmp(&0.0).unwrap_or(Ordering::Equal)
                });
                Value::Array(sorted)
            }
            JsOp::Spread => {
                let mut out = Vec::new();
                for a in args {
                    match self.val(a) {
                        Value::Array(items) => {
                            for v in items {
                                if !self.push_capped(&mut out, v) {
                                    break;
                                }
                            }
                        }
                        Value::Null => {}
                        v => return self.wrong("`[...x]`", &v),
                    }
                }
                Value::Array(out)
            }
            JsOp::Merge => {
                let mut out = IndexMap::new();
                for a in args {
                    match self.val(a) {
                        Value::Object(m) => out.extend(m),
                        Value::Null | Value::Bool(_) => {}
                        v => return self.wrong("`{...x}`", &v),
                    }
                }
                Value::Object(out)
            }
            JsOp::Entry => {
                let k = self.val(arg(0)).to_js_string();
                let v = self.val(arg(1));
                Value::Object(IndexMap::from([(k, v)]))
            }
            JsOp::Same => {
                let (a, b) = (self.val(arg(0)), self.val(arg(1)));
                Value::Bool(same(&a, &b))
            }
            JsOp::Coalesce => match self.val(arg(0)) {
                Value::Null => self.val(arg(1)),
                v => v,
            },
            JsOp::Compare(op) => {
                let (a, b) = (self.val(arg(0)), self.val(arg(1)));
                let o = match (&a, &b) {
                    (Value::Str(a), Value::Str(b)) => Some(text_order(a, b)),
                    _ => a.to_number().partial_cmp(&b.to_number()),
                };
                Value::Bool(o.is_some_and(|o| match op {
                    BinOp::Lt => o.is_lt(),
                    BinOp::Le => o.is_le(),
                    BinOp::Gt => o.is_gt(),
                    _ => o.is_ge(),
                }))
            }
            JsOp::Get => {
                let (o, i) = (self.val(arg(0)), self.val(arg(1)));
                match (&o, &i) {
                    (Value::Str(s), Value::Num(n)) => {
                        let n = *n;
                        if n < 0.0 || n.fract() != 0.0 || n >= unit_len(s) as f64 {
                            return Value::Null;
                        }
                        Value::Str(units(s, n as usize, n as usize + 1))
                    }
                    _ => o.index(&i),
                }
            }
            JsOp::Math(f) => {
                let n: Vec<f64> = args.iter().map(|a| self.val(a).to_number()).collect();
                let x = n.first().copied().unwrap_or(0.0);
                let y = n.get(1).copied().unwrap_or(0.0);
                num(match *f {
                    "round" => js_round(x),
                    "floor" => x.floor(),
                    "ceil" => x.ceil(),
                    "abs" => x.abs(),
                    "trunc" => x.trunc(),
                    "sign" if x == 0.0 => 0.0,
                    "sign" => x.signum(),
                    "sqrt" => x.sqrt(),
                    "log10" => x.log10(),
                    "pow" => x.powf(y),
                    "hypot" => n.iter().fold(0.0, |a: f64, b| a.hypot(*b)),
                    "min" => n.iter().copied().fold(f64::INFINITY, f64::min),
                    _ => n.iter().copied().fold(f64::NEG_INFINITY, f64::max),
                })
            }
            JsOp::Call(name) => {
                let mut v: Vec<Value> = args.iter().map(|a| self.val(a)).collect();
                if v.is_empty() {
                    return Value::Null;
                }
                let on = v.remove(0);
                let r = self.method(name, on, &v);
                self.paid(r)
            }
        }
    }

    fn iter(&mut self, kind: Iter, item: &str, index: &str, list: &Expr, body: &Expr) -> Value {
        let items = match self.val(list) {
            Value::Array(a) => a,
            // A list still to come, or one a tool has not sent.
            Value::Null => Vec::new(),
            v => return self.wrong("a loop", &v),
        };
        let mut out = Vec::new();
        for (i, v) in items.into_iter().enumerate() {
            let kept = self.locals.len();
            self.locals.push((index.to_string(), Value::Num(i as f64)));
            self.locals.push((item.to_string(), v));
            let r = self.val(body);
            let v = self.locals.pop().map_or(Value::Null, |(_, v)| v);
            self.locals.truncate(kept);
            if self.limit_hit {
                break;
            }
            let go_on = match kind {
                Iter::Map => self.push_capped(&mut out, r),
                Iter::FlatMap => match r {
                    Value::Array(a) => a.into_iter().all(|x| self.push_capped(&mut out, x)),
                    r => self.push_capped(&mut out, r),
                },
                Iter::Filter if r.truthy() => self.push_capped(&mut out, v),
                Iter::Some if r.truthy() => return Value::Bool(true),
                Iter::Every if !r.truthy() => return Value::Bool(false),
                Iter::Find if r.truthy() => return v,
                Iter::FindIndex if r.truthy() => return Value::Num(i as f64),
                _ => true,
            };
            if !go_on {
                break;
            }
        }
        match kind {
            Iter::Map | Iter::FlatMap | Iter::Filter => Value::Array(out),
            Iter::Some => Value::Bool(false),
            Iter::Every => Value::Bool(true),
            Iter::Find => Value::Null,
            Iter::FindIndex => Value::Num(-1.0),
        }
    }

    fn method(&mut self, name: &str, on: Value, a: &[Value]) -> Value {
        let text = |i: usize| {
            a.get(i)
                .filter(|v| !v.is_nullish())
                .map(Value::to_js_string)
        };
        match (name, on) {
            ("Number", v) => num(v.to_number()),
            ("String", v) if v.is_nullish() => Value::Str(String::new()),
            ("String", v) => Value::Str(v.to_js_string()),
            ("parseFloat", v) => num(leading_number(&v.to_js_string(), false)),
            ("parseInt", v) => num(leading_number(&v.to_js_string(), true)),
            // An empty count while the state is still to come.
            ("length", Value::Null) => Value::Num(0.0),
            ("length", Value::Array(x)) => Value::Num(x.len() as f64),
            ("length", Value::Str(s)) => Value::Num(unit_len(&s) as f64),
            ("length", v) => v.get_prop("length"),
            ("keys", Value::Object(m)) => {
                Value::Array(m.into_iter().map(|(k, _)| Value::Str(k)).collect())
            }
            ("values", Value::Object(m)) => Value::Array(m.into_iter().map(|(_, v)| v).collect()),
            ("entries", Value::Object(m)) => Value::Array(
                m.into_iter()
                    .map(|(k, v)| Value::Array(vec![Value::Str(k), v]))
                    .collect(),
            ),
            ("keys" | "values" | "entries", Value::Null) => Value::Array(Vec::new()),
            ("from", v @ Value::Array(_)) => v,
            ("from", Value::Object(m)) => self.blank(m.get("length").map_or(0.0, Value::to_number)),
            ("blank", v) => self.blank(v.to_number()),

            ("includes", Value::Array(x)) => {
                let w = a.first().unwrap_or(&Value::Null);
                Value::Bool(x.iter().any(|v| same(v, w)))
            }
            ("indexOf", Value::Array(x)) => {
                let w = a.first().unwrap_or(&Value::Null);
                Value::Num(x.iter().position(|v| same(v, w)).map_or(-1.0, |i| i as f64))
            }
            ("join", Value::Array(x)) => {
                let sep = text(0).unwrap_or_else(|| ",".into());
                let mut out = String::new();
                for (i, v) in x.iter().enumerate() {
                    let s = if v.is_nullish() {
                        String::new()
                    } else {
                        v.to_js_string()
                    };
                    if out.len() + sep.len() + s.len() > MAX_STRING_BYTES {
                        self.fits(MAX_STRING_BYTES + 1);
                        return Value::Null;
                    }
                    if i > 0 {
                        out.push_str(&sep);
                    }
                    out.push_str(&s);
                }
                Value::Str(out)
            }
            ("slice", Value::Array(mut x)) => {
                let (from, to) = range(x.len(), a.first(), a.get(1));
                x.truncate(to);
                Value::Array(x.split_off(from.min(x.len())))
            }
            ("concat", Value::Array(mut x)) => {
                for v in a {
                    let more = match v {
                        Value::Array(y) => y.clone(),
                        v => vec![v.clone()],
                    };
                    if !more.into_iter().all(|v| self.push_capped(&mut x, v)) {
                        break;
                    }
                }
                Value::Array(x)
            }
            ("reverse", Value::Array(mut x)) => {
                x.reverse();
                Value::Array(x)
            }
            ("sort", Value::Array(x)) => {
                let mut keyed = Vec::with_capacity(x.len());
                let rounds = u64::from(usize::BITS - x.len().leading_zeros()) + 1;
                for v in x {
                    let s = v.to_js_string();
                    if !self.charge(1 + string_cost(s.len()).saturating_mul(rounds)) {
                        return Value::Null;
                    }
                    keyed.push((s, v));
                }
                let sorted = merge_sort_by(keyed, &mut |a, b| text_order(&a.0, &b.0));
                Value::Array(sorted.into_iter().map(|(_, v)| v).collect())
            }
            ("at", Value::Array(mut x)) => {
                let n = a.first().map_or(0.0, Value::to_number).trunc();
                let i = if n < 0.0 { x.len() as f64 + n } else { n };
                if i < 0.0 || i >= x.len() as f64 {
                    return Value::Null;
                }
                x.swap_remove(i as usize)
            }
            ("flat", Value::Array(x)) => {
                let mut out = Vec::new();
                for v in x {
                    let more = match v {
                        Value::Array(y) => y,
                        v => vec![v],
                    };
                    if !more.into_iter().all(|v| self.push_capped(&mut out, v)) {
                        break;
                    }
                }
                Value::Array(out)
            }
            ("fill", Value::Array(x)) => {
                let v = a.first().unwrap_or(&Value::Null);
                let size = v.size_capped(MAX_STEPS).saturating_mul(x.len() as u64);
                if !self.charge(size) {
                    return Value::Null;
                }
                Value::Array(vec![v.clone(); x.len()])
            }
            ("indexes", Value::Array(x)) => {
                Value::Array((0..x.len()).map(|i| Value::Num(i as f64)).collect())
            }

            ("includes", Value::Str(s)) => Value::Bool(s.contains(&text(0).unwrap_or_default())),
            ("startsWith", Value::Str(s)) => {
                Value::Bool(s.starts_with(&text(0).unwrap_or_default()))
            }
            ("endsWith", Value::Str(s)) => Value::Bool(s.ends_with(&text(0).unwrap_or_default())),
            ("indexOf", Value::Str(s)) => Value::Num(
                s.find(&text(0).unwrap_or_default())
                    .map_or(-1.0, |i| unit_len(&s[..i]) as f64),
            ),
            ("slice", Value::Str(s)) => {
                let (from, to) = range(unit_len(&s), a.first(), a.get(1));
                Value::Str(units(&s, from, to))
            }
            ("at" | "charAt", Value::Str(s)) => {
                let n = a.first().map_or(0.0, Value::to_number).trunc();
                let len = unit_len(&s) as f64;
                let i = if n < 0.0 && name == "at" { len + n } else { n };
                if i < 0.0 || i >= len {
                    return if name == "at" {
                        Value::Null
                    } else {
                        Value::Str(String::new())
                    };
                }
                Value::Str(units(&s, i as usize, i as usize + 1))
            }
            ("concat", Value::Str(mut s)) => {
                for v in a {
                    let t = v.to_js_string();
                    if !self.fits(s.len() + t.len()) {
                        return Value::Null;
                    }
                    s.push_str(&t);
                }
                Value::Str(s)
            }
            ("split", Value::Str(s)) => {
                let Some(sep) = text(0) else {
                    return Value::Array(vec![Value::Str(s)]);
                };
                let parts: Vec<String> = if sep.is_empty() {
                    s.chars().take(MAX_ARRAY + 1).map(String::from).collect()
                } else {
                    s.split(&sep)
                        .take(MAX_ARRAY + 1)
                        .map(str::to_string)
                        .collect()
                };
                let mut out = Vec::new();
                for p in parts {
                    if !self.push_capped(&mut out, Value::Str(p)) {
                        break;
                    }
                }
                Value::Array(out)
            }
            ("trim", Value::Str(s)) => {
                Value::Str(s.trim_matches(crate::number::is_js_whitespace).to_string())
            }
            ("trimEnd", Value::Str(s)) => Value::Str(
                s.trim_end_matches(crate::number::is_js_whitespace)
                    .to_string(),
            ),
            ("toUpperCase", Value::Str(s)) => Value::Str(s.to_uppercase()),
            ("toLowerCase", Value::Str(s)) => Value::Str(s.to_lowercase()),
            ("padStart" | "padEnd", Value::Str(s)) => {
                let want = a.first().map_or(0.0, Value::to_number);
                let pad = match a.get(1) {
                    None | Some(Value::Null) => " ".to_string(),
                    Some(v) => v.to_js_string(),
                };
                let have = unit_len(&s);
                if want <= have as f64 || pad.is_empty() {
                    return Value::Str(s);
                }
                if want > MAX_STRING_BYTES as f64 || !self.fits(want as usize * 3) {
                    self.fits(MAX_STRING_BYTES + 1);
                    return Value::Null;
                }
                let need = want as usize - have;
                let times = need / unit_len(&pad) + 1;
                let fill = units(&pad.repeat(times), 0, need);
                Value::Str(if name == "padStart" {
                    fill + &s
                } else {
                    s + &fill
                })
            }
            ("repeat", Value::Str(s)) => {
                let n = a.first().map_or(0.0, Value::to_number).trunc();
                if n < 0.0 {
                    self.runtime_error("`.repeat` needs a number of 0 or more".into());
                    return Value::Null;
                }
                let size = n * s.len() as f64;
                if size > MAX_STRING_BYTES as f64 {
                    self.fits(MAX_STRING_BYTES + 1);
                    return Value::Null;
                }
                // Repeating nothing is nothing, however often.
                if s.is_empty() {
                    return Value::Str(s);
                }
                Value::Str(s.repeat(n as usize))
            }
            ("replace" | "replaceAll", Value::Str(s)) => {
                let (from, to) = (text(0).unwrap_or_default(), text(1).unwrap_or_default());
                // `$&` and its like mean something in JavaScript's replacement.
                if to.contains('$') && !to.ends_with('$') && to.contains(['&', '`', '\'']) {
                    self.runtime_error(format!("`.{name}` does not support `$` patterns"));
                    return Value::Null;
                }
                let times = if name == "replace" {
                    1
                } else {
                    s.matches(&from).count()
                };
                if !self.fits(s.len().saturating_add(times.saturating_mul(to.len()))) {
                    return Value::Null;
                }
                Value::Str(s.replacen(&from, &to, times))
            }
            ("localeCompare", Value::Str(s)) => {
                let o = crate::collate::compare(&s, &text(0).unwrap_or_default());
                Value::Num(o as i32 as f64)
            }
            ("toFixed", Value::Num(n)) => {
                let d = a.first().map_or(0.0, Value::to_number);
                if !(0.0..=100.0).contains(&d) {
                    self.runtime_error("`.toFixed` takes 0 to 100 decimals".into());
                    return Value::Null;
                }
                Value::Str(to_fixed_text(n, d as i32))
            }
            ("toLocaleString", Value::Num(n)) => match format_locale(n, a) {
                Ok(s) => Value::Str(s),
                Err(e) => {
                    self.runtime_error(format!("`.toLocaleString`: {e}"));
                    Value::Null
                }
            },
            ("toLocaleString", v @ Value::Str(_)) => v,
            // While the text streams, or a tool works, the value is not there yet.
            (_, Value::Null) if !self.doc.final_ => Value::Null,
            (_, v) => self.wrong(&format!("`.{name}`"), &v),
        }
    }

    fn blank(&mut self, n: f64) -> Value {
        if n > MAX_ARRAY as f64 {
            self.size_limit("array", format!("a list of more than {MAX_ARRAY} items"));
            return Value::Array(Vec::new());
        }
        Value::Array(vec![Value::Null; n.max(0.0) as usize])
    }
}
