//! Memory exports for WebAssembly hosts (`bindings/typescript`).
//!
//! A JavaScript host cannot call `malloc` inside this module's memory, so it asks for buffers
//! here: argument strings (UTF-8 plus a NUL) and the `char **` / handle slots that results
//! are written to. Everything else is the C ABI of `include/genui.h`, unchanged. These two
//! exist only in a wasm build, so the native header and its export test stay as they are.
//!
//! On `wasm32-unknown-unknown` a panic aborts (a trap) instead of unwinding, so `guard`
//! cannot turn it into `GENUI_ERR_PANIC`. The TypeScript wrapper treats a trap as fatal for
//! the instance and refuses further calls on it.

use std::alloc::{alloc, dealloc, Layout};
use std::ptr::NonNull;

/// `len` bytes, alignment 1, uninitialised. Null when the allocation fails. A zero length
/// gives a dangling non-null pointer that must not be read and is a no-op to free.
#[no_mangle]
pub extern "C" fn genui_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return NonNull::dangling().as_ptr();
    }
    match Layout::from_size_align(len, 1) {
        // SAFETY: the layout has a non-zero size.
        Ok(layout) => unsafe { alloc(layout) },
        Err(_) => std::ptr::null_mut(),
    }
}

/// Frees a buffer from [`genui_alloc`].
///
/// # Safety
/// `ptr` came from `genui_alloc(len)` with this same `len` and has not been freed.
#[no_mangle]
pub unsafe extern "C" fn genui_dealloc(ptr: *mut u8, len: usize) {
    if len == 0 || ptr.is_null() {
        return;
    }
    if let Ok(layout) = Layout::from_size_align(len, 1) {
        dealloc(ptr, layout);
    }
}
