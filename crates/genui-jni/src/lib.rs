//! JNI entry points for the Kotlin binding (`bindings/kotlin`, class
//! `io.github.whit3rabbit.genui.Native`).
//!
//! A thin shim: every entry point copies its `byte[]` arguments into Rust memory, calls the
//! matching `genui_*` function from `genui-ffi`, and copies the result into a new `byte[]`.
//! The C ABI's rules hold unchanged: errors are a return code plus `genui_last_error` on the
//! same thread (the Kotlin side reads it through `lastError` right after the call), and
//! nothing returned points into genui's memory.
//!
//! No `jni` crate: JNI is called through its function table by index. The indices are fixed
//! by the JNI specification ("Interface Function Table") and are the same in the JDK's and
//! the NDK's `jni.h`.
//!
//! Strings cross as UTF-8 `byte[]`, not `jstring`: JNI's own string encoding is "modified
//! UTF-8", which differs from UTF-8 for NUL and for characters outside the BMP. The Kotlin
//! side encodes and refuses a NUL; this side appends the terminating NUL.
//!
//! Nothing here can panic (no indexing, no unwrap), and a panic could not unwind out of an
//! `extern "system"` function anyway: it would abort. Panics inside genui are caught by
//! `genui-ffi`'s own `guard`.

// JNI fixes the names (Java_<package>_<class>_<method>), and the JVM is the only caller of
// these `unsafe` functions: the Kotlin `Native` object is internal to the binding.
#![allow(non_snake_case, clippy::missing_safety_doc)]

use std::ffi::{c_void, CStr};
use std::os::raw::{c_char, c_int};
use std::ptr;

use genui_ffi::{
    genui_abi_version, genui_last_error, genui_library_free, genui_library_new, genui_merge,
    genui_prompt, genui_render, genui_repair_prompt, genui_stream_dispatch, genui_stream_finish,
    genui_stream_free, genui_stream_invalidate, genui_stream_new, genui_stream_push,
    genui_stream_render, genui_stream_set_env, genui_stream_set_field, genui_stream_set_state,
    genui_stream_tool_calls, genui_stream_tool_result, genui_string_free, genui_validate,
    GenuiLibrary, GenuiStream, GENUI_OK,
};

type JInt = i32;
type JLong = i64;
type JBoolean = u8;
/// `jobject`, `jclass`, `jbyteArray`, `jlongArray`, `jobjectArray`: all opaque references.
type JObject = *mut c_void;
/// `JNIEnv *`: a pointer to a pointer to the function table.
type Env = *mut *const *const c_void;

/// Returned when a result is too long for a Java array (2^31 - 1 bytes). Not a C ABI code;
/// the Kotlin side maps it to a message of its own, since `genui_last_error` knows nothing
/// of it. genui's input and evaluation limits keep results far below that size.
const ERR_OUTPUT_TOO_LARGE: c_int = -2;

const GET_ARRAY_LENGTH: usize = 171;
const SET_OBJECT_ARRAY_ELEMENT: usize = 174;
const NEW_BYTE_ARRAY: usize = 176;
const GET_BYTE_ARRAY_REGION: usize = 200;
const SET_BYTE_ARRAY_REGION: usize = 208;
const SET_LONG_ARRAY_REGION: usize = 212;

unsafe fn func(env: Env, index: usize) -> *const c_void {
    *(*env).add(index)
}

unsafe fn array_length(env: Env, a: JObject) -> JInt {
    let f = std::mem::transmute::<*const c_void, unsafe extern "system" fn(Env, JObject) -> JInt>(
        func(env, GET_ARRAY_LENGTH),
    );
    f(env, a)
}

unsafe fn new_byte_array(env: Env, len: JInt) -> JObject {
    let f = std::mem::transmute::<*const c_void, unsafe extern "system" fn(Env, JInt) -> JObject>(
        func(env, NEW_BYTE_ARRAY),
    );
    f(env, len)
}

unsafe fn get_byte_region(env: Env, a: JObject, len: JInt, buf: *mut u8) {
    let f = std::mem::transmute::<
        *const c_void,
        unsafe extern "system" fn(Env, JObject, JInt, JInt, *mut u8),
    >(func(env, GET_BYTE_ARRAY_REGION));
    f(env, a, 0, len, buf)
}

unsafe fn set_byte_region(env: Env, a: JObject, len: JInt, buf: *const u8) {
    let f = std::mem::transmute::<
        *const c_void,
        unsafe extern "system" fn(Env, JObject, JInt, JInt, *const u8),
    >(func(env, SET_BYTE_ARRAY_REGION));
    f(env, a, 0, len, buf)
}

unsafe fn set_object_element(env: Env, a: JObject, value: JObject) {
    let f = std::mem::transmute::<
        *const c_void,
        unsafe extern "system" fn(Env, JObject, JInt, JObject),
    >(func(env, SET_OBJECT_ARRAY_ELEMENT));
    f(env, a, 0, value)
}

unsafe fn set_long_element(env: Env, a: JObject, value: JLong) {
    let f = std::mem::transmute::<
        *const c_void,
        unsafe extern "system" fn(Env, JObject, JInt, JInt, *const JLong),
    >(func(env, SET_LONG_ARRAY_REGION));
    f(env, a, 0, 1, &value)
}

/// Copies a `byte[]`; an empty `Vec` for a null array.
unsafe fn bytes(env: Env, a: JObject) -> Vec<u8> {
    if a.is_null() {
        return Vec::new();
    }
    let len = array_length(env, a);
    let mut v = vec![0u8; usize::try_from(len).unwrap_or(0)];
    if !v.is_empty() {
        get_byte_region(env, a, len, v.as_mut_ptr());
    }
    v
}

/// Copies a `byte[]` of UTF-8 and appends a NUL; `None` for a null array (a C `NULL`).
unsafe fn c_string(env: Env, a: JObject) -> Option<Vec<u8>> {
    if a.is_null() {
        return None;
    }
    let mut v = bytes(env, a);
    v.push(0);
    Some(v)
}

fn ptr_of(s: &Option<Vec<u8>>) -> *const c_char {
    s.as_ref().map_or(ptr::null(), |v| v.as_ptr().cast())
}

/// A new `byte[]` holding `b`, or null with an `OutOfMemoryError` pending.
unsafe fn byte_array(env: Env, b: &[u8]) -> Result<JObject, c_int> {
    let len = JInt::try_from(b.len()).map_err(|_| ERR_OUTPUT_TOO_LARGE)?;
    let a = new_byte_array(env, len);
    if !a.is_null() && len > 0 {
        set_byte_region(env, a, len, b.as_ptr());
    }
    Ok(a)
}

/// Moves genui's result string into `out[0]` as a `byte[]` and frees it. Returns `rc`, or
/// `ERR_OUTPUT_TOO_LARGE`. When `NewByteArray` fails, `out[0]` stays null and the pending
/// `OutOfMemoryError` is thrown in Kotlin as the call returns.
unsafe fn give(env: Env, out: JObject, rc: c_int, s: *mut c_char) -> c_int {
    if s.is_null() {
        return rc;
    }
    let result = if rc == GENUI_OK {
        match byte_array(env, CStr::from_ptr(s).to_bytes()) {
            Ok(a) if !a.is_null() => {
                set_object_element(env, out, a);
                GENUI_OK
            }
            Ok(_) => GENUI_OK,
            Err(code) => code,
        }
    } else {
        rc
    };
    genui_string_free(s);
    result
}

fn lib(h: JLong) -> *const GenuiLibrary {
    h as usize as *const GenuiLibrary
}

fn stream(h: JLong) -> *mut GenuiStream {
    h as usize as *mut GenuiStream
}

#[no_mangle]
pub extern "system" fn Java_io_github_whit3rabbit_genui_Native_abiVersion(
    _env: Env,
    _class: JObject,
) -> JInt {
    genui_abi_version() as JInt
}

/// This thread's last genui error as UTF-8. Called right after a failed call, on the same
/// thread, so it reads that call's message.
#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_lastError(
    env: Env,
    _class: JObject,
) -> JObject {
    let len = genui_last_error(ptr::null_mut(), 0);
    let mut buf = vec![0u8; len.saturating_add(1)];
    let n = genui_last_error(buf.as_mut_ptr().cast(), buf.len()).min(len);
    byte_array(env, buf.get(..n).unwrap_or_default()).unwrap_or(ptr::null_mut())
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_libraryNew(
    env: Env,
    _class: JObject,
    spec: JObject,
    out: JObject,
) -> JInt {
    let spec = c_string(env, spec);
    let mut handle: *mut GenuiLibrary = ptr::null_mut();
    let rc = genui_library_new(ptr_of(&spec), &mut handle);
    if rc == GENUI_OK {
        set_long_element(env, out, handle as usize as JLong);
    }
    rc
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_libraryFree(
    _env: Env,
    _class: JObject,
    h: JLong,
) {
    genui_library_free(lib(h) as *mut GenuiLibrary);
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_prompt(
    env: Env,
    _class: JObject,
    h: JLong,
    options: JObject,
    out: JObject,
) -> JInt {
    let options = c_string(env, options);
    let mut s = ptr::null_mut();
    let rc = genui_prompt(lib(h), ptr_of(&options), &mut s);
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_render(
    env: Env,
    _class: JObject,
    h: JLong,
    text: JObject,
    is_final: JBoolean,
    out: JObject,
) -> JInt {
    let text = c_string(env, text);
    let mut s = ptr::null_mut();
    // genui_render takes a Rust `bool`, which must be 0 or 1.
    let rc = genui_render(lib(h), ptr_of(&text), is_final != 0, &mut s);
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_repairPrompt(
    env: Env,
    _class: JObject,
    h: JLong,
    text: JObject,
    out: JObject,
) -> JInt {
    let text = c_string(env, text);
    let mut s = ptr::null_mut();
    let rc = genui_repair_prompt(lib(h), ptr_of(&text), &mut s);
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamNew(
    env: Env,
    _class: JObject,
    h: JLong,
    out: JObject,
) -> JInt {
    let mut handle: *mut GenuiStream = ptr::null_mut();
    let rc = genui_stream_new(lib(h), &mut handle);
    if rc == GENUI_OK {
        set_long_element(env, out, handle as usize as JLong);
    }
    rc
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamFree(
    _env: Env,
    _class: JObject,
    h: JLong,
) {
    genui_stream_free(stream(h));
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamPush(
    env: Env,
    _class: JObject,
    h: JLong,
    chunk: JObject,
) -> JInt {
    let chunk = bytes(env, chunk);
    genui_stream_push(stream(h), chunk.as_ptr(), chunk.len())
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamRender(
    env: Env,
    _class: JObject,
    h: JLong,
    out: JObject,
) -> JInt {
    let mut s = ptr::null_mut();
    let rc = genui_stream_render(stream(h), &mut s);
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamFinish(
    env: Env,
    _class: JObject,
    h: JLong,
    out: JObject,
) -> JInt {
    let mut s = ptr::null_mut();
    let rc = genui_stream_finish(stream(h), &mut s);
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamSetState(
    env: Env,
    _class: JObject,
    h: JLong,
    name: JObject,
    value: JObject,
) -> JInt {
    let name = c_string(env, name);
    let value = c_string(env, value);
    genui_stream_set_state(stream(h), ptr_of(&name), ptr_of(&value))
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamSetEnv(
    env: Env,
    _class: JObject,
    h: JLong,
    json: JObject,
) -> JInt {
    let json = c_string(env, json);
    genui_stream_set_env(stream(h), ptr_of(&json))
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamToolCalls(
    env: Env,
    _class: JObject,
    h: JLong,
    out: JObject,
) -> JInt {
    let mut s = ptr::null_mut();
    let rc = genui_stream_tool_calls(stream(h), &mut s);
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamToolResult(
    env: Env,
    _class: JObject,
    h: JLong,
    id: JLong,
    result: JObject,
    error: JObject,
    out: JObject,
) -> JInt {
    let result = c_string(env, result);
    let error = c_string(env, error);
    let mut s = ptr::null_mut();
    // Kotlin has no unsigned `long` in JNI: the id's bits pass through unchanged.
    let rc = genui_stream_tool_result(
        stream(h),
        id as u64,
        ptr_of(&result),
        ptr_of(&error),
        &mut s,
    );
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamDispatch(
    env: Env,
    _class: JObject,
    h: JLong,
    pointer: JObject,
    form: JObject,
    label: JObject,
    out: JObject,
) -> JInt {
    let pointer = c_string(env, pointer);
    let form = c_string(env, form);
    let label = c_string(env, label);
    let mut s = ptr::null_mut();
    let rc = genui_stream_dispatch(
        stream(h),
        ptr_of(&pointer),
        ptr_of(&form),
        ptr_of(&label),
        &mut s,
    );
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamInvalidate(
    env: Env,
    _class: JObject,
    h: JLong,
    statement: JObject,
) -> JInt {
    let statement = c_string(env, statement);
    genui_stream_invalidate(stream(h), ptr_of(&statement))
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_streamSetField(
    env: Env,
    _class: JObject,
    h: JLong,
    form: JObject,
    name: JObject,
    value: JObject,
    component_type: JObject,
) -> JInt {
    let form = c_string(env, form);
    let name = c_string(env, name);
    let value = c_string(env, value);
    let component_type = c_string(env, component_type);
    genui_stream_set_field(
        stream(h),
        ptr_of(&form),
        ptr_of(&name),
        ptr_of(&value),
        ptr_of(&component_type),
    )
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_merge(
    env: Env,
    _class: JObject,
    current: JObject,
    patch: JObject,
    out: JObject,
) -> JInt {
    let current = c_string(env, current);
    let patch = c_string(env, patch);
    let mut s = ptr::null_mut();
    let rc = genui_merge(ptr_of(&current), ptr_of(&patch), &mut s);
    give(env, out, rc, s)
}

#[no_mangle]
pub unsafe extern "system" fn Java_io_github_whit3rabbit_genui_Native_validate(
    env: Env,
    _class: JObject,
    value: JObject,
    rules: JObject,
    out: JObject,
) -> JInt {
    let value = c_string(env, value);
    let rules = c_string(env, rules);
    let mut s = ptr::null_mut();
    let rc = genui_validate(ptr_of(&value), ptr_of(&rules), &mut s);
    give(env, out, rc, s)
}
