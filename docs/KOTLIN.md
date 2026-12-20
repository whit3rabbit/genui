# genui for Kotlin (Android and the JVM)

The Kotlin library in [`bindings/kotlin`](../bindings/kotlin) wraps genui's C ABI ([`genui.h`](../crates/genui-ffi/include/genui.h)) through JNI. It is one jar for Android and for any JVM 11 or later, plus a native library per platform.

Related: [API reference](https://whit3rabbit.github.io/genui/api.html) for the JSON shapes and error codes, [Swift](https://whit3rabbit.github.io/genui/swift.html) for the Swift binding this one mirrors, [Testing](https://whit3rabbit.github.io/genui/testing.html) for every suite.

## 1. Layout

| Path | What |
| --- | --- |
| `crates/genui-jni` | The JNI shim: a `cdylib` (`libgenui_jni`) with one `Java_io_github_whit3rabbit_genui_Native_*` function per `genui_*` function. Links `genui-ffi` as an `rlib` and calls it directly. No `jni` crate: JNI is called through its function table by index |
| `bindings/kotlin/build.gradle.kts` | Kotlin JVM library, Java 11 bytecode. No dependencies beyond the Kotlin standard library; JUnit 4 and `kotlin-test` for the tests |
| `bindings/kotlin/build-native.sh` | `host`: `libgenui_jni` for this machine into `native/host`. `android`: one `.so` per installed Android Rust target into `native/jniLibs/<abi>` |
| `bindings/kotlin/android-test.sh` | Runs the JUnit suite on a connected device or emulator (section 5) |
| `src/main/kotlin/io/github/whit3rabbit/genui/` | `Genui.kt` (`Genui`, `GenuiLibrary`, `GenuiStream`), `Types.kt` (`GenuiException` and the result types), `Json.kt` (`JsonValue` and its reader), `Native.kt` (the `external` declarations) |

`genui-ffi`'s exports, header and crate types are unchanged. Strings cross JNI as UTF-8 `byte[]`, not `jstring`: JNI's "modified UTF-8" differs from UTF-8 for NUL and for characters outside the BMP.

## 2. Getting it into an app

Nothing is published yet. Build from a checkout.

JVM:

```bash
cd bindings/kotlin
./build-native.sh host        # native/host/libgenui_jni.{dylib,so}
gradle jar                    # build/libs/genui-0.4.0.jar
```

Put the jar on the classpath and the native library on `java.library.path` (`-Djava.library.path=<dir>`). `Native` calls `System.loadLibrary("genui_jni")` on first use.

Android:

```bash
rustup target add aarch64-linux-android x86_64-linux-android   # add armv7-linux-androideabi, i686-linux-android for 32-bit ABIs
cd bindings/kotlin && ./build-native.sh android
```

The script finds the NDK in `ANDROID_NDK_HOME` or the newest under `$ANDROID_HOME/ndk`, links against API 24 (`ANDROID_API` overrides it), and aligns segments to 16 KB, which Android 15 devices with 16 KB pages need. Copy `native/jniLibs/<abi>/libgenui_jni.so` into the app's `src/main/jniLibs/<abi>/` and add the jar (or the sources) to the app module. The arm64 `.so` is 3.8 MB, unstripped. Consuming the jar from an Android Gradle project has not been tried; the library and tests have run on ART (section 6).

## 3. The API

It mirrors the Swift binding ([Swift API](https://whit3rabbit.github.io/genui/swift.html#3-the-api)), with Kotlin names:

| Kotlin | Swift |
| --- | --- |
| `Genui.EXPECTED_ABI_VERSION`, `Genui.abiVersion` | `Genui.expectedABIVersion`, `Genui.abiVersion` |
| `Genui.merge(current, patch)` | `Genui.merge(current:patch:)` |
| `Genui.validate(valueJson, rulesJson): ValidationResult` (`Valid`, `Invalid(rule)`, `Unchecked(rule)`) | `Genui.validate(valueJSON:rulesJSON:)` |
| `GenuiLibrary(specJson)`, `prompt(optionsJson?)`, `render(text, isFinal = true)`, `renderJson(...)`, `repairPrompt(text)`, `makeStream()` | same |
| `GenuiStream.push(String)`, `push(ByteArray)`, `render()`, `finish()`, `setState(name, valueJson)`, `setEnv(envJson)` ([clock, zone, seed](https://whit3rabbit.github.io/genui/api.html#built-in-library-functions)) | same; `setEnv(json:)` |
| `toolCalls()`, `toolResult(id: Long, resultJson)`, `toolError(id, message)`, `dispatch(pointer?, form?, label?)`, `invalidate(statement)`, `setField(form?, name, valueJson, componentType?)` | same, `id: UInt64` |
| `close()` (`AutoCloseable`, use `use { }`) | `deinit` |
| `GenuiException(code, rawCode, message)` | `GenuiError(code, message)` |
| `JsonValue` (`Null`, `Bool`, `Num`, `Str`, `Arr`, `Obj`) with `get(key)`, `get(index)`, `component`, `actionSteps`, `binding`, `toJson()` | `JSONValue` |

```kotlin
GenuiLibrary(specJson).use { lib ->                       // share across threads
    val system = lib.prompt("""{"bindings": true}""")
    lib.makeStream().use { stream ->                        // one thread at a time
        for (chunk in reply) {
            stream.push(chunk)
            draw(stream.render().root)
        }
        val done = stream.finish()
        done.root.component?.props?.get("action")?.actionSteps   // data, never run by genui
        for (call in stream.toolCalls().calls) {
            stream.toolResult(call.id, host.call(call.tool, call.args.toJson()))
        }
    }
}
```

Differences from Swift:
- `JsonValue.Obj` keeps key order (`LinkedHashMap`), so props and state come back in genui's order. Numbers are `Double`, as in Swift.
- JSON is read by the binding's own small reader (`Json.kt`), not `org.json` (Android only) or kotlinx.serialization (a compiler plugin and a dependency). It refuses nesting past 512; genui's own output stays far below that (the evaluator stops at 128 levels; the deepest summary found was 190 JSON levels).
- Handles are freed by `close()`, not by the garbage collector. A handle never closed leaks until the process ends. `close()` twice is fine; any call after it throws `IllegalStateException`.
- `GenuiStream` methods are `synchronized` and `GenuiLibrary` holds a read-write lock, so closing while another thread is in a call waits for it instead of freeing memory under it. Use a stream from one thread at a time anyway.
- A decoding failure throws `IllegalArgumentException`, not `GenuiException` (Swift: `DecodingError`).
- A string with an unpaired surrogate has no UTF-8 form: it is refused with `INVALID_ARGUMENT`, not replaced.

## 4. Threads and the thread-local error

As in Swift: after a non-zero return, `genui_last_error` on the same thread holds the message. Each method makes the native call and reads the error on the calling thread with nothing in between, and no method suspends. From coroutines, call them from any dispatcher; a render is CPU work, so keep it off the main thread (`Dispatchers.Default`).

## 5. Errors, NUL and limits

`GenuiException.code` is `INVALID_ARGUMENT`, `JSON`, `LIBRARY`, `LIMIT`, `PANIC` or `UNKNOWN` (a newer library; `rawCode` holds the number). The meanings are those of [Swift errors and limits](https://whit3rabbit.github.io/genui/swift.html#7-errors-and-limits). One code is the shim's own: a result longer than a Java array (2^31 - 1 bytes) gives `LIMIT` with its own message; genui's limits keep results far below that.

A string passed as a C string (spec, options, `render`'s text, state names and values, merge input, pointers) is refused with `INVALID_ARGUMENT` if it holds a NUL. `push` passes bytes with a length, so a NUL there reaches the parser.

## 6. Testing

```bash
cd bindings/kotlin && gradle test
```

`gradle test` runs `build-native.sh host` first (cargo's own up-to-date check keeps it quick) and loads the library from `native/host`. The project has no Gradle wrapper: use Gradle 9 (9.8.0 was used here). Tested with JDK 17 and Kotlin 2.4.20 on macOS (Apple silicon).

`src/test/kotlin/.../GenuiTest.kt`, 14 tests: ABI version; the 49 level 1 program cases (the same selection as Swift and TypeScript: no patch or validation cases, at least 30 must run); prompt byte-identity; a stream split inside a character equals batch; user state and actions; merge and validate with `Unchecked`; error codes (bad JSON, rejected spec, NUL, unpaired surrogate, size limit, truncated UTF-8); per-call error messages; a stream outliving its library; closed handles; the JSON reader; and the runtime (queries, mutations, forms, label dispatch, tool errors, invalidate), as Swift's `runtimeQueriesMutationsAndForms`.

On Android:

```bash
cd bindings/kotlin && ./android-test.sh
```

It builds the `.so` files, dexes the compiled tests with `d8`, pushes them with the fixtures to `/data/local/tmp`, and runs JUnit under `app_process` on ART. Needs `adb`, the SDK build-tools, `gradle` (or `GRADLE=<path>`), and a device or a booted emulator. Run here on the `sdk_gphone64_arm64` emulator (Android API 36): 12 tests OK. Not run: a physical device, 32-bit ABIs, x86_64 (built, not run), and an app that packages the library through the Android Gradle plugin.

No CI job runs these yet.

## 7. Not done

- Publishing (Maven Central, an AAR with the `.so` files inside).
- A Gradle wrapper (its jar is a binary to commit; not done without the owner's OK).
- Custom library functions: as in every binding, they evaluate to `null` with a `runtime-error` entry.
- A `Cleaner` that frees unclosed handles (`java.lang.ref.Cleaner` needs Android API 33).
