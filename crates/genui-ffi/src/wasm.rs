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

/// Alignment of every buffer from [`genui_alloc`]. Out-parameter slots are written as
/// pointers, so a buffer must be at least pointer-aligned; 8 also covers a 64-bit host
/// reading a slot as `u64`.
const ALIGN: usize = 8;

/// `len` bytes, aligned to 8, uninitialised. Null when the allocation fails. A zero length
/// gives a dangling non-null pointer that must not be read and is a no-op to free.
#[no_mangle]
pub extern "C" fn genui_alloc(len: usize) -> *mut u8 {
    if len == 0 {
        return NonNull::<u64>::dangling().as_ptr().cast();
    }
    match Layout::from_size_align(len, ALIGN) {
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
    if let Ok(layout) = Layout::from_size_align(len, ALIGN) {
        dealloc(ptr, layout);
    }
}
