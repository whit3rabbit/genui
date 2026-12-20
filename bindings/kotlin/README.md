# genui for Kotlin

Kotlin over genui's C ABI ([`genui.h`](../../crates/genui-ffi/include/genui.h)) through a JNI shim ([`crates/genui-jni`](../../crates/genui-jni)). One jar for Android and the JVM (Java 11+), plus `libgenui_jni` per platform. No dependencies beyond the Kotlin standard library.

```kotlin
import io.github.whit3rabbit.genui.*

GenuiLibrary(libraryJson).use { lib ->                     // share across threads
    val system = lib.prompt("""{"bindings": true}""")
    lib.makeStream().use { stream ->                        // one thread at a time
        stream.push(chunk)                                  // or push(ByteArray): split UTF-8 is fine
        val frame = stream.render()
        val done = stream.finish()
        stream.setState("\$sel", "\"b\"")
        done.root.component?.props?.get("action")?.actionSteps
    }
}
Genui.merge(current, patch)
Genui.validate("\"\"", """{"required": true}""")            // ValidationResult.Invalid("required")
```

- **Errors** are `GenuiException` with a `code` (`INVALID_ARGUMENT`, `JSON`, `LIBRARY`, `LIMIT`, `PANIC`, `UNKNOWN`). A NUL in a C-string argument is refused; `push` passes bytes, so a NUL there reaches the parser.
- **Memory:** `close()` (or `use { }`) frees a handle; nothing is freed by the garbage collector. A stream keeps its library alive.
- **Results:** `RenderResult`, `Dispatch`, `ToolCalls` and friends, with `JsonValue` trees that keep key order. `renderJson` returns the C library's JSON text unchanged.
- **Validation:** `ValidationResult.Unchecked` is never valid.

## Build and test

```bash
gradle test                    # runs ./build-native.sh host first, then JUnit on the JVM
./build-native.sh android      # native/jniLibs/<abi>/libgenui_jni.so, needs the NDK
./android-test.sh              # the JUnit suite on a device or emulator, on ART
```

Needs Rust, JDK 17 and Gradle 9 to build (the jar runs on Java 11+) (no wrapper is committed). See the [Kotlin guide](https://whit3rabbit.github.io/genui/kotlin.html).
