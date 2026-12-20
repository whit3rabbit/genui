## Add to your project

For a Kotlin/JVM app, build the JAR with Gradle 9 and the native library with Rust.

```bash
(cd ../genui/bindings/kotlin && ./build-native.sh host && gradle jar)
```

In a single-module app, add this line inside `dependencies` in `build.gradle.kts`.

```kotlin
implementation(files("../genui/bindings/kotlin/build/libs/genui-0.4.0.jar"))
```

Launch the JVM with `-Djava.library.path=../genui/bindings/kotlin/native/host` from the app directory. Android needs a separate native build for each ABI, described [below](https://whit3rabbit.github.io/genui/kotlin.html#2-getting-it-into-an-app).

## First render

```kotlin
import io.github.whit3rabbit.genui.GenuiLibrary
import java.io.File

fun main() {
    val spec = File("library.json").readText()
    GenuiLibrary(spec).use { lib ->
        val frame = lib.render("""root = Text("Hello, genui!")""")
        println(frame.root.toJson())
    }
}
```
