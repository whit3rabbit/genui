// Kotlin binding over genui's C ABI, through the JNI shim in crates/genui-jni. Every call is
// synchronous and reads the C library's thread-local error on the thread that made the call,
// so a coroutine cannot move between the two: keep calls out of `suspend` boundaries, as
// these methods do.

package io.github.whit3rabbit.genui

import java.util.concurrent.locks.ReentrantReadWriteLock
import kotlin.concurrent.read
import kotlin.concurrent.write

/** Calls that need no library. */
public object Genui {
    /** The ABI this binding was written for (`GENUI_ABI_VERSION`). */
    public const val EXPECTED_ABI_VERSION: Int = 2

    /** What the loaded native library reports. Compare with [EXPECTED_ABI_VERSION] once at startup. */
    @JvmStatic
    public val abiVersion: Int get() = Native.abiVersion()

    /** Edit mode: applies a patch program to the current one and returns the merged text. */
    @JvmStatic
    public fun merge(current: String, patch: String): String {
        val c = cString(current, "current")
        val p = cString(patch, "patch")
        return takeString { Native.merge(c, p, it) }
    }

    /**
     * Checks a field value against validation rules, both as JSON text (`"\"\""`,
     * `"{\"required\": true}"`). [ValidationResult.Unchecked] is never valid.
     */
    @JvmStatic
    public fun validate(valueJson: String, rulesJson: String): ValidationResult {
        val v = cString(valueJson, "valueJson")
        val r = cString(rulesJson, "rulesJson")
        return decodeValidation(takeString { Native.validate(v, r, it) })
    }
}

/**
 * A component library from OpenUI's library spec. Immutable: share it across threads.
 *
 * Close it when done (`use { }`). Closing while another thread is inside a call waits for
 * that call; any call after [close] throws [IllegalStateException]. Streams made from it
 * keep working after it is closed.
 */
public class GenuiLibrary(specJson: String) : AutoCloseable {
    private val lock = ReentrantReadWriteLock()
    private var handle: Long

    init {
        val spec = cString(specJson, "specJson")
        handle = takeHandle("library") { Native.libraryNew(spec, it) }
    }

    private inline fun <T> withHandle(body: (Long) -> T): T = lock.read {
        check(handle != 0L) { "GenuiLibrary is closed" }
        body(handle)
    }

    override fun close() {
        lock.write {
            if (handle != 0L) {
                Native.libraryFree(handle)
                handle = 0L
            }
        }
    }

    /**
     * The system prompt, byte-identical to OpenUI lang-core's without fence or builtinActions.
     * [optionsJson] keys: tools, toolCalls, bindings, builtinFunctions, builtinActions, editMode, inlineMode, preamble,
     * examples, toolExamples, additionalRules, fence. Pass the JSON text you have: re-encoding it
     * through a map can reorder keys, and the prompt prints schemas in key order.
     */
    @JvmOverloads
    public fun prompt(optionsJson: String? = null): String {
        val o = cStringOrNull(optionsJson, "optionsJson")
        return withHandle { h -> takeString { Native.prompt(h, o, it) } }
    }

    /**
     * The next user message for a model whose finished reply [text] has problems, or null when
     * there is nothing to repair. Apply the answer with [Genui.merge]; when the message asks
     * for the whole program, the answer replaces [text].
     */
    public fun repairPrompt(text: String): String? {
        val t = cString(text, "text")
        return withHandle { h -> takeString { Native.repairPrompt(h, t, it) } }.ifEmpty { null }
    }

    /** Renders a whole reply. [isFinal] false: still streaming, so an unfinished last statement is not an error. */
    @JvmOverloads
    public fun render(text: String, isFinal: Boolean = true): RenderResult = decodeRender(renderJson(text, isFinal))

    /** As [render], as the JSON text the C library returns. */
    @JvmOverloads
    public fun renderJson(text: String, isFinal: Boolean = true): String {
        val t = cString(text, "text")
        return withHandle { h -> takeString { Native.render(h, t, isFinal, it) } }
    }

    /** A stream for one reply. It keeps the library alive on its own. */
    public fun makeStream(): GenuiStream = withHandle { h -> GenuiStream(takeHandle("stream") { Native.streamNew(h, it) }) }
}

/**
 * One streamed reply. Use it from one thread at a time (every method is `synchronized`, so
 * misuse waits instead of corrupting memory). Close it when the reply is done.
 */
public class GenuiStream internal constructor(private var handle: Long) : AutoCloseable {
    private inline fun <T> withHandle(body: (Long) -> T): T = synchronized(this) {
        check(handle != 0L) { "GenuiStream is closed" }
        body(handle)
    }

    override fun close() {
        synchronized(this) {
            if (handle != 0L) {
                Native.streamFree(handle)
                handle = 0L
            }
        }
    }

    /** Appends text. A NUL is passed through to the parser (bytes with a length, not a C string). */
    public fun push(text: String): Unit = push(utf8(text, "text"))

    /** Appends raw UTF-8 bytes. A multi-byte character may be split across pushes. */
    public fun push(bytes: ByteArray) {
        if (bytes.isEmpty()) return
        withHandle { h -> checkRc(Native.streamPush(h, bytes)) }
    }

    /** Renders what has been pushed so far. */
    public fun render(): RenderResult = decodeRender(withHandle { h -> takeString { Native.streamRender(h, it) } })

    /** Ends the reply and renders it final. A push after this starts a new reply. */
    public fun finish(): RenderResult = decodeRender(withHandle { h -> takeString { Native.streamFinish(h, it) } })

    /** User input: [name] with its `$` (`"$sel"`), [valueJson] any JSON. Later defaults never overwrite it. */
    public fun setState(name: String, valueJson: String) {
        val n = cString(name, "name")
        val v = cString(valueJson, "valueJson")
        withHandle { h -> checkRc(Native.streamSetState(h, n, v)) }
    }

    /**
     * The clock, time zone and random seed the built-in functions (`@Today`, `@FormatDate`,
     * `@Random`, ...) need: `{"nowMs": n, "offsets": [[fromMs, minutes], ...], "seed": n}`, each
     * optional. Replaces the last one; the next render uses it.
     */
    public fun setEnv(envJson: String) {
        val e = cString(envJson, "envJson")
        withHandle { h -> checkRc(Native.streamSetEnv(h, e)) }
    }

    /**
     * After [finish]: the queries due now, each returned once, and every query's fetch state.
     * Make each call, then answer it with [toolResult] or [toolError].
     */
    public fun toolCalls(): ToolCalls = decodeToolCalls(withHandle { h -> takeString { Native.streamToolCalls(h, it) } })

    /**
     * The result of tool call [id], as JSON text. A query result replaces its defaults in later
     * renders; a mutation's resumes the action that ran it.
     */
    public fun toolResult(id: Long, resultJson: String): Dispatch {
        val r = cString(resultJson, "resultJson")
        return decodeDispatch(withHandle { h -> takeString { Native.streamToolResult(h, id, r, null, it) } })
    }

    /** Tool call [id] failed. A message starting `tool-not-found:` reports that code. A failed mutation stops its action. */
    public fun toolError(id: Long, message: String): Dispatch {
        val m = cString(message, "message")
        return decodeDispatch(withHandle { h -> takeString { Native.streamToolResult(h, id, null, m, it) } })
    }

    /**
     * A click. [pointer] is the JSON pointer of an action value in the last render's `root`
     * (`/props/children/0/props/action`), or null for a component with no action, which sends
     * `continue_conversation` with [label]. [form] is the nearest form's name.
     */
    @JvmOverloads
    public fun dispatch(pointer: String?, form: String? = null, label: String? = null): Dispatch {
        val p = cStringOrNull(pointer, "pointer")
        val f = cStringOrNull(form, "form")
        val l = cStringOrNull(label, "label")
        return decodeDispatch(withHandle { h -> takeString { Native.streamDispatch(h, p, f, l, it) } })
    }

    /** Fetch query [statement] again on the next [toolCalls] (a refresh timer, a retry). */
    public fun invalidate(statement: String) {
        val s = cString(statement, "statement")
        withHandle { h -> checkRc(Native.streamInvalidate(h, s)) }
    }

    /**
     * A form field the user changed: [form] the nearest form's name, null for a page-level
     * field; [valueJson] any JSON. It reaches the host in each event's `formState`.
     */
    @JvmOverloads
    public fun setField(form: String?, name: String, valueJson: String, componentType: String? = null) {
        val f = cStringOrNull(form, "form")
        val n = cString(name, "name")
        val v = cString(valueJson, "valueJson")
        val c = cStringOrNull(componentType, "componentType")
        withHandle { h -> checkRc(Native.streamSetField(h, f, n, v, c)) }
    }
}
