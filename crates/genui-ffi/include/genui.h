/*
 * genui.h -- C ABI over genui-lang (OpenUI Lang 1.1), for native hosts such as Swift.
 *
 * Hand-written. tests/abi.rs checks that every exported function is declared here and
 * that GENUI_ABI_VERSION matches the library; tests/c/smoke.c compiles against it.
 *
 * THE CONTRACT
 *
 * 1. ERRORS. Every fallible call returns GENUI_OK (0) or a non-zero code. After a
 *    non-zero return, genui_last_error() on the SAME THREAD holds a message. Read it
 *    before the next call on that thread.
 *
 * 2. OWNERSHIP. A `const char *` argument is borrowed for the call and never kept. A
 *    `char **` result is a new allocation: free it with genui_string_free(). Handles are
 *    freed with their own free function. Nothing returns a pointer into library state.
 *
 * 3. JSON. Library specs, options, values and results are JSON strings, keys camelCase.
 *    A render result is:
 *      {"root": <summary tree or null>, "errors": [...], "unresolved": [...],
 *       "orphans": [...], "incomplete": bool, "diagnostics": [...],
 *       "state": {"$name": value, ...}}
 *    Actions inside the tree are data. This library never fetches, never calls a tool
 *    and never opens a URL: the runtime calls below say which tool calls are due and
 *    which events a click produced, and the host carries them out.
 *
 * 4. THREADS. A library handle is immutable and may be shared by any threads. A stream
 *    is used by one thread at a time. Freeing a library while its streams are open is
 *    safe. Nothing here starts a thread or does I/O.
 *
 * Model output is untrusted. Every input is bounded (source size, statements, nesting,
 * evaluation steps); a limit gives an error or a runtime-error entry, never a hang.
 */

#ifndef GENUI_H
#define GENUI_H

#include <stdbool.h>
#include <stddef.h>
#include <stdint.h>

/* Compare with genui_abi_version() once at startup. Bumped when a meaning or a JSON
 * shape changes; a new function alone does not bump it. */
#define GENUI_ABI_VERSION 2

#define GENUI_OK 0
/* A null pointer, text that is not UTF-8, or a value outside its allowed set. */
#define GENUI_ERR_INVALID_ARGUMENT 1
/* A JSON argument did not parse, or genui_prompt refused the spec or the options. */
#define GENUI_ERR_JSON 2
/* The library spec was rejected. */
#define GENUI_ERR_LIBRARY 3
/* genui_stream_push or genui_merge input would pass the source size limit (512 KiB); nothing
 * was added. genui_render does not return this: oversized text gives a render whose errors
 * hold one "limit-exceeded" entry. */
#define GENUI_ERR_LIMIT 4
/* A panic was caught: a bug in this library. Nothing happened. */
#define GENUI_ERR_PANIC 5

#ifdef __cplusplus
extern "C" {
#endif

typedef struct GenuiLibrary GenuiLibrary;
typedef struct GenuiStream GenuiStream;

uint32_t genui_abi_version(void);

/* Copies this thread's last error into buf (NUL-terminated, cut to cap - 1 bytes) and
 * returns its full length in bytes. buf may be NULL to ask for the length only. */
size_t genui_last_error(char *buf, size_t cap);

/* Frees a string this library returned. NULL is ignored. */
void genui_string_free(char *s);

/* A library from its spec JSON: OpenUI's library format, {root, components (with
 * signatures), schema: {$defs}, functions?, actions?}. Free with genui_library_free. */
int genui_library_new(const char *spec_json, GenuiLibrary **out);
void genui_library_free(GenuiLibrary *lib);

/* The system prompt for the library. options_json may be NULL; keys: tools, toolCalls,
 * bindings, builtinFunctions, builtinActions, editMode, inlineMode, preamble, examples,
 * toolExamples, additionalRules, fence. Without builtinActions and fence, the output
 * matches OpenUI lang-core's generateSystemPrompt. */
int genui_prompt(const GenuiLibrary *lib, const char *options_json, char **out);

/* Parses and renders a whole reply at once. is_final is false while it is still
 * streaming (an unfinished last statement is then not an error).
 *
 * The result's `diagnostics` list source text the parser dropped or cut without an error:
 * `(1 + 2)^3` renders 3. An entry with severity "error" means the page may show a wrong
 * value: do not trust it, or repair it. */
int genui_render(const GenuiLibrary *lib, const char *text, bool is_final, char **out);

/* The next user message for a model whose finished reply has problems (errors, diagnostics,
 * undefined names), or "" when there is none. Apply the model's answer with genui_merge;
 * when nothing in text could be used the message asks for the whole program, and the answer
 * replaces it. Ask once or twice, not in a loop: a small model may never get it right. */
int genui_repair_prompt(const GenuiLibrary *lib, const char *text, char **out);

/* A streamed reply. Push bytes as they arrive (a UTF-8 sequence may be split across
 * pushes), render whenever the UI wants a frame, finish when the reply ends. Each render
 * re-parses the whole reply, so the finished result equals a one-shot render. A push
 * after finish starts a new reply. */
int genui_stream_new(const GenuiLibrary *lib, GenuiStream **out);
void genui_stream_free(GenuiStream *stream);
int genui_stream_push(GenuiStream *stream, const uint8_t *bytes, size_t len);
int genui_stream_render(GenuiStream *stream, char **out);
int genui_stream_finish(GenuiStream *stream, char **out);

/* User input: name is a state name with its `$` ("$sel"), value_json any JSON. The next
 * render uses it, and the program's defaults never overwrite it. */
int genui_stream_set_state(GenuiStream *stream, const char *name, const char *value_json);

/* THE BUILT-IN FUNCTIONS. genui implements the 59 functions of OpenUI's Intelligent UI library
 * (@Append, @GroupBy, @Format, @FormatDate, ...) for any library spec that declares them under
 * schema.functions. A declared function it does not know is an error when called.
 *
 * genui has no clock, time zone or randomness, so the host passes them, as
 * {"nowMs": n, "offsets": [[fromMs, minutes], ...], "seed": n}, each key optional:
 *   nowMs    the current time in milliseconds since 1970 UTC, for @Now and @Today
 *   offsets  the user's zone: each offset, in minutes east of UTC, holds from fromMs until the
 *            next one, and the first also before it; oldest first, at most 1000
 *   seed     for @Random, @Pick and @Shuffle: values stay the same until an action runs
 * A function that needs a missing one gives null and a runtime-error, as do all of them in
 * genui_render, which has no environment. Each call replaces the whole environment. */
int genui_stream_set_env(GenuiStream *stream, const char *env_json);

/* THE RUNTIME (sections 5.3 and 6). No I/O here either: the host makes every tool call.
 *
 * A ToolCall is {"id": n, "kind": "query"|"mutation", "statement": "...", "tool": "...",
 * "args": {...}, "refresh"?: seconds}. A Dispatch is {"events": [...], "calls": [ToolCall],
 * "errors": [...]}; events have the shape {type, humanFriendlyMessage, params, formName?,
 * formState}.
 *
 * genui_stream_tool_calls: after finish, the queries due now, as {"calls": [...],
 * "queries": {name: {"loading", "refetching", "error"}}}. A call is returned once.
 *
 * genui_stream_tool_result: the answer to call `id`: result_json on success, or error (a
 * message; "tool-not-found: ..." reports that code). Exactly one is non-NULL. A query result
 * replaces its defaults in later renders; a stale one is dropped. A mutation's answer resumes
 * or stops the action that ran it. Writes a Dispatch.
 *
 * genui_stream_dispatch: a click. pointer is the JSON pointer of an action value in the
 * last render's root ("/props/children/0/props/action"), or NULL for a component with no
 * action (continue_conversation with label). form is the nearest form's name or NULL.
 * Steps run in order; @Run of a mutation suspends the rest until its tool_result. Writes a
 * Dispatch. GENUI_ERR_INVALID_ARGUMENT when the pointer names no action.
 *
 * genui_stream_invalidate: fetch a query again on the next tool_calls (refresh, retry).
 *
 * genui_stream_set_field: a form field the user changed. form NULL for a page-level field;
 * component_type NULL or the host's field kind ("input"). */
int genui_stream_tool_calls(GenuiStream *stream, char **out);
int genui_stream_tool_result(GenuiStream *stream, uint64_t id, const char *result_json,
                             const char *error, char **out);
int genui_stream_dispatch(GenuiStream *stream, const char *pointer, const char *form,
                          const char *label, char **out);
int genui_stream_invalidate(GenuiStream *stream, const char *statement);
int genui_stream_set_field(GenuiStream *stream, const char *form, const char *name,
                           const char *value_json, const char *component_type);

/* Edit mode: applies a patch program to the current one and returns the merged text
 * (same name replaces, new name appends, `name = null` deletes, unreachable statements
 * are dropped). */
int genui_merge(const char *current, const char *patch, char **out);

/* Checks a field value against validation rules ({"required": true, "pattern": "..."}).
 * Returns {"result":"valid"}, {"result":"invalid","rule":"..."}, or
 * {"result":"unchecked","rule":"pattern"} for a pattern whose meaning could differ from
 * JavaScript's. Never treat "unchecked" as valid. */
int genui_validate(const char *value_json, const char *rules_json, char **out);

#ifdef __cplusplus
}
#endif

#endif /* GENUI_H */
