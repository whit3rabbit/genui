"""Python binding over genui's C ABI (crates/genui-ffi/include/genui.h), with ctypes.

The shared library does no I/O, starts no threads, never calls a tool and never opens a
URL: actions and tool calls come back as data for the host to carry out. Results are the
JSON of docs/API.md, parsed with `json.loads` into plain dicts (see `_types.py`).

    from genui import Genui
    g = Genui()                       # or Genui("/path/to/libgenui_ffi.dylib")
    with g.library(spec_json) as lib:
        print(lib.render('root = Stack([Text("hi")])')["root"])
"""

from __future__ import annotations

import ctypes
import json
import os
import sys
import threading
from ctypes import POINTER, byref, c_bool, c_char_p, c_int, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p
from enum import IntEnum
from pathlib import Path
from typing import Any, Callable, Mapping, Optional, TypeVar, Union, cast

from ._types import (
    Diagnostic,
    Dispatch,
    HostEvent,
    Json,
    LangError,
    QueryStatus,
    RenderResult,
    ToolCall,
    ToolCalls,
    ValidationResult,
)

__all__ = [
    "ABI_VERSION",
    "Diagnostic",
    "Dispatch",
    "ErrorCode",
    "Genui",
    "GenuiError",
    "HostEvent",
    "Json",
    "LangError",
    "Library",
    "QueryStatus",
    "RenderResult",
    "Stream",
    "ToolCall",
    "ToolCalls",
    "ValidationResult",
]

# Must equal GENUI_ABI_VERSION in genui.h.
ABI_VERSION = 2

# The environment variable naming the shared library, when no path is passed to Genui().
LIB_ENV = "GENUI_LIB"


class ErrorCode(IntEnum):
    INVALID_ARGUMENT = 1
    JSON = 2
    LIBRARY = 3
    LIMIT = 4
    PANIC = 5


class GenuiError(Exception):
    """A non-zero return from the library, or an argument refused before the call.
    `code` is an `ErrorCode` value."""

    def __init__(self, code: int, message: str) -> None:
        super().__init__(message)
        try:
            self.code: int = ErrorCode(code)
        except ValueError:
            self.code = code
        self.message = message


def _lib_name() -> str:
    if sys.platform == "darwin":
        return "libgenui_ffi.dylib"
    if sys.platform == "win32":
        return "genui_ffi.dll"
    return "libgenui_ffi.so"


def _find_library(path: Union[str, "os.PathLike[str]", None]) -> str:
    # Only explicit places: no search of the working directory or the system's library
    # path, so the library loaded is the one the host meant.
    if path is not None:
        return os.fspath(path)
    env = os.environ.get(LIB_ENV)
    if env:
        return env
    bundled = Path(__file__).resolve().parent / _lib_name()
    if bundled.is_file():
        return str(bundled)
    raise GenuiError(
        ErrorCode.INVALID_ARGUMENT,
        f"genui: no shared library: pass a path, set {LIB_ENV}, or run build-lib.sh",
    )


_OUT = POINTER(c_void_p)

# (name, restype, argtypes). Every function is declared, so ctypes never guesses an int
# where a pointer goes (pointers are 64 bits, int is 32).
_SIGNATURES = [
    ("genui_abi_version", c_uint32, []),
    ("genui_last_error", c_size_t, [c_char_p, c_size_t]),
    ("genui_string_free", None, [c_void_p]),
    ("genui_library_new", c_int, [c_char_p, _OUT]),
    ("genui_library_free", None, [c_void_p]),
    ("genui_prompt", c_int, [c_void_p, c_char_p, _OUT]),
    ("genui_render", c_int, [c_void_p, c_char_p, c_bool, _OUT]),
    ("genui_repair_prompt", c_int, [c_void_p, c_char_p, _OUT]),
    ("genui_stream_new", c_int, [c_void_p, _OUT]),
    ("genui_stream_free", None, [c_void_p]),
    ("genui_stream_push", c_int, [c_void_p, POINTER(c_uint8), c_size_t]),
    ("genui_stream_render", c_int, [c_void_p, _OUT]),
    ("genui_stream_finish", c_int, [c_void_p, _OUT]),
    ("genui_stream_set_state", c_int, [c_void_p, c_char_p, c_char_p]),
    ("genui_stream_set_env", c_int, [c_void_p, c_char_p]),
    ("genui_stream_tool_calls", c_int, [c_void_p, _OUT]),
    ("genui_stream_tool_result", c_int, [c_void_p, c_uint64, c_char_p, c_char_p, _OUT]),
    ("genui_stream_dispatch", c_int, [c_void_p, c_char_p, c_char_p, c_char_p, _OUT]),
    ("genui_stream_invalidate", c_int, [c_void_p, c_char_p]),
    ("genui_stream_set_field", c_int, [c_void_p, c_char_p, c_char_p, c_char_p, c_char_p]),
    ("genui_merge", c_int, [c_char_p, c_char_p, _OUT]),
    ("genui_validate", c_int, [c_char_p, c_char_p, _OUT]),
]


def _cstr(s: str, name: str) -> bytes:
    """UTF-8 bytes for a `const char *` argument. A NUL would cut the string short in C,
    so it is refused, as is a lone surrogate, which has no UTF-8 form."""
    if not isinstance(s, str):
        raise TypeError(f"{name} must be a str, not {type(s).__name__}")
    if "\0" in s:
        raise GenuiError(ErrorCode.INVALID_ARGUMENT, f"{name} must not contain a NUL character")
    try:
        return s.encode("utf-8")
    except UnicodeEncodeError as e:
        raise GenuiError(ErrorCode.INVALID_ARGUMENT, f"{name} is not valid Unicode: {e}") from None


def _opt_cstr(s: Optional[str], name: str) -> Optional[bytes]:
    return None if s is None else _cstr(s, name)


def _json_arg(value: Json, name: str) -> bytes:
    try:
        # allow_nan=False: NaN and Infinity are not JSON.
        text = json.dumps(value, allow_nan=False)
    except (TypeError, ValueError) as e:
        raise GenuiError(ErrorCode.JSON, f"{name} is not JSON: {e}") from None
    return _cstr(text, name)


def _spec_arg(spec: Union[str, Mapping[str, Any]], name: str) -> bytes:
    # Text passes through untouched: the prompt prints schemas in key order, so the spec
    # must reach genui as written. A dict is encoded in its own (insertion) order.
    if isinstance(spec, str):
        return _cstr(spec, name)
    return _json_arg(cast(Json, spec), name)


class _Core:
    """One loaded shared library and the calls into it."""

    def __init__(self, path: Union[str, "os.PathLike[str]", None]) -> None:
        self.path = _find_library(path)
        self.lib = ctypes.CDLL(self.path)
        for fname, restype, argtypes in _SIGNATURES:
            fn = getattr(self.lib, fname)
            fn.restype = restype
            fn.argtypes = argtypes

    def check(self, rc: int) -> None:
        if rc == 0:
            return
        # The error is thread-local in the library. ctypes runs both calls on this thread
        # with nothing of ours in between, so this reads the error of the call that failed.
        n = self.lib.genui_last_error(None, 0)
        message = f"genui error {rc}"
        if n > 0:
            buf = ctypes.create_string_buffer(n + 1)
            self.lib.genui_last_error(buf, n + 1)
            message = buf.raw[:n].decode("utf-8", "replace")
        raise GenuiError(rc, message)

    def take_string(self, slot: c_void_p) -> str:
        """Reads the string the library wrote to `slot`, then frees it."""
        ptr = slot.value
        if not ptr:
            raise GenuiError(ErrorCode.PANIC, "genui: a call succeeded without a result")
        try:
            # The library only returns UTF-8: anything else is a bug worth seeing.
            return ctypes.string_at(ptr).decode("utf-8")
        finally:
            self.lib.genui_string_free(ptr)

    def call_string(self, call: Callable[[Any], int]) -> str:
        slot = c_void_p()
        rc = call(byref(slot))
        if rc != 0:
            # A failed call writes nothing; free anything it did write anyway, so an error
            # path cannot leak.
            if slot.value:
                self.lib.genui_string_free(slot.value)
            self.check(rc)
        return self.take_string(slot)

    def call_json(self, call: Callable[[Any], int]) -> Any:
        return json.loads(self.call_string(call))


_T = TypeVar("_T")


class _Handle:
    """A handle the library allocated. Calls on it and `close` hold one lock, so closing
    from another thread cannot free it under a running call. This also makes calls on one
    handle run one at a time, which genui.h requires of a stream."""

    _kind = "handle"

    def __init__(self, core: _Core, handle: int, free: Callable[[int], None]) -> None:
        self._core = core
        self._handle: Optional[int] = handle
        self._free = free
        self._lock = threading.RLock()

    def _with(self, body: Callable[[int], _T]) -> _T:
        with self._lock:
            if self._handle is None:
                raise GenuiError(ErrorCode.INVALID_ARGUMENT, f"genui: {self._kind} was closed")
            return body(self._handle)

    def close(self) -> None:
        """Frees the handle. Safe to call twice."""
        with self._lock:
            if self._handle is not None:
                handle, self._handle = self._handle, None
                self._free(handle)

    @property
    def closed(self) -> bool:
        return self._handle is None

    def __enter__(self: Any) -> Any:
        return self

    def __exit__(self, *exc: object) -> None:
        self.close()

    def __del__(self) -> None:
        # A handle the host forgot to close is freed when collected. At interpreter exit
        # the module may already be torn down, so a failure here is ignored.
        try:
            self.close()
        except Exception:
            pass


class Genui:
    """A loaded shared library: libraries, merge and validation.

    `path` names the shared library; without it the `GENUI_LIB` environment variable does,
    and without that the copy build-lib.sh put next to this file."""

    def __init__(self, path: Union[str, "os.PathLike[str]", None] = None) -> None:
        self._core = _Core(path)
        v = self._core.lib.genui_abi_version()
        if v != ABI_VERSION:
            raise GenuiError(
                ErrorCode.INVALID_ARGUMENT,
                f"genui: library ABI {v}, this binding expects {ABI_VERSION}",
            )

    @property
    def path(self) -> str:
        return self._core.path

    def abi_version(self) -> int:
        return int(self._core.lib.genui_abi_version())

    def library(self, spec: Union[str, Mapping[str, Any]]) -> "Library":
        """A library from OpenUI's library spec (JSON text or a dict). Close it when done,
        or use it in a `with` block."""
        core = self._core
        spec_b = _spec_arg(spec, "spec")
        out = c_void_p()
        core.check(core.lib.genui_library_new(spec_b, byref(out)))
        return Library(core, cast(int, out.value))

    def merge(self, current: str, patch: str) -> str:
        """Edit mode: applies a patch program to the current one and returns the merged text."""
        core = self._core
        a, b = _cstr(current, "current"), _cstr(patch, "patch")
        return core.call_string(lambda out: core.lib.genui_merge(a, b, out))

    def validate(self, value: Json, rules: Mapping[str, Json]) -> ValidationResult:
        """Checks a field value against validation rules such as {"required": True}.
        A result of "unchecked" is never valid."""
        core = self._core
        v, r = _json_arg(value, "value"), _json_arg(cast(Json, dict(rules)), "rules")
        return cast(ValidationResult, core.call_json(lambda out: core.lib.genui_validate(v, r, out)))


class Library(_Handle):
    """An immutable library. Calls on one Library run one at a time (see `_Handle`); use a
    Library per thread to render in parallel."""

    _kind = "Library"

    def __init__(self, core: _Core, handle: int) -> None:
        super().__init__(core, handle, core.lib.genui_library_free)

    def prompt(self, options: Union[str, Mapping[str, Any], None] = None) -> str:
        """The system prompt for this library, byte-identical to OpenUI lang-core's
        without `fence` or `builtinActions`. `options` is JSON text or a dict (keys as in docs/API.md section 5)."""
        core = self._core
        opts = None if options is None else _spec_arg(options, "options")
        return self._with(lambda h: core.call_string(lambda out: core.lib.genui_prompt(h, opts, out)))

    def repair_prompt(self, text: str) -> Optional[str]:
        """The next user message for a model whose finished reply `text` has problems, or
        None when there is nothing to repair. Apply the answer with `Genui.merge`; when the
        message asks for the whole program, the answer replaces `text`."""
        core = self._core
        t = _cstr(text, "text")
        return (
            self._with(
                lambda h: core.call_string(lambda out: core.lib.genui_repair_prompt(h, t, out))
            )
            or None
        )

    def render(self, text: str, is_final: bool = True) -> RenderResult:
        """Renders a whole reply. `is_final` False: the reply is still streaming, so an
        unfinished last statement is not an error."""
        core = self._core
        t = _cstr(text, "text")
        final = bool(is_final)
        return cast(
            RenderResult,
            self._with(lambda h: core.call_json(lambda out: core.lib.genui_render(h, t, final, out))),
        )

    def stream(self) -> "Stream":
        """A stream for one reply. It keeps the library alive, so closing the library first
        is safe. Close the stream when done."""
        core = self._core

        def new(h: int) -> int:
            out = c_void_p()
            core.check(core.lib.genui_stream_new(h, byref(out)))
            return cast(int, out.value)

        return Stream(core, self._with(new))


def _tool_id(id: int) -> int:
    # bool is an int in Python; a tool call's id never is one.
    if not isinstance(id, int) or isinstance(id, bool) or not 0 <= id < 2**64:
        raise GenuiError(ErrorCode.INVALID_ARGUMENT, "id must be a tool call's id")
    return id


class Stream(_Handle):
    """A streamed reply and its runtime: tool calls, clicks, form fields."""

    _kind = "Stream"

    def __init__(self, core: _Core, handle: int) -> None:
        super().__init__(core, handle, core.lib.genui_stream_free)

    def push(self, chunk: Union[str, bytes, bytearray, memoryview]) -> None:
        """Appends text or raw UTF-8 bytes (a multi-byte character may be split across
        pushes). Raises GenuiError LIMIT past 512 KiB, adding nothing."""
        if isinstance(chunk, str):
            try:
                data = chunk.encode("utf-8")
            except UnicodeEncodeError as e:
                raise GenuiError(ErrorCode.INVALID_ARGUMENT, f"chunk is not valid Unicode: {e}") from None
        else:
            data = bytes(chunk)
        if not data:
            return
        buf = (c_uint8 * len(data)).from_buffer_copy(data)
        core = self._core
        self._with(lambda h: core.check(core.lib.genui_stream_push(h, buf, len(data))))

    def render(self) -> RenderResult:
        """Renders what has been pushed so far."""
        core = self._core
        return cast(
            RenderResult,
            self._with(lambda h: core.call_json(lambda out: core.lib.genui_stream_render(h, out))),
        )

    def finish(self) -> RenderResult:
        """Ends the reply and renders it final. A push after this starts a new reply."""
        core = self._core
        return cast(
            RenderResult,
            self._with(lambda h: core.call_json(lambda out: core.lib.genui_stream_finish(h, out))),
        )

    def set_state(self, name: str, value: Json) -> None:
        """User input: `name` with its `$` ("$sel"). Later defaults never overwrite it."""
        core = self._core
        n, v = _cstr(name, "name"), _json_arg(value, "value")
        self._with(lambda h: core.check(core.lib.genui_stream_set_state(h, n, v)))

    def set_env(self, env: Json) -> None:
        """The clock, time zone and random seed the built-in functions (`@Today`,
        `@FormatDate`, `@Random`, ...) need: `{"nowMs": n, "offsets": [[fromMs, minutes], ...],
        "seed": n}`, each optional. Replaces the last one; the next render uses it."""
        core = self._core
        e = _json_arg(env, "env")
        self._with(lambda h: core.check(core.lib.genui_stream_set_env(h, e)))

    def tool_calls(self) -> ToolCalls:
        """After `finish`: the queries due now, each returned once, and every query's fetch
        state. Make each call, then answer it with `tool_result` or `tool_error`."""
        core = self._core
        return cast(
            ToolCalls,
            self._with(lambda h: core.call_json(lambda out: core.lib.genui_stream_tool_calls(h, out))),
        )

    def tool_result(self, id: int, result: Json) -> Dispatch:
        """The result of tool call `id`. A query result replaces its defaults in later
        renders; a mutation's resumes the action that ran it."""
        return self._answer(id, _json_arg(result, "result"), None)

    def tool_error(self, id: int, message: str) -> Dispatch:
        """Tool call `id` failed. A message starting `tool-not-found:` reports that code. A
        failed mutation stops the action that ran it."""
        return self._answer(id, None, _cstr(message, "message"))

    def dispatch(self, pointer: Optional[str], form: Optional[str] = None, label: Optional[str] = None) -> Dispatch:
        """A click. `pointer` is the JSON pointer of an action value in the last render's
        root ("/props/children/0/props/action"), or None for a component with no action,
        which sends continue_conversation with `label`. `form` is the nearest form's name."""
        core = self._core
        p = _opt_cstr(pointer, "pointer")
        f = _opt_cstr(form, "form")
        lb = _opt_cstr(label, "label")
        return cast(
            Dispatch,
            self._with(lambda h: core.call_json(lambda out: core.lib.genui_stream_dispatch(h, p, f, lb, out))),
        )

    def invalidate(self, statement: str) -> None:
        """Fetch query `statement` again on the next `tool_calls` (a refresh timer, a retry)."""
        core = self._core
        s = _cstr(statement, "statement")
        self._with(lambda h: core.check(core.lib.genui_stream_invalidate(h, s)))

    def set_field(self, form: Optional[str], name: str, value: Json, component_type: Optional[str] = None) -> None:
        """A form field the user changed. `form` is the nearest form's name, or None for a
        page-level field. It reaches the host in each event's `formState`."""
        core = self._core
        f = _opt_cstr(form, "form")
        n = _cstr(name, "name")
        v = _json_arg(value, "value")
        t = _opt_cstr(component_type, "component_type")
        self._with(lambda h: core.check(core.lib.genui_stream_set_field(h, f, n, v, t)))

    def _answer(self, id: int, result: Optional[bytes], error: Optional[bytes]) -> Dispatch:
        core = self._core
        i = _tool_id(id)
        return cast(
            Dispatch,
            self._with(
                lambda h: core.call_json(lambda out: core.lib.genui_stream_tool_result(h, i, result, error, out))
            ),
        )
