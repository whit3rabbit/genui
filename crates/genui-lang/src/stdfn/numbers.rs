//! Arithmetic the language has no operator for, and colors.

use super::{finite, text_value, Args, StdHost, R};
use crate::number::js_round;
use crate::value::Value;

pub fn call(host: &StdHost, name: &str, a: &Args) -> R {
    match name {
        "Pow" => finite(js_pow(a.num("base")?, a.num("exponent")?)),
        // A negative number is an expected input, so it is null without an error.
        "Sqrt" => match a.num("number")? {
            n if n < 0.0 => Ok(Value::Null),
            n => finite(n.sqrt()),
        },
        "Random" => {
            let (min, max) = (a.num("min")?, a.num("max")?);
            if !min.is_finite() || !max.is_finite() {
                return Err("min and max must be numbers".into());
            }
            let (lo, hi) = (min.min(max), min.max(max));
            if !matches!(a.opt("integer"), Some(Value::Bool(true))) {
                return Ok(Value::Num(lo + host.random()? * (hi - lo)));
            }
            let (lo, hi) = (lo.ceil(), hi.floor());
            if lo > hi {
                return Err("no whole number between min and max".into());
            }
            Ok(Value::Num(lo + (host.random()? * (hi - lo + 1.0)).floor()))
        }
        "Clamp" => {
            let (n, min, max) = (a.num("number")?, a.num("min")?, a.num("max")?);
            if n.is_nan() || min.is_nan() || max.is_nan() {
                return finite(f64::NAN);
            }
            finite(n.max(min.min(max)).min(min.max(max)))
        }
        "Percent" => match a.num("total")? {
            0.0 => Ok(Value::Num(0.0)),
            total => finite(a.num("part")? / total * 100.0),
        },
        "Lerp" => {
            let (from, to) = (a.num("a")?, a.num("b")?);
            finite(from + (to - from) * a.num("t")?)
        }
        "Allocate" => allocate(a),
        "Payment" => {
            let (principal, periods) = (a.num("principal")?, a.num("periods")?);
            if periods.is_nan() || periods <= 0.0 {
                return Err("periods must be positive".into());
            }
            let r = a.num("rate")? / 100.0;
            finite(if r == 0.0 {
                principal / periods
            } else {
                (principal * r) / (1.0 - js_pow(1.0 + r, -periods))
            })
        }
        "Convert" => convert(a),
        "MixColor" => mix_color(a),
        _ => Err(format!("no implementation for @{name}")),
    }
}

/// `Math.pow`: 1 to an infinite or NaN power is NaN, where IEEE 754 says 1.
fn js_pow(base: f64, exponent: f64) -> f64 {
    if exponent.is_nan() || (base.abs() == 1.0 && exponent.is_infinite()) {
        f64::NAN
    } else {
        base.powf(exponent)
    }
}

fn allocate(a: &Args) -> R {
    let total = a.num("total")?;
    let weights: Option<Vec<f64>> = a
        .list("weights")?
        .iter()
        .map(|v| match v {
            Value::Num(n) if n.is_finite() && *n >= 0.0 => Some(*n),
            _ => None,
        })
        .collect();
    let weights = weights
        .filter(|w| !w.is_empty())
        .ok_or("weights must be zero or more")?;
    let sum: f64 = weights.iter().sum();
    if sum == 0.0 {
        // A day with nothing to split across.
        return Ok(Value::Array(vec![Value::Num(0.0); weights.len()]));
    }
    let places = a
        .opt_num("decimals")
        .filter(|d| d.is_finite())
        .unwrap_or(2.0);
    let scale = 10f64.powi(js_round(places).clamp(0.0, 6.0) as i32);
    // Whole units (cents for 2 decimals); the leftover ones go to the largest remainders.
    let units = js_round(total.abs() * scale);
    let exact: Vec<f64> = weights.iter().map(|w| units * w / sum).collect();
    let mut parts: Vec<f64> = exact.iter().map(|x| x.floor()).collect();
    let mut left = units - parts.iter().sum::<f64>();
    let mut order: Vec<usize> = (0..exact.len()).collect();
    let rest = |i: usize| exact[i] - exact[i].floor();
    order.sort_by(|x, y| rest(*y).total_cmp(&rest(*x)));
    for i in order {
        if left <= 0.0 {
            break;
        }
        parts[i] += 1.0;
        left -= 1.0;
    }
    let sign = if total < 0.0 { -1.0 } else { 1.0 };
    Ok(Value::Array(
        parts
            .into_iter()
            .map(|p| Value::Num(sign * p / scale))
            .collect(),
    ))
}

/// A unit's kind and its factor to the kind's base unit (m, kg, l, m/s, m2).
fn unit(name: &str) -> Option<(char, f64)> {
    Some(match name {
        "mm" => ('l', 0.001),
        "cm" => ('l', 0.01),
        "m" => ('l', 1.0),
        "km" => ('l', 1000.0),
        "in" => ('l', 0.0254),
        "ft" => ('l', 0.3048),
        "yd" => ('l', 0.9144),
        "mi" => ('l', 1609.344),
        "mg" => ('m', 1e-6),
        "g" => ('m', 0.001),
        "kg" => ('m', 1.0),
        "oz" => ('m', 0.028349523125),
        "lb" => ('m', 0.45359237),
        "st" => ('m', 6.35029318),
        "ml" => ('v', 0.001),
        "l" => ('v', 1.0),
        "tsp" => ('v', 0.00492892159375),
        "tbsp" => ('v', 0.0147867647812),
        "floz" => ('v', 0.0295735295625),
        "cup" => ('v', 0.2365882365),
        "pt" => ('v', 0.473176473),
        "qt" => ('v', 0.946352946),
        "gal" => ('v', 3.785411784),
        "m/s" => ('s', 1.0),
        "km/h" => ('s', 1.0 / 3.6),
        "mph" => ('s', 0.44704),
        "kn" => ('s', 0.514444),
        "m2" => ('a', 1.0),
        "km2" => ('a', 1e6),
        "ft2" => ('a', 0.09290304),
        "ha" => ('a', 10000.0),
        "acre" => ('a', 4046.8564224),
        _ => return None,
    })
}

fn convert(a: &Args) -> R {
    let value = a.num("value")?;
    let clean = |k: &str| -> Result<String, String> {
        let t = a.text(k)?.trim_matches(crate::number::is_js_whitespace);
        Ok(t.to_lowercase())
    };
    let (from, to) = (clean("from")?, clean("to")?);
    let temp = |u: &str| matches!(u, "c" | "f" | "k");
    if temp(&from) && temp(&to) {
        let c = match from.as_str() {
            "f" => (value - 32.0) * 5.0 / 9.0,
            "k" => value - 273.15,
            _ => value,
        };
        return finite(match to.as_str() {
            "f" => c * 9.0 / 5.0 + 32.0,
            "k" => c + 273.15,
            _ => c,
        });
    }
    match (unit(&from), unit(&to)) {
        (Some((ka, fa)), Some((kb, fb))) if ka == kb => finite(value * fa / fb),
        _ => {
            let short = |s: &str| s.chars().take(20).collect::<String>();
            Err(format!("cannot convert {} to {}", short(&from), short(&to)))
        }
    }
}

fn channels(color: &str) -> Result<[f64; 3], String> {
    let t = color.trim_matches(crate::number::is_js_whitespace);
    let hex = t.strip_prefix('#').unwrap_or(t).as_bytes();
    let digit = |i: usize| (hex[i] as char).to_digit(16);
    let at = |i: usize| -> Option<f64> {
        let (hi, lo) = if hex.len() == 3 {
            (digit(i)?, digit(i)?)
        } else {
            (digit(2 * i)?, digit(2 * i + 1)?)
        };
        Some(f64::from(hi * 16 + lo))
    };
    let all = || Some([at(0)?, at(1)?, at(2)?]);
    matches!(hex.len(), 3 | 6)
        .then(all)
        .flatten()
        .ok_or_else(|| "not a hex color".to_string())
}

fn mix_color(a: &Args) -> R {
    let (from, to) = (channels(a.text("from")?)?, channels(a.text("to")?)?);
    let t = a.num("t")?;
    if t.is_nan() {
        return finite(t);
    }
    let t = t.clamp(0.0, 1.0);
    let mut out = String::from("#");
    for (x, y) in from.iter().zip(to) {
        out += &format!("{:02x}", js_round(x + (y - x) * t) as u8);
    }
    Ok(text_value(out))
}
