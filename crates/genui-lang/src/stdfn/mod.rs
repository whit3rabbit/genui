//! The functions of OpenUI's Intelligent UI library (`@Append`, `@GroupBy`, `@FormatDate`, ...):
//! [`StdHost`] implements them for any library that declares them.
//!
//! Ported from `packages/libraries/intelligent-ui/src/lib/functions` of
//! https://github.com/thesysdev/openui (MIT, Copyright (c) 2011-2024 Thesys Inc.; the licence
//! text is in `docs/libraries/NOTICE.md`). `tests` replays calls recorded from the original.
//!
//! The core has no clock, no time zone and no source of randomness, so the app passes them in
//! ([`Env`]). A function that needs one the app did not set is an error: a page must not show
//! the wrong day because UTC was assumed.

use std::cell::Cell;

use indexmap::IndexMap;
use serde_json::Value as Json;

use crate::eval::{Host, MAX_STRING_BYTES};
use crate::value::{string_cost, Value};

mod data;
mod dates;
mod decimal;
mod lists;
mod numbers;
mod text;

pub(crate) use text::{format_locale, to_fixed_text};

#[cfg(test)]
mod tests;

/// Longest list a function builds.
const MAX_ITEMS: usize = crate::eval::MAX_ARRAY;
/// Most time zone changes in an [`Env`]. Two a year for four centuries fit.
pub const MAX_OFFSETS: usize = 1000;

type R = Result<Value, String>;

/// What the app knows and the core does not.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Env {
    /// The current time, milliseconds since 1970 UTC. `@Now` and `@Today` read it, so it
    /// stands still until the app sets it again.
    pub now_ms: Option<f64>,
    /// The user's time zone: `(from_ms, minutes)` pairs, oldest first. Each offset east of UTC
    /// holds from its instant until the next one; the first also holds before it.
    pub offsets: Vec<(f64, f64)>,
    /// For `@Random`, `@Pick` and `@Shuffle`.
    pub seed: Option<u64>,
}

impl Env {
    /// Reads `{"nowMs": n, "offsets": [[fromMs, minutes], ...], "seed": n}`. Every key is
    /// optional.
    pub fn from_json(j: &Json) -> Result<Env, String> {
        let o = j.as_object().ok_or("the environment must be an object")?;
        if let Some(k) = o
            .keys()
            .find(|k| !matches!(k.as_str(), "nowMs" | "offsets" | "seed"))
        {
            return Err(format!("unknown environment key \"{k}\""));
        }
        let mut env = Env::default();
        match o.get("nowMs") {
            None | Some(Json::Null) => {}
            Some(v) => {
                let n = v.as_f64().ok_or("nowMs must be a number")?;
                if n.abs() > dates::MAX_MS {
                    return Err("nowMs is out of range".into());
                }
                env.now_ms = Some(n.trunc());
            }
        }
        match o.get("seed") {
            None | Some(Json::Null) => {}
            Some(v) => {
                // A host with only doubles may send 1.5e9 or a negative number: any will do.
                let n = v.as_u64().or_else(|| v.as_f64().map(f64::to_bits));
                env.seed = Some(n.ok_or("seed must be a number")?);
            }
        }
        match o.get("offsets") {
            None | Some(Json::Null) => {}
            Some(v) => {
                let list = v.as_array().ok_or("offsets must be a list")?;
                if list.len() > MAX_OFFSETS {
                    return Err(format!("more than {MAX_OFFSETS} offsets"));
                }
                for p in list {
                    let pair = match p.as_array().map(Vec::as_slice) {
                        Some([a, b]) => a.as_f64().zip(b.as_f64()),
                        _ => None,
                    };
                    let (from, minutes) = pair.ok_or("an offset must be [fromMs, minutes]")?;
                    // The largest real offsets are +14:00 and, before standard time, -15:13.
                    if minutes.abs() > 24.0 * 60.0 {
                        return Err(format!("offset {minutes} is more than a day"));
                    }
                    if env.offsets.last().is_some_and(|(last, _)| *last >= from) {
                        return Err("offsets must be in order of fromMs".into());
                    }
                    env.offsets.push((from, minutes));
                }
            }
        }
        Ok(env)
    }
}

/// Runs the Intelligent UI functions a library declares. Any other function is an error, as
/// with `NoHost`. Keep one `StdHost` per stream: it counts clicks, so that `@Random` in a
/// `@Set` draws anew on each while the page around it stays still.
#[derive(Debug, Default)]
pub struct StdHost {
    env: Env,
    turn: Cell<u64>,
    rng: Cell<u64>,
    /// Recorded draws to replay instead of the generator.
    #[cfg(test)]
    draws: std::cell::RefCell<std::collections::VecDeque<f64>>,
}

impl StdHost {
    pub fn new(env: Env) -> Self {
        let h = StdHost {
            env,
            ..Default::default()
        };
        h.reseed(0);
        h
    }

    /// Replaces the clock, zone and seed. The click count stays.
    pub fn set_env(&mut self, env: Env) {
        self.env = env;
        self.reseed(0);
    }

    fn reseed(&self, phase: u64) {
        // The constants only spread small seeds and turns over the 64 bits.
        let s = self.env.seed.unwrap_or(0) ^ self.turn.get().wrapping_mul(0xA24B_AED4_963E_E407);
        self.rng
            .set(s.wrapping_add(phase.wrapping_mul(0x9FB2_1C65_1E98_DF25)));
    }

    /// A number in 0..1. splitmix64: fine for a dice roll, useless as a secret.
    fn random(&self) -> Result<f64, String> {
        #[cfg(test)]
        if let Some(d) = self.draws.borrow_mut().pop_front() {
            return Ok(d);
        }
        if self.env.seed.is_none() {
            return Err("the app did not set a random seed".into());
        }
        let s = self.rng.get().wrapping_add(0x9E37_79B9_7F4A_7C15);
        self.rng.set(s);
        let mut z = s;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^= z >> 31;
        Ok((z >> 11) as f64 / (1u64 << 53) as f64)
    }

    /// An index below `n`, which is at least 1.
    fn pick(&self, n: usize) -> Result<usize, String> {
        Ok(((self.random()? * n as f64) as usize).min(n - 1))
    }
}

impl Host for StdHost {
    fn begin_render(&self) {
        self.reseed(0);
    }

    fn begin_steps(&self) {
        self.turn.set(self.turn.get().wrapping_add(1));
        self.reseed(1);
    }

    fn cost(&self, name: &str, args: &IndexMap<String, Value>) -> u64 {
        let a = Args(args);
        let len = |k: &str| match args.get(k) {
            Some(Value::Array(v)) => v.len() as u64,
            _ => 0,
        };
        let rows = len("rows").max(len("list"));
        // A field path is read once per row, and its length is the model's choice.
        let path: u64 = ["field", "key", "rowKey", "colKey", "dateField"]
            .iter()
            .filter_map(|k| a.opt_text(k))
            .map(|s| string_cost(s.len()))
            .sum();
        let extra = match name {
            // Each window is added up again, to give the same digits as the original.
            "MovingAvg" => {
                let w = a.num("window").unwrap_or(0.0).clamp(0.0, rows as f64);
                rows.saturating_mul(w as u64) / 16
            }
            // The new value is copied into every row it matches.
            "Update" => {
                let value = args
                    .get("setValue")
                    .map_or(0, |v| v.size_capped(crate::eval::MAX_STEPS));
                let key = a.opt_text("setField").map_or(0, |s| string_cost(s.len()));
                rows.saturating_mul(value + key)
            }
            _ => 0,
        };
        rows.saturating_mul(path).saturating_add(extra)
    }

    fn call_function(&self, name: &str, args: &IndexMap<String, Value>) -> R {
        let a = Args(args);
        let out = match name {
            "Append" | "Prepend" | "Concat" | "Remove" | "RemoveAt" | "Update" | "Toggle"
            | "Includes" | "Find" | "IndexOf" | "Take" | "Slice" | "Unique" | "Reverse"
            | "Range" | "Pick" | "Shuffle" | "Flatten" | "Chunk" => lists::call(self, name, &a),
            "Pow" | "Sqrt" | "Random" | "Clamp" | "Percent" | "Lerp" | "Allocate" | "Payment"
            | "Convert" | "MixColor" => numbers::call(self, name, &a),
            "Format" | "Join" | "Plural" | "Pad" | "Upper" | "Lower" | "Trim" | "Capitalize"
            | "Split" | "Replace" | "Duration" | "Default" => text::call(name, &a),
            "Now" | "Today" | "FormatDate" | "AddDays" | "AddMonths" | "DaysBetween"
            | "MonthsBetween" | "StartOf" => dates::call(&self.env, name, &a),
            "GroupBy" | "Pivot" | "Top" | "Between" | "Bucket" | "Cumulative" | "MovingAvg"
            | "Change" | "Histogram" | "Stats" => data::call(&self.env, name, &a),
            _ => return Err(format!("no implementation for @{name}")),
        }?;
        match &out {
            Value::Str(s) if s.len() > MAX_STRING_BYTES => Err(too_long()),
            _ => Ok(out),
        }
    }
}

fn too_long() -> String {
    format!("the text is longer than {MAX_STRING_BYTES} bytes")
}

fn too_many() -> String {
    format!("more than {MAX_ITEMS} items")
}

/// The arguments by parameter name. They fit the library's schema, but the library is the
/// app's: one that declares `Pow` with other parameter names gets an error, not a wrong value.
struct Args<'a>(&'a IndexMap<String, Value>);

impl<'a> Args<'a> {
    fn any(&self, k: &str) -> Result<&'a Value, String> {
        self.0.get(k).ok_or_else(|| format!("no argument `{k}`"))
    }

    fn opt(&self, k: &str) -> Option<&'a Value> {
        self.0.get(k).filter(|v| !v.is_nullish())
    }

    fn list(&self, k: &str) -> Result<&'a [Value], String> {
        match self.any(k)? {
            Value::Array(a) => Ok(a),
            _ => Err(format!("`{k}` is not a list")),
        }
    }

    fn num(&self, k: &str) -> Result<f64, String> {
        match self.any(k)? {
            Value::Num(n) => Ok(*n),
            _ => Err(format!("`{k}` is not a number")),
        }
    }

    fn opt_num(&self, k: &str) -> Option<f64> {
        match self.0.get(k) {
            Some(Value::Num(n)) => Some(*n),
            _ => None,
        }
    }

    fn text(&self, k: &str) -> Result<&'a str, String> {
        self.opt_text(k).ok_or_else(|| format!("`{k}` is not text"))
    }

    fn opt_text(&self, k: &str) -> Option<&'a str> {
        match self.0.get(k) {
            Some(Value::Str(s)) => Some(s),
            _ => None,
        }
    }

    fn numbers(&self, k: &str) -> Result<Vec<f64>, String> {
        Ok(self
            .list(k)?
            .iter()
            .filter_map(|v| match v {
                Value::Num(n) if n.is_finite() => Some(*n),
                _ => None,
            })
            .collect())
    }
}

fn finite(n: f64) -> R {
    if n.is_finite() {
        Ok(Value::Num(n))
    } else {
        Err("the result is not a finite number".into())
    }
}

fn text_value(s: impl Into<String>) -> Value {
    Value::Str(s.into())
}

/// `field` of a row by dot path; "" is the row itself, as in `@Filter`. Missing is null.
fn read(item: &Value, field: &str) -> Value {
    if field.is_empty() {
        return item.clone();
    }
    let mut cur = item;
    let mut parts = field.split('.').peekable();
    while let Some(k) = parts.next() {
        match cur {
            Value::Object(m) => match m.get(k) {
                Some(v) => cur = v,
                None => return Value::Null,
            },
            // An index or `length`: the only reads that may make a new value.
            Value::Array(_) => {
                let v = cur.get_prop(k);
                let rest: Vec<&str> = parts.collect();
                return read(&v, &rest.join("."));
            }
            _ => return Value::Null,
        }
    }
    cur.clone()
}

/// Equality by value: lists and objects compare item by item, and a number matches its text
/// (ids from inputs are often text).
fn same(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Null | Value::Dropped, Value::Null | Value::Dropped) => true,
        (Value::Bool(a), Value::Bool(b)) => a == b,
        (Value::Num(a), Value::Num(b)) => a == b,
        (Value::Str(a), Value::Str(b)) => a == b,
        (Value::Num(n), Value::Str(s)) | (Value::Str(s), Value::Num(n)) => {
            crate::number::number_to_string(*n) == *s
        }
        (Value::Array(a), Value::Array(b)) => {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| same(x, y))
        }
        (Value::Object(a), Value::Object(b)) => same_entries(a, b),
        (Value::Element(a), Value::Element(b)) => {
            a.type_name == b.type_name && same_entries(&a.props, &b.props)
        }
        _ => false,
    }
}

fn same_entries(a: &IndexMap<String, Value>, b: &IndexMap<String, Value>) -> bool {
    a.len() == b.len() && a.iter().all(|(k, v)| b.get(k).is_some_and(|w| same(v, w)))
}

/// A finite number, or text that reads as one.
fn to_num(v: &Value) -> Option<f64> {
    let n = match v {
        Value::Num(n) => *n,
        Value::Str(s) if !s.trim_matches(crate::number::is_js_whitespace).is_empty() => {
            crate::number::string_to_number(s)
        }
        _ => return None,
    };
    n.is_finite().then_some(n)
}
