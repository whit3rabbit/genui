package io.github.whit3rabbit.genui

// The JSON shapes genui returns (docs/API.md, docs/schema/; same as the Swift and TypeScript
// types). Decoding a shape this binding does not know throws IllegalArgumentException.

/** A non-zero return from the C library. [message] is for logs, not for users. */
public class GenuiException(
    public val code: Code,
    /** The C ABI's number, kept for a [Code.UNKNOWN] code from a newer library. */
    public val rawCode: Int,
    message: String,
) : Exception(message) {
    public enum class Code(public val value: Int) {
        /** A null pointer, text that is not UTF-8 or holds a NUL, or a value outside its set. */
        INVALID_ARGUMENT(1),
        /** A JSON argument did not parse. */
        JSON(2),
        /** The library spec was rejected. */
        LIBRARY(3),
        /** Input would pass the source size limit (512 KiB); nothing was added. */
        LIMIT(4),
        /** A bug in genui, caught at the boundary. Nothing happened. */
        PANIC(5),
        /** A code this binding does not know (a newer C library). */
        UNKNOWN(-1);

        public companion object {
            @JvmStatic
            public fun of(value: Int): Code = entries.firstOrNull { it.value == value && it != UNKNOWN } ?: UNKNOWN
        }
    }

    override fun toString(): String = "GenuiException($code): $message"
}

/** An entry of `errors` (OpenUI Lang 1.1, section 8.3). Match on [code]; [message] and [hint] are for the model. */
public data class LangError(
    val source: String,
    val code: String,
    val statementId: String?,
    val component: String?,
    val path: String?,
    val message: String,
    val hint: String?,
    /** `"warning"` for an error the page still renders through. */
    val severity: String?,
)

/** An entry of `diagnostics`: source text the parser dropped or cut without an error. */
public data class Diagnostic(
    /**
     * `statement-dropped`, `trailing-tokens`, `skipped-character`, `lost-arguments`,
     * `unsupported-syntax`, `unknown-prop` or `limit-exceeded`.
     */
    val code: String,
    /** `"error"`: the page may show a wrong value. `"warning"`: it is as written. */
    val severity: String,
    val statementId: String?,
    /** The source text concerned, at most 120 characters. */
    val text: String,
    val message: String,
    val hint: String?,
)

/** One render of a reply. */
public data class RenderResult(
    /** The summary tree to draw, or [JsonValue.Null] when nothing renders yet. */
    val root: JsonValue,
    val errors: List<LangError>,
    /** Names referenced but never defined. */
    val unresolved: List<String>,
    /** Statements the entry never reaches. */
    val orphans: List<String>,
    /** The text ended inside an unclosed string or bracket. */
    val incomplete: Boolean,
    /** State values after this render, `"$name"` to value, in genui's order. */
    val state: Map<String, JsonValue>,
    /** Text the parser dropped or cut. Check for severity `"error"` before trusting the page. */
    val diagnostics: List<Diagnostic>,
)

/**
 * The result of [Genui.validate]. Never treat [Unchecked] as valid: the pattern could mean
 * something different from JavaScript's reading of it.
 */
public sealed class ValidationResult {
    public object Valid : ValidationResult() {
        override fun toString(): String = "Valid"
    }
    public data class Invalid(val rule: String) : ValidationResult()
    public data class Unchecked(val rule: String) : ValidationResult()
}

// The runtime (genui.h "THE RUNTIME"). genui never makes a tool call or opens a URL: it says
// which calls are due and which events a click produced, and the host acts.

/** A tool call the host makes, then answers with [GenuiStream.toolResult] or [GenuiStream.toolError]. */
public data class ToolCall(
    val id: Long,
    /** `"query"` or `"mutation"`. */
    val kind: String,
    /** The `Query` or `Mutation` statement. */
    val statement: String,
    val tool: String,
    val args: JsonValue,
    /** A query's refresh interval in seconds: call [GenuiStream.invalidate] on that timer. */
    val refresh: Double?,
)

/** A host event (spec section 6.3). */
public data class HostEvent(
    /** `continue_conversation`, `open_url`, or a custom action's name. */
    val type: String,
    val humanFriendlyMessage: String,
    val params: Map<String, JsonValue>,
    /** The nearest form around the component, when there is one. */
    val formName: String?,
    val formState: Map<String, JsonValue>,
)

/** What a click or a tool answer produced. */
public data class Dispatch(
    val events: List<HostEvent>,
    /** Calls now due: a mutation the action waits on, queries whose arguments changed. */
    val calls: List<ToolCall>,
    val errors: List<LangError>,
)

public data class QueryStatus(val loading: Boolean, val refetching: Boolean, val error: String?)

public data class ToolCalls(val calls: List<ToolCall>, val queries: Map<String, QueryStatus>)

// Decoding.

private fun bad(what: String): Nothing = throw IllegalArgumentException("unexpected JSON from genui: $what")

private fun JsonValue.field(key: String): JsonValue = this[key] ?: bad("missing \"$key\"")
private fun JsonValue.str(key: String): String = field(key).string ?: bad("\"$key\" is not a string")
private fun JsonValue.optStr(key: String): String? = when (val v = this[key]) {
    null, JsonValue.Null -> null
    else -> v.string ?: bad("\"$key\" is not a string")
}
private fun JsonValue.bool(key: String): Boolean = field(key).boolean ?: bad("\"$key\" is not a boolean")
private fun JsonValue.list(key: String): List<JsonValue> = (field(key) as? JsonValue.Arr)?.items ?: bad("\"$key\" is not an array")
private fun JsonValue.map(key: String): Map<String, JsonValue> = (field(key) as? JsonValue.Obj)?.fields ?: bad("\"$key\" is not an object")
private fun JsonValue.strings(key: String): List<String> = list(key).map { it.string ?: bad("\"$key\" holds a non-string") }

internal fun langError(v: JsonValue) = LangError(
    source = v.str("source"),
    code = v.str("code"),
    statementId = v.optStr("statementId"),
    component = v.optStr("component"),
    path = v.optStr("path"),
    message = v.str("message"),
    hint = v.optStr("hint"),
    severity = v.optStr("severity"),
)

private fun diagnostic(v: JsonValue): Diagnostic = Diagnostic(
    code = v.str("code"),
    severity = v.str("severity"),
    statementId = v.optStr("statementId"),
    text = v.str("text"),
    message = v.str("message"),
    hint = v.optStr("hint"),
)

internal fun decodeRender(json: String): RenderResult {
    val v = JsonValue.parse(json)
    return RenderResult(
        root = v.field("root"),
        errors = v.list("errors").map(::langError),
        unresolved = v.strings("unresolved"),
        orphans = v.strings("orphans"),
        incomplete = v.bool("incomplete"),
        state = v.map("state"),
        diagnostics = v.list("diagnostics").map(::diagnostic),
    )
}

internal fun toolCall(v: JsonValue): ToolCall {
    val id = v.field("id").number ?: bad("\"id\" is not a number")
    // Ids count up from 1; a Double holds them exactly far past any real session.
    if (id < 0 || id != Math.rint(id) || id > 9.007199254740992E15) bad("\"id\" is not a call id")
    return ToolCall(
        id = id.toLong(),
        kind = v.str("kind"),
        statement = v.str("statement"),
        tool = v.str("tool"),
        args = v.field("args"),
        refresh = v["refresh"]?.let { if (it == JsonValue.Null) null else it.number ?: bad("\"refresh\" is not a number") },
    )
}

internal fun hostEvent(v: JsonValue) = HostEvent(
    type = v.str("type"),
    humanFriendlyMessage = v.str("humanFriendlyMessage"),
    params = v.map("params"),
    formName = v.optStr("formName"),
    formState = v.map("formState"),
)

internal fun decodeDispatch(json: String): Dispatch {
    val v = JsonValue.parse(json)
    return Dispatch(
        events = v.list("events").map(::hostEvent),
        calls = v.list("calls").map(::toolCall),
        errors = v.list("errors").map(::langError),
    )
}

internal fun decodeToolCalls(json: String): ToolCalls {
    val v = JsonValue.parse(json)
    return ToolCalls(
        calls = v.list("calls").map(::toolCall),
        queries = v.map("queries").mapValues { (_, q) ->
            QueryStatus(loading = q.bool("loading"), refetching = q.bool("refetching"), error = q.optStr("error"))
        },
    )
}

internal fun decodeValidation(json: String): ValidationResult {
    val v = JsonValue.parse(json)
    val rule = v.optStr("rule") ?: ""
    return when (v.optStr("result")) {
        "valid" -> ValidationResult.Valid
        "invalid" -> ValidationResult.Invalid(rule)
        // Anything unknown is treated as not checked, never as valid.
        else -> ValidationResult.Unchecked(rule)
    }
}
