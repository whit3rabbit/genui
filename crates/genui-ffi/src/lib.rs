//! C ABI over `genui-lang`, declared by hand in `include/genui.h`.
//!
//! The contract (also at the top of the header):
//! 1. Errors: every fallible call returns `GENUI_OK` (0) or a non-zero code, and
//!    `genui_last_error` on the same thread then holds a message.
//! 2. Ownership: `const char *` arguments are borrowed for the call. A `char **` result is a
//!    new allocation the caller frees with `genui_string_free`. Handles are freed by their
//!    own free function. Nothing returns a pointer into this crate's state.
//! 3. JSON: specs, options, values and results are JSON strings with camelCase keys.
//! 4. Threads: a library handle is immutable and may be shared across threads. A stream is
//!    used by one thread at a time. Nothing here starts a thread or does I/O.
//!
//! Unwinding into C is undefined behaviour, so every entry point runs inside [`guard`].

use std::cell::RefCell;
use std::ffi::{CStr, CString};
use std::os::raw::{c_char, c_int};
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;

use genui_lang::{
    merge, repair_prompt, system_prompt, validate, Dispatch, Env, Library, Rendered, StateStore,
    StdHost, Stream, Validation, Value, MAX_SOURCE_BYTES,
};
use serde_json::Value as Json;

// `genui_alloc` / `genui_dealloc`: buffers for a JavaScript host (bindings/typescript).
#[cfg(target_family = "wasm")]
mod wasm;

/// Must equal `GENUI_ABI_VERSION` in `include/genui.h` (checked by a test).
pub const ABI_VERSION: u32 = 2;

pub const GENUI_OK: c_int = 0;
/// A null pointer, text that is not UTF-8, or a value outside its allowed set.
pub const GENUI_ERR_INVALID_ARGUMENT: c_int = 1;
/// A JSON argument did not parse.
pub const GENUI_ERR_JSON: c_int = 2;
/// The library spec was rejected.
pub const GENUI_ERR_LIBRARY: c_int = 3;
/// A stream would grow past the source size limit; the chunk was not added.
pub const GENUI_ERR_LIMIT: c_int = 4;
/// A panic was caught at the boundary: a bug in this crate. Nothing happened.
pub const GENUI_ERR_PANIC: c_int = 5;

thread_local! {
    static LAST_ERROR: RefCell<String> = const { RefCell::new(String::new()) };
}

fn fail(code: c_int, message: impl Into<String>) -> c_int {
    let message = message.into();
    LAST_ERROR.with(|slot| *slot.borrow_mut() = message);
    code
}

/// Runs `body` with this thread's error cleared and panics caught.
fn guard(body: impl FnOnce() -> Result<(), (c_int, String)>) -> c_int {
    LAST_ERROR.with(|slot| slot.borrow_mut().clear());
    match catch_unwind(AssertUnwindSafe(body)) {
        Ok(Ok(())) => GENUI_OK,
        Ok(Err((code, message))) => fail(code, message),
        Err(payload) => {
            let detail = payload
                .downcast_ref::<&str>()
                .map(|s| (*s).to_string())
                .or_else(|| payload.downcast_ref::<String>().cloned())
                .unwrap_or_else(|| "non-string panic payload".into());
            fail(
                GENUI_ERR_PANIC,
                format!("internal error (please report): {detail}"),
            )
        }
    }
}

type R = Result<(), (c_int, String)>;

fn invalid(message: impl Into<String>) -> (c_int, String) {
    (GENUI_ERR_INVALID_ARGUMENT, message.into())
}

/// Borrows a required C string.
///
/// # Safety
/// `ptr` is null or a NUL-terminated string valid for the call.
unsafe fn required<'a>(ptr: *const c_char, name: &str) -> Result<&'a str, (c_int, String)> {
    if ptr.is_null() {
        return Err(invalid(format!("{name} must not be null")));
    }
    CStr::from_ptr(ptr)
        .to_str()
        .map_err(|_| invalid(format!("{name} must be UTF-8")))
}

/// Parses an optional JSON argument: null means `null`.
///
/// # Safety
/// As [`required`].
unsafe fn json_arg(ptr: *const c_char, name: &str) -> Result<Json, (c_int, String)> {
    if ptr.is_null() {
        return Ok(Json::Null);
    }
    let s = required(ptr, name)?;
    serde_json::from_str(s).map_err(|e| (GENUI_ERR_JSON, format!("{name}: {e}")))
}

/// Writes `value` to `out` as a new C string.
///
/// # Safety
/// `out` is null or points to a writable `char *`.
unsafe fn emit(value: &str, out: *mut *mut c_char) -> R {
    if out.is_null() {
        return Err(invalid("out must not be null"));
    }
    // serde_json escapes NUL as \u0000, so JSON never holds one; a prompt could only if
    // the library spec did, and CString refuses it rather than truncating.
    let s = CString::new(value).map_err(|_| invalid("result contains a NUL byte"))?;
    *out = s.into_raw();
    Ok(())
}

/// The library and its spec JSON (the prompt reads the spec; `Library` keeps only what
/// validation and evaluation need). Shared by streams through the `Arc`, so freeing the
/// handle while a stream is open is safe.
pub struct GenuiLibrary {
    inner: Arc<LibInner>,
}

struct LibInner {
    lib: Library,
    spec: Json,
}

pub struct GenuiStream {
    lib: Arc<LibInner>,
    stream: Stream,
    /// The Intelligent UI functions, with the clock and zone from `genui_stream_set_env`.
    host: StdHost,
    /// The start of a UTF-8 sequence split across pushes (at most 3 bytes).
    pending: Vec<u8>,
}

fn render_json(r: &Rendered, state: &StateStore) -> String {
    let mut v = serde_json::to_value(r).unwrap_or(Json::Null);
    if let Json::Object(m) = &mut v {
        let s: serde_json::Map<String, Json> = state
            .iter()
            .map(|(k, x)| (k.clone(), x.to_plain_json()))
            .collect();
        m.insert("state".into(), Json::Object(s));
    }
    v.to_string()
}

/// # Safety
/// No preconditions.
#[no_mangle]
pub extern "C" fn genui_abi_version() -> u32 {
    ABI_VERSION
}

/// Copies this thread's last error into `buf` (NUL-terminated, cut to `cap - 1` bytes) and
/// returns its full length in bytes. `buf` may be null to ask for the length.
///
/// # Safety
/// `buf` is null or points to `cap` writable bytes.
#[no_mangle]
pub unsafe extern "C" fn genui_last_error(buf: *mut c_char, cap: usize) -> usize {
    LAST_ERROR.with(|slot| {
        let message = slot.borrow();
        let bytes = message.as_bytes();
        if !buf.is_null() && cap > 0 {
            let n = bytes.len().min(cap - 1);
            std::ptr::copy_nonoverlapping(bytes.as_ptr(), buf.cast::<u8>(), n);
            *buf.add(n) = 0;
        }
        bytes.len()
    })
}

/// # Safety
/// `s` is null or a string this library returned and has not been freed.
#[no_mangle]
pub unsafe extern "C" fn genui_string_free(s: *mut c_char) {
    if !s.is_null() {
        drop(CString::from_raw(s));
    }
}

/// # Safety
/// `spec_json` is a C string; `out` points to a writable handle pointer.
#[no_mangle]
pub unsafe extern "C" fn genui_library_new(
    spec_json: *const c_char,
    out: *mut *mut GenuiLibrary,
) -> c_int {
    guard(|| {
        if out.is_null() {
            return Err(invalid("out must not be null"));
        }
        let spec = json_arg(spec_json, "spec_json")?;
        if spec.is_null() {
            return Err(invalid("spec_json must not be null"));
        }
        let lib = Library::from_value(&spec).map_err(|e| (GENUI_ERR_LIBRARY, e.to_string()))?;
        let handle = GenuiLibrary {
            inner: Arc::new(LibInner { lib, spec }),
        };
        *out = Box::into_raw(Box::new(handle));
        Ok(())
    })
}

/// # Safety
/// `lib` is null or a handle from `genui_library_new` that has not been freed.
#[no_mangle]
pub unsafe extern "C" fn genui_library_free(lib: *mut GenuiLibrary) {
    if !lib.is_null() {
        drop(Box::from_raw(lib));
    }
}

/// # Safety
/// `lib` is null or a live handle.
unsafe fn lib_ref<'a>(lib: *const GenuiLibrary) -> Result<&'a GenuiLibrary, (c_int, String)> {
    lib.as_ref().ok_or_else(|| invalid("lib must not be null"))
}

/// The system prompt for the library. `options_json` may be null.
///
/// # Safety
/// `lib` is a live handle, `options_json` null or a C string, `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_prompt(
    lib: *const GenuiLibrary,
    options_json: *const c_char,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        let lib = lib_ref(lib)?;
        let options = json_arg(options_json, "options_json")?;
        let p = system_prompt(&lib.inner.spec, &options)
            .map_err(|e| (GENUI_ERR_JSON, e.to_string()))?;
        emit(&p, out)
    })
}

/// Parses and renders a whole reply once. `is_final` is false for text still streaming.
///
/// # Safety
/// `lib` is a live handle, `text` a C string, `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_render(
    lib: *const GenuiLibrary,
    text: *const c_char,
    is_final: bool,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        let lib = lib_ref(lib)?;
        let text = required(text, "text")?;
        let (r, state) = genui_lang::render(text, &lib.inner.lib, is_final, &StdHost::default());
        emit(&render_json(&r, &state), out)
    })
}

/// The next user message for a model whose finished reply has problems, or an empty string
/// when there is nothing to repair.
///
/// # Safety
/// `lib` is a live handle, `text` a C string, `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_repair_prompt(
    lib: *const GenuiLibrary,
    text: *const c_char,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        let lib = lib_ref(lib)?;
        let text = required(text, "text")?;
        // Any clock and seed will do: only what fails matters, and without them a correct
        // `@Today()` would be reported to the model as its mistake.
        let host = StdHost::new(Env {
            now_ms: Some(0.0),
            offsets: vec![(0.0, 0.0)],
            seed: Some(0),
        });
        let p = repair_prompt(text, &lib.inner.lib, &host).unwrap_or_default();
        emit(&p, out)
    })
}

/// # Safety
/// `lib` is a live handle; `out` points to a writable handle pointer.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_new(
    lib: *const GenuiLibrary,
    out: *mut *mut GenuiStream,
) -> c_int {
    guard(|| {
        let lib = lib_ref(lib)?;
        if out.is_null() {
            return Err(invalid("out must not be null"));
        }
        let s = GenuiStream {
            lib: Arc::clone(&lib.inner),
            stream: Stream::new(),
            host: StdHost::default(),
            pending: Vec::new(),
        };
        *out = Box::into_raw(Box::new(s));
        Ok(())
    })
}

/// # Safety
/// `s` is null or a live stream handle.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_free(s: *mut GenuiStream) {
    if !s.is_null() {
        drop(Box::from_raw(s));
    }
}

/// # Safety
/// `s` is null or a live stream handle used by this thread only.
unsafe fn stream_mut<'a>(s: *mut GenuiStream) -> Result<&'a mut GenuiStream, (c_int, String)> {
    s.as_mut().ok_or_else(|| invalid("stream must not be null"))
}

/// Splits `pending + bytes` into the valid UTF-8 text and an incomplete tail. Invalid
/// UTF-8 is an error and changes nothing.
fn take_utf8(pending: &[u8], bytes: &[u8]) -> Result<(String, Vec<u8>), String> {
    let mut all = Vec::with_capacity(pending.len() + bytes.len());
    all.extend_from_slice(pending);
    all.extend_from_slice(bytes);
    match std::str::from_utf8(&all) {
        Ok(s) => Ok((s.to_string(), Vec::new())),
        // `error_len` is None when the input ends inside a sequence: keep the tail.
        Err(e) if e.error_len().is_none() => {
            let cut = e.valid_up_to();
            let text = String::from_utf8(all[..cut].to_vec()).map_err(|e| e.to_string())?;
            Ok((text, all[cut..].to_vec()))
        }
        Err(e) => Err(format!("chunk is not UTF-8 (at byte {})", e.valid_up_to())),
    }
}

/// Appends raw bytes. A UTF-8 sequence may be split across pushes.
///
/// # Safety
/// `s` is a live stream handle; `bytes` points to `len` readable bytes (may be null when
/// `len` is 0).
#[no_mangle]
pub unsafe extern "C" fn genui_stream_push(
    s: *mut GenuiStream,
    bytes: *const u8,
    len: usize,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        if len == 0 {
            return Ok(());
        }
        if bytes.is_null() {
            return Err(invalid("bytes must not be null when len > 0"));
        }
        let chunk = std::slice::from_raw_parts(bytes, len);
        // A push after finish starts a new reply (Stream::push resets), so the finished
        // text does not count toward the new one's limit.
        let kept = if s.stream.is_finished() {
            0
        } else {
            s.stream.text().len()
        };
        let total = kept + s.pending.len() + len;
        if total > MAX_SOURCE_BYTES {
            return Err((
                GENUI_ERR_LIMIT,
                format!("the reply would pass {MAX_SOURCE_BYTES} bytes; chunk not added"),
            ));
        }
        let (text, tail) = take_utf8(&s.pending, chunk).map_err(invalid)?;
        s.stream.push(&text);
        s.pending = tail;
        Ok(())
    })
}

/// Renders the text pushed so far.
///
/// # Safety
/// `s` is a live stream handle; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_render(s: *mut GenuiStream, out: *mut *mut c_char) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        let r = s.stream.render(&s.lib.lib, &s.host);
        emit(&render_json(&r, s.stream.state()), out)
    })
}

/// Ends the stream and renders it final. A push after this starts a new reply.
///
/// # Safety
/// `s` is a live stream handle; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_finish(s: *mut GenuiStream, out: *mut *mut c_char) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        if !s.pending.is_empty() {
            return Err(invalid("the stream ended inside a UTF-8 sequence"));
        }
        let r = s.stream.finish(&s.lib.lib, &s.host);
        emit(&render_json(&r, s.stream.state()), out)
    })
}

/// Records user input: `name` is a state name with its `$` (`"$sel"`), `value_json` any JSON.
/// The next render uses it, and later defaults never overwrite it.
///
/// # Safety
/// `s` is a live stream handle; `name` and `value_json` are C strings.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_set_state(
    s: *mut GenuiStream,
    name: *const c_char,
    value_json: *const c_char,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        let name = required(name, "name")?;
        let valid = name.len() > 1
            && name.starts_with('$')
            && name[1..]
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_');
        if !valid {
            return Err(invalid("name must be a state name such as \"$sel\""));
        }
        if value_json.is_null() {
            return Err(invalid("value_json must not be null"));
        }
        let v = json_arg(value_json, "value_json")?;
        s.stream.set_state(name, Value::from_json(&v));
        Ok(())
    })
}

/// What the app knows and genui does not: `{"nowMs", "offsets", "seed"}`, each optional.
/// Replaces the whole environment; the next render uses it. It survives a new reply.
///
/// # Safety
/// `s` is a live stream handle; `env_json` a C string.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_set_env(
    s: *mut GenuiStream,
    env_json: *const c_char,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        if env_json.is_null() {
            return Err(invalid("env_json must not be null"));
        }
        let env = Env::from_json(&json_arg(env_json, "env_json")?).map_err(invalid)?;
        s.host.set_env(env);
        Ok(())
    })
}

/// Borrows an optional C string: null is `None`.
///
/// # Safety
/// As [`required`].
unsafe fn optional<'a>(ptr: *const c_char, name: &str) -> Result<Option<&'a str>, (c_int, String)> {
    if ptr.is_null() {
        Ok(None)
    } else {
        required(ptr, name).map(Some)
    }
}

fn dispatch_json(d: &Dispatch) -> String {
    serde_json::to_string(d).unwrap_or_else(|_| "{}".into())
}

/// The queries due now, as `{"calls": [ToolCall], "queries": {name: {loading, refetching,
/// error}}}`. Each call is returned once; answer it with `genui_stream_tool_result`.
///
/// # Safety
/// `s` is a live stream handle; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_tool_calls(
    s: *mut GenuiStream,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        let calls = s.stream.tool_calls(&s.lib.lib, &s.host);
        let v = serde_json::json!({ "calls": calls, "queries": s.stream.query_status() });
        emit(&v.to_string(), out)
    })
}

/// The host's answer to tool call `id`: `result_json` on success, or `error` (a message; one
/// starting `tool-not-found:` reports that code). Exactly one is non-null. Writes a Dispatch.
///
/// # Safety
/// `s` is a live stream handle; `result_json` and `error` null or C strings; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_tool_result(
    s: *mut GenuiStream,
    id: u64,
    result_json: *const c_char,
    error: *const c_char,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        let result = match (result_json.is_null(), optional(error, "error")?) {
            (false, None) => Ok(Value::from_json(&json_arg(result_json, "result_json")?)),
            (true, Some(e)) => Err(e.to_string()),
            _ => return Err(invalid("exactly one of result_json and error must be set")),
        };
        if out.is_null() {
            return Err(invalid("out must not be null"));
        }
        let d = s.stream.tool_result(&s.lib.lib, &s.host, id, result);
        emit(&dispatch_json(&d), out)
    })
}

/// The user triggered an action. `pointer` is the JSON pointer of an action value in the last
/// render's `root`, or null for a component with no action (sends `continue_conversation` with
/// `label`). `form` is the nearest form's name or null. Writes a Dispatch:
/// `{"events": [...], "calls": [ToolCall], "errors": [...]}`.
///
/// # Safety
/// `s` is a live stream handle; the strings null or C strings; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_dispatch(
    s: *mut GenuiStream,
    pointer: *const c_char,
    form: *const c_char,
    label: *const c_char,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        let pointer = optional(pointer, "pointer")?;
        let form = optional(form, "form")?;
        let label = optional(label, "label")?.unwrap_or("");
        if out.is_null() {
            return Err(invalid("out must not be null"));
        }
        let d = s
            .stream
            .dispatch(&s.lib.lib, &s.host, pointer, form, label)
            .map_err(invalid)?;
        emit(&dispatch_json(&d), out)
    })
}

/// Fetch query `statement` again on the next `genui_stream_tool_calls` (a refresh timer, a
/// retry). An unknown name does nothing.
///
/// # Safety
/// `s` is a live stream handle; `statement` a C string.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_invalidate(
    s: *mut GenuiStream,
    statement: *const c_char,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        s.stream.invalidate(required(statement, "statement")?);
        Ok(())
    })
}

/// A form field the user changed: `form` the nearest form's name or null for a page-level
/// field, `value_json` any JSON, `component_type` null or the host's field kind ("input").
/// Reaches the host in each event's `formState`.
///
/// # Safety
/// `s` is a live stream handle; `name` and `value_json` C strings; the others null or C strings.
#[no_mangle]
pub unsafe extern "C" fn genui_stream_set_field(
    s: *mut GenuiStream,
    form: *const c_char,
    name: *const c_char,
    value_json: *const c_char,
    component_type: *const c_char,
) -> c_int {
    guard(|| {
        let s = stream_mut(s)?;
        let form = optional(form, "form")?;
        let name = required(name, "name")?;
        if value_json.is_null() {
            return Err(invalid("value_json must not be null"));
        }
        let v = json_arg(value_json, "value_json")?;
        let ct = optional(component_type, "component_type")?;
        s.stream.set_field(form, name, Value::from_json(&v), ct);
        Ok(())
    })
}

/// Edit mode: applies `patch` to `current` and returns the merged program text.
///
/// # Safety
/// `current` and `patch` are C strings; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_merge(
    current: *const c_char,
    patch: *const c_char,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        let current = required(current, "current")?;
        let patch = required(patch, "patch")?;
        if current.len() > MAX_SOURCE_BYTES || patch.len() > MAX_SOURCE_BYTES {
            return Err((
                GENUI_ERR_LIMIT,
                format!("input passes {MAX_SOURCE_BYTES} bytes"),
            ));
        }
        emit(&merge(current, patch), out)
    })
}

/// Checks a field value against validation rules. Result:
/// `{"result":"valid"}`, `{"result":"invalid","rule":"..."}` or
/// `{"result":"unchecked","rule":"pattern"}` (never treat unchecked as valid).
///
/// # Safety
/// `value_json` and `rules_json` are C strings; `out` writable.
#[no_mangle]
pub unsafe extern "C" fn genui_validate(
    value_json: *const c_char,
    rules_json: *const c_char,
    out: *mut *mut c_char,
) -> c_int {
    guard(|| {
        if value_json.is_null() || rules_json.is_null() {
            return Err(invalid("value_json and rules_json must not be null"));
        }
        let value = Value::from_json(&json_arg(value_json, "value_json")?);
        let rules = json_arg(rules_json, "rules_json")?;
        let j = match validate(&value, &rules) {
            Validation::Valid => serde_json::json!({ "result": "valid" }),
            Validation::Invalid(rule) => serde_json::json!({ "result": "invalid", "rule": rule }),
            Validation::Unchecked(rule) => {
                serde_json::json!({ "result": "unchecked", "rule": rule })
            }
        };
        emit(&j.to_string(), out)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn split_utf8_is_kept_for_the_next_push() {
        let e = "é".as_bytes();
        let (t, tail) = take_utf8(&[], &[b'a', e[0]]).unwrap();
        assert_eq!((t.as_str(), tail.as_slice()), ("a", &e[..1]));
        let (t, tail) = take_utf8(&tail, &e[1..]).unwrap();
        assert_eq!((t.as_str(), tail.len()), ("é", 0));
        assert!(take_utf8(&[], &[0xFF]).is_err());
    }
}
