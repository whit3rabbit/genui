//! Runtime values (spec section 3.1) and the coercions the operators use.

use indexmap::IndexMap;
use serde_json::Value as Json;

use crate::number::{number_to_string, string_to_number};
use crate::parser::Expr;

#[derive(Debug, Clone)]
pub enum Value {
    Null,
    Bool(bool),
    Num(f64),
    Str(String),
    Array(Vec<Value>),
    Object(IndexMap<String, Value>),
    Element(Box<Element>),
    /// An `Action` value: the steps run in order.
    Action(Vec<Step>),
    /// A `$variable` passed to a bindable prop.
    Binding(String),
    /// Renders nothing and is left out of arrays: an unknown or invalid component, or an
    /// inline `Query`/`Mutation`. In a computed expression it reads as null.
    Dropped,
}

#[derive(Debug, Clone)]
pub struct Element {
    pub type_name: String,
    /// Present props only, in schema order.
    pub props: IndexMap<String, Value>,
}

#[derive(Debug, Clone)]
pub enum Step {
    ToAssistant {
        message: Value,
        context: Option<Value>,
    },
    OpenUrl {
        url: Value,
    },
    /// `value` is evaluated when the action runs, with the captured `@Each` variables.
    Set {
        target: String,
        value: Expr,
        locals: Vec<(String, Value)>,
    },
    Reset {
        targets: Vec<String>,
    },
    Run {
        target: String,
    },
    Custom {
        name: String,
        params: IndexMap<String, Value>,
    },
}

/// Bytes of string that cost one evaluation step. Strings are charged by length wherever a
/// value is made or copied, so every byte alive during a render was paid for: the budget
/// (`eval::MAX_STEPS`) bounds memory as well as time.
pub const STRING_BYTES_PER_STEP: u64 = 64;

/// The steps a string of `len` bytes costs, on top of its node.
pub fn string_cost(len: usize) -> u64 {
    len as u64 / STRING_BYTES_PER_STEP
}

impl Value {
    /// Size in steps: one per node, plus [`string_cost`] per string. Counting stops past
    /// `cap`. Copying a value costs its size, so a program that reuses one statement many
    /// times cannot build an exponential tree, or a huge string, for free.
    pub fn size_capped(&self, cap: u64) -> u64 {
        let mut n = 0u64;
        let mut stack = vec![self];
        while let Some(v) = stack.pop() {
            n += 1;
            if n > cap {
                break;
            }
            match v {
                Value::Array(a) => stack.extend(a.iter()),
                Value::Object(m) => stack.extend(m.values()),
                Value::Element(e) => stack.extend(e.props.values()),
                Value::Action(steps) => {
                    for s in steps {
                        match s {
                            Step::ToAssistant { message, context } => {
                                stack.push(message);
                                stack.extend(context.iter());
                            }
                            Step::OpenUrl { url } => stack.push(url),
                            Step::Set { locals, .. } => stack.extend(locals.iter().map(|(_, v)| v)),
                            Step::Custom { params, .. } => stack.extend(params.values()),
                            Step::Reset { .. } | Step::Run { .. } => {}
                        }
                    }
                }
                Value::Str(s) => n = n.saturating_add(string_cost(s.len())),
                _ => {}
            }
        }
        n
    }

    pub fn is_nullish(&self) -> bool {
        matches!(self, Value::Null | Value::Dropped)
    }

    /// JavaScript ToBoolean.
    pub fn truthy(&self) -> bool {
        match self {
            Value::Null | Value::Dropped => false,
            Value::Bool(b) => *b,
            Value::Num(n) => *n != 0.0 && !n.is_nan(),
            Value::Str(s) => !s.is_empty(),
            _ => true,
        }
    }

    /// Section 3.1 `toNumber`: NaN never appears.
    pub fn to_number(&self) -> f64 {
        let n = match self {
            Value::Num(n) => *n,
            Value::Str(s) => string_to_number(s),
            Value::Bool(true) => 1.0,
            _ => 0.0,
        };
        if n.is_nan() {
            0.0
        } else {
            n
        }
    }

    /// JavaScript ToString, used for joins and comparisons. Null is `"null"` here; `+` maps
    /// null to `""` itself (section 3.2).
    pub fn to_js_string(&self) -> String {
        match self {
            Value::Null | Value::Dropped => "null".into(),
            Value::Bool(b) => b.to_string(),
            Value::Num(n) => number_to_string(*n),
            Value::Str(s) => s.clone(),
            Value::Array(a) => a
                .iter()
                .map(|v| {
                    if v.is_nullish() {
                        String::new()
                    } else {
                        v.to_js_string()
                    }
                })
                .collect::<Vec<_>>()
                .join(","),
            Value::Binding(n) => n.clone(),
            _ => "[object Object]".into(),
        }
    }

    fn is_object_like(&self) -> bool {
        matches!(
            self,
            Value::Array(_) | Value::Object(_) | Value::Element(_) | Value::Action(_)
        )
    }

    /// ECMA-262 IsLooselyEqual. Objects never equal each other: each evaluation makes a new one.
    pub fn loose_eq(&self, other: &Value) -> bool {
        use Value::*;
        match (self, other) {
            (Null | Dropped, Null | Dropped) => true,
            (Null | Dropped, _) | (_, Null | Dropped) => false,
            (Num(a), Num(b)) => a == b,
            (Str(a), Str(b)) => a == b,
            (Bool(a), Bool(b)) => a == b,
            (Num(a), Str(b)) | (Str(b), Num(a)) => *a == string_to_number(b),
            (Bool(b), x) | (x, Bool(b)) => Num(if *b { 1.0 } else { 0.0 }).loose_eq(x),
            (a, b) if a.is_object_like() && b.is_object_like() => false,
            (a, b) if a.is_object_like() => Str(a.to_js_string()).loose_eq(b),
            (a, b) if b.is_object_like() => a.loose_eq(&Str(b.to_js_string())),
            _ => false,
        }
    }

    /// JavaScript property read: object keys, array indexes and `length`.
    pub fn get_prop(&self, key: &str) -> Value {
        match self {
            Value::Object(m) => m.get(key).cloned().unwrap_or(Value::Null),
            Value::Array(a) => {
                if key == "length" {
                    return Value::Num(a.len() as f64);
                }
                canonical_index(key)
                    .and_then(|i| a.get(i).cloned())
                    .unwrap_or(Value::Null)
            }
            _ => Value::Null,
        }
    }

    /// `a.b` (section 3.3): on an array it plucks `b` from every element.
    pub fn member(&self, field: &str) -> Value {
        match self {
            Value::Array(a) if field != "length" => {
                Value::Array(a.iter().map(|e| e.get_prop(field)).collect())
            }
            Value::Object(_) | Value::Array(_) => self.get_prop(field),
            _ => Value::Null,
        }
    }

    /// `a[i]` (section 3.3).
    pub fn index(&self, idx: &Value) -> Value {
        match (self, idx) {
            (_, Value::Null | Value::Dropped) => Value::Null,
            (Value::Array(a), Value::Num(n)) => {
                if *n >= 0.0 && n.fract() == 0.0 {
                    a.get(*n as usize).cloned().unwrap_or(Value::Null)
                } else {
                    Value::Null
                }
            }
            (Value::Array(_) | Value::Object(_), k) => self.get_prop(&k.to_js_string()),
            _ => Value::Null,
        }
    }

    /// A dot path such as `customer.name`; an empty path is the value itself.
    pub fn path(&self, path: &str) -> Value {
        if path.is_empty() {
            return self.clone();
        }
        path.split('.').fold(self.clone(), |v, seg| v.get_prop(seg))
    }

    pub fn from_json(j: &Json) -> Value {
        match j {
            Json::Null => Value::Null,
            Json::Bool(b) => Value::Bool(*b),
            Json::Number(n) => Value::Num(n.as_f64().unwrap_or(0.0)),
            Json::String(s) => Value::Str(s.clone()),
            Json::Array(a) => Value::Array(a.iter().map(Value::from_json).collect()),
            Json::Object(m) => Value::Object(
                m.iter()
                    .map(|(k, v)| (k.clone(), Value::from_json(v)))
                    .collect(),
            ),
        }
    }

    /// Plain data as JSON. Elements, actions and bindings have no plain form here; use the
    /// summary for those.
    pub fn to_plain_json(&self) -> Json {
        match self {
            Value::Null | Value::Dropped => Json::Null,
            Value::Bool(b) => Json::Bool(*b),
            Value::Num(n) => num_json(*n),
            Value::Str(s) => Json::String(s.clone()),
            Value::Array(a) => Json::Array(a.iter().map(Value::to_plain_json).collect()),
            Value::Object(m) => Json::Object(
                m.iter()
                    .map(|(k, v)| (k.clone(), v.to_plain_json()))
                    .collect(),
            ),
            Value::Binding(n) => Json::String(n.clone()),
            Value::Element(_) | Value::Action(_) => Json::Null,
        }
    }
}

/// Integral numbers as JSON integers, so `10` is not written `10.0`.
pub fn num_json(n: f64) -> Json {
    if n.fract() == 0.0 && n.abs() < 9_007_199_254_740_992.0 {
        Json::from(n as i64)
    } else {
        serde_json::Number::from_f64(n).map_or(Json::Null, Json::Number)
    }
}

/// `"0"`, `"12"`: a canonical array index. `"01"` and `"-1"` are plain keys.
fn canonical_index(key: &str) -> Option<usize> {
    if key.is_empty() || (key.len() > 1 && key.starts_with('0')) {
        return None;
    }
    if !key.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    key.parse().ok()
}
