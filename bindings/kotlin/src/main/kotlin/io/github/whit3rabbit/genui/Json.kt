package io.github.whit3rabbit.genui

/**
 * Any JSON value. Objects keep their key order (a [LinkedHashMap]), so props and state come
 * back in the order genui wrote them. Numbers are `Double`, as in JSON itself: an integer
 * above 2^53 loses precision.
 *
 * The binding reads JSON with its own small reader to avoid a dependency (`org.json` exists
 * on Android only, kotlinx.serialization needs a compiler plugin). Use [parse] for JSON
 * from anywhere else; [toJson] writes compact JSON back (to pass a value to [GenuiStream.setState], say).
 */
public sealed class JsonValue {
    public object Null : JsonValue()
    public data class Bool(val value: Boolean) : JsonValue()
    public data class Num(val value: Double) : JsonValue()
    public data class Str(val value: String) : JsonValue()
    public data class Arr(val items: List<JsonValue>) : JsonValue()
    public data class Obj(val fields: Map<String, JsonValue>) : JsonValue()

    /** An object's field, or null for a missing key or a value that is not an object. */
    public operator fun get(key: String): JsonValue? = (this as? Obj)?.fields?.get(key)

    /** An array's item, or null out of range or for a value that is not an array. */
    public operator fun get(index: Int): JsonValue? = (this as? Arr)?.items?.getOrNull(index)

    public val string: String? get() = (this as? Str)?.value
    public val number: Double? get() = (this as? Num)?.value
    public val boolean: Boolean? get() = (this as? Bool)?.value

    // The summary format has no type tag, so these go by shape: a plain data object with
    // exactly these keys would match too. Use them where the library's schema expects a
    // component, an action or a binding.

    /** A component node: `{"type": ..., "props": {...}}`. */
    public val component: Component?
        get() {
            val type = this["type"]?.string ?: return null
            val props = this["props"] as? Obj ?: return null
            return Component(type, props.fields)
        }

    /** An action prop: `{"actions": [{"action", "args"}]}`. genui never runs these. */
    public val actionSteps: List<ActionStep>?
        get() {
            val steps = this["actions"] as? Arr ?: return null
            return steps.items.mapNotNull { step ->
                val name = step["action"]?.string ?: return@mapNotNull null
                ActionStep(name, (step["args"] as? Arr)?.items ?: emptyList())
            }
        }

    /** A prop bound to state: `{"$binding": "$name"}`. */
    public val binding: String? get() = this["\$binding"]?.string

    /** Compact JSON text. */
    public fun toJson(): String = StringBuilder().also { write(it) }.toString()

    private fun write(out: StringBuilder) {
        when (this) {
            Null -> out.append("null")
            is Bool -> out.append(value)
            is Num -> if (value.isFinite() && value == Math.rint(value) && Math.abs(value) < 1e15) {
                out.append(value.toLong())
            } else {
                out.append(value)
            }
            is Str -> quote(value, out)
            is Arr -> {
                out.append('[')
                items.forEachIndexed { i, v -> if (i > 0) out.append(','); v.write(out) }
                out.append(']')
            }
            is Obj -> {
                out.append('{')
                var first = true
                for ((k, v) in fields) {
                    if (!first) out.append(',')
                    first = false
                    quote(k, out)
                    out.append(':')
                    v.write(out)
                }
                out.append('}')
            }
        }
    }

    public companion object {
        /** Nesting deeper than this is refused instead of overflowing the stack. */
        public const val MAX_DEPTH: Int = 512

        /** Parses JSON text. Throws [IllegalArgumentException] for anything that is not JSON. */
        @JvmStatic
        public fun parse(text: String): JsonValue = Reader(text).document()

        private fun quote(s: String, out: StringBuilder) {
            out.append('"')
            for (c in s) {
                when (c) {
                    '"' -> out.append("\\\"")
                    '\\' -> out.append("\\\\")
                    '\n' -> out.append("\\n")
                    '\r' -> out.append("\\r")
                    '\t' -> out.append("\\t")
                    '\b' -> out.append("\\b")
                    '\u000C' -> out.append("\\f")
                    else -> if (c < ' ') {
                        out.append("\\u").append(c.code.toString(16).padStart(4, '0'))
                    } else {
                        out.append(c)
                    }
                }
            }
            out.append('"')
        }
    }
}

/** A component node of the summary tree. */
public data class Component(val type: String, val props: Map<String, JsonValue>)

/**
 * One step of an action. Names drop the `@`: ToAssistant, OpenUrl, Set, Reset, Run, or a
 * custom action's name. The host decides what a step does.
 */
public data class ActionStep(val action: String, val args: List<JsonValue>)

/** A strict RFC 8259 reader. */
private class Reader(private val s: String) {
    private var i = 0

    fun document(): JsonValue {
        val v = value(0)
        space()
        if (i != s.length) fail("trailing text")
        return v
    }

    private fun fail(what: String): Nothing = throw IllegalArgumentException("invalid JSON at $i: $what")

    private fun space() {
        while (i < s.length && (s[i] == ' ' || s[i] == '\n' || s[i] == '\r' || s[i] == '\t')) i++
    }

    private fun value(depth: Int): JsonValue {
        if (depth > JsonValue.MAX_DEPTH) fail("nested deeper than ${JsonValue.MAX_DEPTH}")
        space()
        if (i >= s.length) fail("unexpected end")
        return when (s[i]) {
            '{' -> obj(depth)
            '[' -> arr(depth)
            '"' -> JsonValue.Str(str())
            't' -> word("true", JsonValue.Bool(true))
            'f' -> word("false", JsonValue.Bool(false))
            'n' -> word("null", JsonValue.Null)
            else -> num()
        }
    }

    private fun word(w: String, v: JsonValue): JsonValue {
        if (!s.startsWith(w, i)) fail("unexpected character")
        i += w.length
        return v
    }

    private fun obj(depth: Int): JsonValue {
        i++
        val fields = LinkedHashMap<String, JsonValue>()
        space()
        if (i < s.length && s[i] == '}') { i++; return JsonValue.Obj(fields) }
        while (true) {
            space()
            if (i >= s.length || s[i] != '"') fail("expected a key")
            val k = str()
            space()
            if (i >= s.length || s[i] != ':') fail("expected ':'")
            i++
            fields[k] = value(depth + 1)
            space()
            if (i >= s.length) fail("unexpected end")
            when (s[i++]) {
                ',' -> continue
                '}' -> return JsonValue.Obj(fields)
                else -> { i--; fail("expected ',' or '}'") }
            }
        }
    }

    private fun arr(depth: Int): JsonValue {
        i++
        val items = ArrayList<JsonValue>()
        space()
        if (i < s.length && s[i] == ']') { i++; return JsonValue.Arr(items) }
        while (true) {
            items.add(value(depth + 1))
            space()
            if (i >= s.length) fail("unexpected end")
            when (s[i++]) {
                ',' -> continue
                ']' -> return JsonValue.Arr(items)
                else -> { i--; fail("expected ',' or ']'") }
            }
        }
    }

    private fun str(): String {
        i++
        val b = StringBuilder()
        while (true) {
            if (i >= s.length) fail("unterminated string")
            val c = s[i++]
            when {
                c == '"' -> return b.toString()
                c == '\\' -> {
                    if (i >= s.length) fail("unterminated escape")
                    when (val e = s[i++]) {
                        '"' -> b.append('"')
                        '\\' -> b.append('\\')
                        '/' -> b.append('/')
                        'b' -> b.append('\b')
                        'f' -> b.append('\u000C')
                        'n' -> b.append('\n')
                        'r' -> b.append('\r')
                        't' -> b.append('\t')
                        'u' -> {
                            if (i + 4 > s.length) fail("short \\u escape")
                            val code = s.substring(i, i + 4).toIntOrNull(16) ?: fail("bad \\u escape")
                            if (s.substring(i, i + 4).any { it == '+' || it == '-' }) fail("bad \\u escape")
                            b.append(code.toChar())
                            i += 4
                        }
                        else -> fail("bad escape '\\$e'")
                    }
                }
                c < ' ' -> fail("control character in string")
                else -> b.append(c)
            }
        }
    }

    private fun num(): JsonValue {
        val start = i
        if (i < s.length && s[i] == '-') i++
        if (i >= s.length) fail("unexpected end")
        if (s[i] == '0') i++ else if (s[i] in '1'..'9') digits() else fail("unexpected character")
        if (i < s.length && s[i] == '.') { i++; if (!digits()) fail("expected a digit") }
        if (i < s.length && (s[i] == 'e' || s[i] == 'E')) {
            i++
            if (i < s.length && (s[i] == '+' || s[i] == '-')) i++
            if (!digits()) fail("expected a digit")
        }
        return JsonValue.Num(s.substring(start, i).toDouble())
    }

    private fun digits(): Boolean {
        val start = i
        while (i < s.length && s[i] in '0'..'9') i++
        return i > start
    }
}
