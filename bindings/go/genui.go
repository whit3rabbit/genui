// Package genui is a Go binding over genui's C ABI (crates/genui-ffi/include/genui.h):
// OpenUI Lang 1.1 parsing, rendering to a JSON summary tree, and the I/O-free runtime for
// queries, mutations, clicks and forms.
//
// It links <repo>/target/release/libgenui_ffi.a; run build.sh first. genui never fetches,
// never calls a tool and never opens a URL: results say what is due and the host acts.
package genui

/*
#cgo CFLAGS: -I${SRCDIR}/../../crates/genui-ffi/include
#cgo LDFLAGS: ${SRCDIR}/../../target/release/libgenui_ffi.a
#cgo darwin LDFLAGS: -lc -lm
#cgo linux LDFLAGS: -lgcc_s -lutil -lrt -lpthread -lm -ldl -lc
#include <stdlib.h>
#include "genui.h"
*/
import "C"

import (
	"encoding/json"
	"fmt"
	"runtime"
	"strings"
	"sync"
	"unsafe"
)

// ExpectedABIVersion is the GENUI_ABI_VERSION of the header this package was built
// against. Compare it with ABIVersion, the linked library's, once at startup.
const ExpectedABIVersion uint32 = C.GENUI_ABI_VERSION

// ABIVersion is the version the linked C library reports.
func ABIVersion() uint32 { return uint32(C.genui_abi_version()) }

// Code is a non-zero return code of the C library.
type Code int32

const (
	// CodeInvalidArgument: a null pointer, text that is not UTF-8 or holds a NUL, a value
	// outside its set, or a closed handle.
	CodeInvalidArgument Code = 1
	// CodeJSON: a JSON argument did not parse.
	CodeJSON Code = 2
	// CodeLibrary: the library spec was rejected.
	CodeLibrary Code = 3
	// CodeLimit: input would pass the source size limit (512 KiB); nothing was added.
	CodeLimit Code = 4
	// CodePanic: a bug in genui, caught at the boundary. Nothing happened.
	CodePanic Code = 5
)

func (c Code) String() string {
	switch c {
	case CodeInvalidArgument:
		return "invalid-argument"
	case CodeJSON:
		return "json"
	case CodeLibrary:
		return "library"
	case CodeLimit:
		return "limit"
	case CodePanic:
		return "panic"
	}
	return fmt.Sprintf("code %d", int32(c))
}

// GenuiError is a non-zero return from the C library with the message genui_last_error
// held. Decoding a result into Go types fails with an encoding/json error instead.
type GenuiError struct {
	Code    Code
	Message string
}

func (e *GenuiError) Error() string { return fmt.Sprintf("genui error %s: %s", e.Code, e.Message) }

// call runs f and, on a non-zero code, reads the thread-local last error. The goroutine is
// locked to its OS thread so the read happens on the thread that made the call: between two
// cgo calls the Go scheduler may otherwise move it.
func call(f func() C.int) error {
	runtime.LockOSThread()
	defer runtime.UnlockOSThread()
	rc := f()
	if rc == C.GENUI_OK {
		return nil
	}
	n := C.genui_last_error(nil, 0)
	buf := make([]byte, int(n)+1)
	C.genui_last_error((*C.char)(unsafe.Pointer(&buf[0])), C.size_t(len(buf)))
	return &GenuiError{Code: Code(rc), Message: string(buf[:n])}
}

// takeString runs f with an out slot, copies the returned string and frees it.
func takeString(f func(out **C.char) C.int) (string, error) {
	var out *C.char
	if err := call(func() C.int { return f(&out) }); err != nil {
		return "", err
	}
	if out == nil {
		return "", &GenuiError{Code: CodePanic, Message: "genui returned no string"}
	}
	defer C.genui_string_free(out)
	return C.GoString(out), nil
}

// cstring copies s to C memory, freed by the caller with C.free. A NUL inside s would cut it
// short in C, so it is refused.
func cstring(s, name string) (*C.char, error) {
	if strings.IndexByte(s, 0) >= 0 {
		return nil, &GenuiError{Code: CodeInvalidArgument, Message: name + " must not contain a NUL character"}
	}
	return C.CString(s), nil
}

// optCString is cstring with "" passed as NULL.
func optCString(s, name string) (*C.char, error) {
	if s == "" {
		return nil, nil
	}
	return cstring(s, name)
}

// cargs collects C strings for one call so a single deferred free releases them all,
// including the ones made before a later argument was refused. NULLs are skipped.
type cargs []*C.char

func (a cargs) free() {
	for _, p := range a {
		if p != nil {
			C.free(unsafe.Pointer(p))
		}
	}
}

func decode[T any](text string, err error) (*T, error) {
	if err != nil {
		return nil, err
	}
	var v T
	if err := json.Unmarshal([]byte(text), &v); err != nil {
		return nil, err
	}
	return &v, nil
}

func closed(what string) error {
	return &GenuiError{Code: CodeInvalidArgument, Message: what + " is closed"}
}

// Merge applies an edit-mode patch program to the current one and returns the merged text.
func Merge(current, patch string) (string, error) {
	c, err := cstring(current, "current")
	if err != nil {
		return "", err
	}
	p, err := cstring(patch, "patch")
	args := cargs{c, p}
	defer args.free()
	if err != nil {
		return "", err
	}
	return takeString(func(out **C.char) C.int { return C.genui_merge(c, p, out) })
}

// Validate checks a field value against validation rules, both JSON text (`""`,
// `{"required": true}`). Never treat Unchecked as valid.
func Validate(valueJSON, rulesJSON string) (ValidationResult, error) {
	v, err := cstring(valueJSON, "valueJSON")
	if err != nil {
		return ValidationResult{}, err
	}
	r, err := cstring(rulesJSON, "rulesJSON")
	args := cargs{v, r}
	defer args.free()
	if err != nil {
		return ValidationResult{}, err
	}
	raw, err := decode[struct {
		Result string `json:"result"`
		Rule   string `json:"rule"`
	}](takeString(func(out **C.char) C.int { return C.genui_validate(v, r, out) }))
	if err != nil {
		return ValidationResult{}, err
	}
	switch raw.Result {
	case "valid":
		return ValidationResult{Kind: Valid}, nil
	case "invalid":
		return ValidationResult{Kind: Invalid, Rule: raw.Rule}, nil
	}
	// "unchecked", and anything this binding does not know, is never valid.
	return ValidationResult{Kind: Unchecked, Rule: raw.Rule}, nil
}

// Library is a component library from OpenUI's library spec. It is immutable: share it
// across goroutines. Close frees it; a finalizer does so too if Close is never called.
type Library struct {
	// RLock for calls (they may run in parallel), Lock for Close, so Close never frees the
	// handle under a running call.
	mu sync.RWMutex
	h  *C.GenuiLibrary
}

// NewLibrary parses a library spec: {root, components, schema: {$defs}, functions?, actions?}.
func NewLibrary(specJSON string) (*Library, error) {
	s, err := cstring(specJSON, "specJSON")
	if err != nil {
		return nil, err
	}
	defer C.free(unsafe.Pointer(s))
	var h *C.GenuiLibrary
	if err := call(func() C.int { return C.genui_library_new(s, &h) }); err != nil {
		return nil, err
	}
	if h == nil {
		return nil, &GenuiError{Code: CodePanic, Message: "genui returned no library"}
	}
	l := &Library{h: h}
	runtime.SetFinalizer(l, (*Library).Close)
	return l, nil
}

// Close frees the library. Streams made from it stay usable. Safe to call twice.
func (l *Library) Close() {
	l.mu.Lock()
	defer l.mu.Unlock()
	if l.h != nil {
		C.genui_library_free(l.h)
		l.h = nil
	}
	runtime.SetFinalizer(l, nil)
}

// Prompt is the system prompt, byte-identical to OpenUI lang-core's without fence or
// builtinActions. optionsJSON may be "" (none); keys: tools, toolCalls, bindings, builtinFunctions, builtinActions, editMode,
// inlineMode, preamble, examples, toolExamples, additionalRules, fence. The text is passed through
// as is: the prompt prints schemas in key order, so do not re-encode it through a map.
func (l *Library) Prompt(optionsJSON string) (string, error) {
	o, err := optCString(optionsJSON, "optionsJSON")
	if err != nil {
		return "", err
	}
	defer cargs{o}.free()
	l.mu.RLock()
	defer l.mu.RUnlock()
	if l.h == nil {
		return "", closed("library")
	}
	return takeString(func(out **C.char) C.int { return C.genui_prompt(l.h, o, out) })
}

// RepairPrompt is the next user message for a model whose finished reply has problems, or ""
// when there is nothing to repair. Apply the answer with Merge; when the message asks for the
// whole program, the answer replaces text.
func (l *Library) RepairPrompt(text string) (string, error) {
	t, err := cstring(text, "text")
	if err != nil {
		return "", err
	}
	defer C.free(unsafe.Pointer(t))
	l.mu.RLock()
	defer l.mu.RUnlock()
	if l.h == nil {
		return "", closed("library")
	}
	return takeString(func(out **C.char) C.int { return C.genui_repair_prompt(l.h, t, out) })
}

// RenderJSON renders a whole reply and returns the JSON text, with key order kept.
// isFinal false: still streaming, so an unfinished last statement is not an error.
func (l *Library) RenderJSON(text string, isFinal bool) (string, error) {
	t, err := cstring(text, "text")
	if err != nil {
		return "", err
	}
	defer C.free(unsafe.Pointer(t))
	l.mu.RLock()
	defer l.mu.RUnlock()
	if l.h == nil {
		return "", closed("library")
	}
	return takeString(func(out **C.char) C.int { return C.genui_render(l.h, t, C.bool(isFinal), out) })
}

// Render is RenderJSON decoded.
func (l *Library) Render(text string, isFinal bool) (*RenderResult, error) {
	return decode[RenderResult](l.RenderJSON(text, isFinal))
}

// NewStream starts a stream for one reply. The stream keeps the library alive on its own.
func (l *Library) NewStream() (*Stream, error) {
	l.mu.RLock()
	defer l.mu.RUnlock()
	if l.h == nil {
		return nil, closed("library")
	}
	var h *C.GenuiStream
	if err := call(func() C.int { return C.genui_stream_new(l.h, &h) }); err != nil {
		return nil, err
	}
	if h == nil {
		return nil, &GenuiError{Code: CodePanic, Message: "genui returned no stream"}
	}
	s := &Stream{h: h}
	runtime.SetFinalizer(s, (*Stream).Close)
	return s, nil
}

// Stream is one streamed reply. The C stream must be used by one thread at a time; a mutex
// serializes calls, so sharing it across goroutines is safe but gains nothing.
type Stream struct {
	mu sync.Mutex
	h  *C.GenuiStream
}

// Close frees the stream. Safe to call twice.
func (s *Stream) Close() {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.h != nil {
		C.genui_stream_free(s.h)
		s.h = nil
	}
	runtime.SetFinalizer(s, nil)
}

// with runs f under the lock on an open stream.
func (s *Stream) with(f func(h *C.GenuiStream) error) error {
	s.mu.Lock()
	defer s.mu.Unlock()
	if s.h == nil {
		return closed("stream")
	}
	return f(s.h)
}

func (s *Stream) str(f func(h *C.GenuiStream, out **C.char) C.int) (string, error) {
	var text string
	err := s.with(func(h *C.GenuiStream) error {
		var err error
		text, err = takeString(func(out **C.char) C.int { return f(h, out) })
		return err
	})
	return text, err
}

// Push appends text. A NUL in it reaches the parser (bytes are sent with a length).
func (s *Stream) Push(text string) error {
	if text == "" {
		return nil
	}
	return s.push(unsafe.Pointer(unsafe.StringData(text)), len(text))
}

// PushBytes appends raw UTF-8 bytes. A multi-byte character may be split across pushes.
func (s *Stream) PushBytes(b []byte) error {
	if len(b) == 0 {
		return nil
	}
	return s.push(unsafe.Pointer(&b[0]), len(b))
}

func (s *Stream) push(p unsafe.Pointer, n int) error {
	return s.with(func(h *C.GenuiStream) error {
		return call(func() C.int { return C.genui_stream_push(h, (*C.uint8_t)(p), C.size_t(n)) })
	})
}

// RenderJSON renders what has been pushed so far, as JSON text.
func (s *Stream) RenderJSON() (string, error) {
	return s.str(func(h *C.GenuiStream, out **C.char) C.int { return C.genui_stream_render(h, out) })
}

// Render renders what has been pushed so far.
func (s *Stream) Render() (*RenderResult, error) { return decode[RenderResult](s.RenderJSON()) }

// FinishJSON ends the reply and renders it final, as JSON text. A push after this starts a
// new reply and clears every state value, user input included.
func (s *Stream) FinishJSON() (string, error) {
	return s.str(func(h *C.GenuiStream, out **C.char) C.int { return C.genui_stream_finish(h, out) })
}

// Finish is FinishJSON decoded.
func (s *Stream) Finish() (*RenderResult, error) { return decode[RenderResult](s.FinishJSON()) }

// SetState sets user input: name with its `$` ("$sel"), valueJSON any JSON. Later defaults
// never overwrite it.
func (s *Stream) SetState(name, valueJSON string) error {
	n, err := cstring(name, "name")
	if err != nil {
		return err
	}
	v, err := cstring(valueJSON, "valueJSON")
	args := cargs{n, v}
	defer args.free()
	if err != nil {
		return err
	}
	return s.with(func(h *C.GenuiStream) error {
		return call(func() C.int { return C.genui_stream_set_state(h, n, v) })
	})
}

// SetEnv gives the built-in functions (@Today, @FormatDate, @Random, ...) the clock, time zone
// and random seed: {"nowMs": n, "offsets": [[fromMs, minutes], ...], "seed": n}, each optional.
// It replaces the last one, and the next render uses it.
func (s *Stream) SetEnv(envJSON string) error {
	e, err := cstring(envJSON, "envJSON")
	args := cargs{e}
	defer args.free()
	if err != nil {
		return err
	}
	return s.with(func(h *C.GenuiStream) error {
		return call(func() C.int { return C.genui_stream_set_env(h, e) })
	})
}

// ToolCalls returns, after Finish, the queries due now (each returned once) and every
// query's fetch state. Make each call, then answer it with ToolResult or ToolError.
func (s *Stream) ToolCalls() (*ToolCalls, error) {
	return decode[ToolCalls](s.str(func(h *C.GenuiStream, out **C.char) C.int {
		return C.genui_stream_tool_calls(h, out)
	}))
}

// ToolResult answers tool call id with a result as JSON text. A query result replaces its
// defaults in later renders; a mutation's resumes the action that ran it.
func (s *Stream) ToolResult(id uint64, resultJSON string) (*Dispatch, error) {
	r, err := cstring(resultJSON, "resultJSON")
	if err != nil {
		return nil, err
	}
	defer C.free(unsafe.Pointer(r))
	return decode[Dispatch](s.str(func(h *C.GenuiStream, out **C.char) C.int {
		return C.genui_stream_tool_result(h, C.uint64_t(id), r, nil, out)
	}))
}

// ToolError reports that tool call id failed. A message starting "tool-not-found:" reports
// that code. A failed mutation stops the action that ran it.
func (s *Stream) ToolError(id uint64, message string) (*Dispatch, error) {
	m, err := cstring(message, "message")
	if err != nil {
		return nil, err
	}
	defer C.free(unsafe.Pointer(m))
	return decode[Dispatch](s.str(func(h *C.GenuiStream, out **C.char) C.int {
		return C.genui_stream_tool_result(h, C.uint64_t(id), nil, m, out)
	}))
}

// Dispatch handles a click. pointer is the JSON pointer of an action value in the last
// render's root ("/props/children/0/props/action"); take it from a render made after the
// last SetState. form is the nearest form's name, "" for none.
func (s *Stream) Dispatch(pointer, form string) (*Dispatch, error) {
	p, err := cstring(pointer, "pointer")
	if err != nil {
		return nil, err
	}
	f, err := optCString(form, "form")
	args := cargs{p, f}
	defer args.free()
	if err != nil {
		return nil, err
	}
	return decode[Dispatch](s.str(func(h *C.GenuiStream, out **C.char) C.int {
		return C.genui_stream_dispatch(h, p, f, nil, out)
	}))
}

// DispatchLabel handles a click on a component with no action: it sends
// continue_conversation with label. form is the nearest form's name, "" for none.
func (s *Stream) DispatchLabel(label, form string) (*Dispatch, error) {
	l, err := cstring(label, "label")
	if err != nil {
		return nil, err
	}
	f, err := optCString(form, "form")
	args := cargs{l, f}
	defer args.free()
	if err != nil {
		return nil, err
	}
	return decode[Dispatch](s.str(func(h *C.GenuiStream, out **C.char) C.int {
		return C.genui_stream_dispatch(h, nil, f, l, out)
	}))
}

// Invalidate fetches query statement again on the next ToolCalls (a refresh timer, a retry).
func (s *Stream) Invalidate(statement string) error {
	st, err := cstring(statement, "statement")
	if err != nil {
		return err
	}
	defer C.free(unsafe.Pointer(st))
	return s.with(func(h *C.GenuiStream) error {
		return call(func() C.int { return C.genui_stream_invalidate(h, st) })
	})
}

// SetField records a form field the user changed. form is the nearest form's name, "" for a
// page-level field; valueJSON any JSON; componentType the host's field kind ("input") or "".
// It reaches the host in each event's FormState.
func (s *Stream) SetField(form, name, valueJSON, componentType string) error {
	var args cargs
	defer func() { args.free() }()
	conv := func(v, label string, opt bool) (*C.char, error) {
		var p *C.char
		var err error
		if opt {
			p, err = optCString(v, label)
		} else {
			p, err = cstring(v, label)
		}
		args = append(args, p)
		return p, err
	}
	f, err := conv(form, "form", true)
	if err != nil {
		return err
	}
	n, err := conv(name, "name", false)
	if err != nil {
		return err
	}
	v, err := conv(valueJSON, "valueJSON", false)
	if err != nil {
		return err
	}
	c, err := conv(componentType, "componentType", true)
	if err != nil {
		return err
	}
	return s.with(func(h *C.GenuiStream) error {
		return call(func() C.int { return C.genui_stream_set_field(h, f, n, v, c) })
	})
}
