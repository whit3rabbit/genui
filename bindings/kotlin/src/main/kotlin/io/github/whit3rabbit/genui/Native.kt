package io.github.whit3rabbit.genui

/**
 * The JNI entry points in `crates/genui-jni` (libgenui_jni). One per `genui_*` function.
 *
 * Strings cross as UTF-8 `ByteArray`s without a terminator (the shim adds the NUL); a null
 * array is a C `NULL`. Results land in `out[0]`. Each call returns the C ABI's code, and
 * after a non-zero code [lastError] on the same thread holds the message.
 */
internal object Native {
    init {
        // Android: from the APK's jniLibs. JVM: from java.library.path.
        System.loadLibrary("genui_jni")
    }

    @JvmStatic external fun abiVersion(): Int
    @JvmStatic external fun lastError(): ByteArray?

    @JvmStatic external fun libraryNew(spec: ByteArray, out: LongArray): Int
    @JvmStatic external fun libraryFree(lib: Long)
    @JvmStatic external fun prompt(lib: Long, options: ByteArray?, out: Array<ByteArray?>): Int
    @JvmStatic external fun render(lib: Long, text: ByteArray, isFinal: Boolean, out: Array<ByteArray?>): Int

    @JvmStatic external fun repairPrompt(lib: Long, text: ByteArray, out: Array<ByteArray?>): Int

    @JvmStatic external fun streamNew(lib: Long, out: LongArray): Int
    @JvmStatic external fun streamFree(stream: Long)
    @JvmStatic external fun streamPush(stream: Long, chunk: ByteArray): Int
    @JvmStatic external fun streamRender(stream: Long, out: Array<ByteArray?>): Int
    @JvmStatic external fun streamFinish(stream: Long, out: Array<ByteArray?>): Int
    @JvmStatic external fun streamSetState(stream: Long, name: ByteArray, value: ByteArray): Int
    @JvmStatic external fun streamSetEnv(stream: Long, env: ByteArray): Int
    @JvmStatic external fun streamToolCalls(stream: Long, out: Array<ByteArray?>): Int
    @JvmStatic external fun streamToolResult(
        stream: Long, id: Long, result: ByteArray?, error: ByteArray?, out: Array<ByteArray?>,
    ): Int
    @JvmStatic external fun streamDispatch(
        stream: Long, pointer: ByteArray?, form: ByteArray?, label: ByteArray?, out: Array<ByteArray?>,
    ): Int
    @JvmStatic external fun streamInvalidate(stream: Long, statement: ByteArray): Int
    @JvmStatic external fun streamSetField(
        stream: Long, form: ByteArray?, name: ByteArray, value: ByteArray, componentType: ByteArray?,
    ): Int

    @JvmStatic external fun merge(current: ByteArray, patch: ByteArray, out: Array<ByteArray?>): Int
    @JvmStatic external fun validate(value: ByteArray, rules: ByteArray, out: Array<ByteArray?>): Int
}

/** `crates/genui-jni`'s code for a result too long for a Java array. Not a C ABI code. */
private const val ERR_OUTPUT_TOO_LARGE = -2

/** Throws the last error when [rc] is not 0. Call it on the thread that made the call. */
internal fun checkRc(rc: Int) {
    if (rc == 0) return
    if (rc == ERR_OUTPUT_TOO_LARGE) {
        throw GenuiException(GenuiException.Code.LIMIT, rc, "the result does not fit in a Java array")
    }
    val message = Native.lastError()?.decodeToString() ?: ""
    throw GenuiException(GenuiException.Code.of(rc), rc, message)
}

/**
 * [s] as UTF-8 for a C string argument. A NUL would cut it short in C, and an unpaired
 * surrogate has no UTF-8 form, so both are refused rather than truncated or replaced.
 */
internal fun cString(s: String, name: String): ByteArray {
    if (s.indexOf('\u0000') >= 0) {
        throw GenuiException(GenuiException.Code.INVALID_ARGUMENT, 1, "$name must not contain a NUL character")
    }
    return utf8(s, name)
}

internal fun cStringOrNull(s: String?, name: String): ByteArray? = s?.let { cString(it, name) }

internal fun utf8(s: String, name: String): ByteArray =
    try {
        s.encodeToByteArray(throwOnInvalidSequence = true)
    } catch (e: CharacterCodingException) {
        throw GenuiException(GenuiException.Code.INVALID_ARGUMENT, 1, "$name is not valid UTF-16 (unpaired surrogate)")
    }

/** Runs [call] with an out slot, checks its code and returns the string it wrote. */
internal inline fun takeString(call: (Array<ByteArray?>) -> Int): String {
    val out = arrayOfNulls<ByteArray>(1)
    checkRc(call(out))
    val bytes = out[0] ?: throw GenuiException(GenuiException.Code.PANIC, 5, "genui returned no string")
    return bytes.decodeToString()
}

/** Runs [call] with a handle slot, checks its code and returns the handle. */
internal inline fun takeHandle(what: String, call: (LongArray) -> Int): Long {
    val out = LongArray(1)
    checkRc(call(out))
    if (out[0] == 0L) throw GenuiException(GenuiException.Code.PANIC, 5, "genui returned no $what")
    return out[0]
}
