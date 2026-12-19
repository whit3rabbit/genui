//! A LibrarySpec (prompt.md section 2): components with JSON Schema props, functions,
//! actions. Positional order is each `properties` object's key order.

use indexmap::IndexMap;
use serde_json::{Map, Value as Json};

use crate::jsx::Format;
use crate::parser::{BUILTIN_ACTIONS, BUILTIN_FUNCTIONS};

#[derive(Debug, Clone)]
pub struct Param {
    pub name: String,
    pub schema: Json,
    pub required: bool,
    pub default: Option<Json>,
    /// Signature prints it as `$binding<...>`: a `$variable` here is a two-way binding.
    pub bindable: bool,
}

#[derive(Debug, Clone)]
pub struct Callable {
    pub name: String,
    pub description: String,
    pub signature: Option<String>,
    pub params: Vec<Param>,
    pub returns: Option<Json>,
}

#[derive(Debug, Clone, Default)]
pub struct Library {
    pub id: Option<String>,
    pub version: Option<String>,
    pub root: Option<String>,
    /// How its pages are written: `"format": "jsx"`, or OpenUI Lang. The prompt, the parser
    /// and the repair request all read it here, so they cannot disagree.
    pub format: Format,
    pub components: IndexMap<String, Callable>,
    pub functions: IndexMap<String, Callable>,
    pub actions: IndexMap<String, Callable>,
    defs: Map<String, Json>,
}

#[derive(Debug)]
pub struct LibraryError(pub String);

impl std::fmt::Display for LibraryError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for LibraryError {}

/// How a slot treats the value it receives.
#[derive(Debug, Clone, PartialEq)]
pub enum Slot<'a> {
    Any,
    /// Every option is a `$ref` to a component: accepts any component, data is a mismatch.
    Component,
    /// `ActionExpression` or action names: it accepts any value.
    Action,
    Typed(&'a Json),
}

impl Library {
    pub fn from_json(text: &str) -> Result<Self, LibraryError> {
        let v: Json = serde_json::from_str(text).map_err(|e| LibraryError(e.to_string()))?;
        Self::from_value(&v)
    }

    pub fn from_value(spec: &Json) -> Result<Self, LibraryError> {
        let schema = spec
            .get("schema")
            .ok_or_else(|| LibraryError("missing `schema`".into()))?;
        let defs = schema
            .get("$defs")
            .and_then(Json::as_object)
            .cloned()
            .unwrap_or_default();
        let sigs = spec.get("components").and_then(Json::as_object);
        let mut lib = Library {
            id: str_field(spec, "id"),
            version: str_field(spec, "version"),
            root: str_field(spec, "root"),
            format: Format::of(spec)?,
            defs,
            ..Default::default()
        };

        let names: Vec<String> = match schema.get("properties").and_then(Json::as_object) {
            Some(p) => p.keys().cloned().collect(),
            None => lib.defs.keys().cloned().collect(),
        };
        for name in names {
            let Some(def) = lib.defs.get(&name) else {
                continue;
            };
            let (signature, description) = sig_and_desc(sigs, &name, def);
            let bindable = signature.as_deref().map(bindable_props).unwrap_or_default();
            let params = params_of(def, &bindable);
            lib.components.insert(
                name.clone(),
                Callable {
                    name,
                    description,
                    signature,
                    params,
                    returns: None,
                },
            );
        }
        for (key, target) in [("functions", true), ("actions", false)] {
            let Some(map) = schema.get(key).and_then(Json::as_object) else {
                continue;
            };
            let sig_map = spec.get(key).and_then(Json::as_object);
            for (name, f) in map {
                let empty = Json::Object(Map::new());
                let (signature, description) = sig_and_desc(sig_map, name, f);
                let c = Callable {
                    name: name.clone(),
                    description,
                    signature,
                    params: params_of(f.get("params").unwrap_or(&empty), &[]),
                    returns: f.get("returns").cloned(),
                };
                if target {
                    lib.functions.insert(name.clone(), c);
                } else {
                    lib.actions.insert(name.clone(), c);
                }
            }
        }
        lib.check_names()?;
        Ok(lib)
    }

    /// Section 1.3: library names MUST NOT reuse reserved names.
    fn check_names(&self) -> Result<(), LibraryError> {
        let reserved = |n: &str| {
            BUILTIN_FUNCTIONS.contains(&n)
                || BUILTIN_ACTIONS.contains(&n)
                || matches!(
                    n,
                    "Query" | "Mutation" | "Action" | "true" | "false" | "null"
                )
        };
        for n in self
            .components
            .keys()
            .chain(self.functions.keys())
            .chain(self.actions.keys())
        {
            if reserved(n) {
                return Err(LibraryError(format!("`{n}` is a reserved name")));
            }
        }
        for n in self.functions.keys().chain(self.actions.keys()) {
            if self.components.contains_key(n) {
                return Err(LibraryError(format!(
                    "`{n}` is both a component and a function"
                )));
            }
        }
        Ok(())
    }

    pub fn resolve<'a>(&'a self, schema: &'a Json) -> &'a Json {
        let mut s = schema;
        for _ in 0..8 {
            match ref_name(s).and_then(|n| self.defs.get(n)) {
                Some(d)
                    if !self
                        .components
                        .contains_key(ref_name(s).unwrap_or_default()) =>
                {
                    s = d
                }
                _ => break,
            }
        }
        s
    }

    fn ref_kind(&self, schema: &Json) -> Option<RefKind> {
        let name = ref_name(schema)?;
        if self.components.contains_key(name) {
            Some(RefKind::Component)
        } else if name == "ActionExpression"
            || self.actions.contains_key(name)
            || BUILTIN_ACTIONS.contains(&name)
        {
            Some(RefKind::Action)
        } else {
            None
        }
    }

    pub fn slot<'a>(&'a self, schema: &'a Json) -> Slot<'a> {
        if let Some(k) = self.ref_kind(schema) {
            return match k {
                RefKind::Component => Slot::Component,
                RefKind::Action => Slot::Action,
            };
        }
        let s = self.resolve(schema);
        if let Some(opts) = s
            .get("anyOf")
            .or_else(|| s.get("oneOf"))
            .and_then(Json::as_array)
        {
            let kinds: Vec<_> = opts.iter().map(|o| self.ref_kind(o)).collect();
            if !kinds.is_empty() && kinds.iter().all(|k| *k == Some(RefKind::Component)) {
                return Slot::Component;
            }
            if kinds.contains(&Some(RefKind::Action)) {
                return Slot::Action;
            }
        }
        match s.as_object() {
            Some(o) if o.is_empty() => Slot::Any,
            None => Slot::Any,
            Some(_) => Slot::Typed(s),
        }
    }

    pub fn is_action_name(&self, name: &str) -> bool {
        BUILTIN_ACTIONS.contains(&name) || self.actions.contains_key(name)
    }

    /// `Signature: Name(a*, b). * marks required`, for error hints.
    pub fn hint(c: &Callable) -> String {
        let args: Vec<String> = c
            .params
            .iter()
            .map(|p| {
                if p.required {
                    format!("{}*", p.name)
                } else {
                    p.name.clone()
                }
            })
            .collect();
        format!(
            "Signature: {}({}). * marks required",
            c.name,
            args.join(", ")
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum RefKind {
    Component,
    Action,
}

pub fn ref_name(schema: &Json) -> Option<&str> {
    schema.get("$ref")?.as_str()?.strip_prefix("#/$defs/")
}

fn str_field(v: &Json, k: &str) -> Option<String> {
    v.get(k).and_then(Json::as_str).map(str::to_string)
}

fn sig_and_desc(
    sigs: Option<&Map<String, Json>>,
    name: &str,
    def: &Json,
) -> (Option<String>, String) {
    let entry = sigs.and_then(|m| m.get(name));
    let signature = entry
        .and_then(|e| e.get("signature"))
        .and_then(Json::as_str)
        .map(str::to_string);
    let description = entry
        .and_then(|e| e.get("description"))
        .or_else(|| def.get("description"))
        .and_then(Json::as_str)
        .unwrap_or_default()
        .to_string();
    (signature, description)
}

fn params_of(def: &Json, bindable: &[String]) -> Vec<Param> {
    let required: Vec<&str> = def
        .get("required")
        .and_then(Json::as_array)
        .map(|a| a.iter().filter_map(Json::as_str).collect())
        .unwrap_or_default();
    def.get("properties")
        .and_then(Json::as_object)
        .map(|props| {
            props
                .iter()
                .map(|(k, s)| Param {
                    name: k.clone(),
                    schema: s.clone(),
                    required: required.contains(&k.as_str()),
                    default: s.get("default").cloned(),
                    bindable: bindable.iter().any(|b| b == k),
                })
                .collect()
        })
        .unwrap_or_default()
}

/// Props printed as `name: $binding<` or `name?: $binding<` in a signature.
fn bindable_props(sig: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut rest = sig;
    while let Some(pos) = rest.find("$binding<") {
        let before = rest[..pos].trim_end();
        let before = before.strip_suffix(':').unwrap_or(before).trim_end();
        let before = before.strip_suffix('?').unwrap_or(before);
        let start = before
            .rfind(|c: char| !(c.is_alphanumeric() || c == '_'))
            .map_or(0, |i| i + 1);
        if start < before.len() {
            out.push(before[start..].to_string());
        }
        rest = &rest[pos + "$binding<".len()..];
    }
    out
}

/// The raw `$defs` map (for prompt generation).
impl Library {
    pub fn defs(&self) -> &Map<String, Json> {
        &self.defs
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bindable_from_signature() {
        let s = "Input(name: string, placeholder?: string, value?: $binding<string>, rules?: {})";
        assert_eq!(bindable_props(s), vec!["value".to_string()]);
    }
}
