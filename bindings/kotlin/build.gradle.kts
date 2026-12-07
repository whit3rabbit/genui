// The Kotlin binding: a plain JVM library (jar) with no dependencies beyond the Kotlin
// standard library. Android apps use the same jar plus libgenui_jni.so per ABI in jniLibs
// (build-native.sh android). JUnit 4 and kotlin-test are for the tests only.

plugins {
    kotlin("jvm") version "2.4.20"
}

group = "io.github.whit3rabbit"
version = "0.1.0"

// Java 11 bytecode: runs on any JVM 11+ and dexes for Android.
java {
    sourceCompatibility = JavaVersion.VERSION_11
    targetCompatibility = JavaVersion.VERSION_11
}

kotlin {
    compilerOptions {
        jvmTarget.set(org.jetbrains.kotlin.gradle.dsl.JvmTarget.JVM_11)
    }
}

dependencies {
    testImplementation(kotlin("test-junit"))
}

val repo = rootDir.resolve("../..").canonicalFile
val hostLib = layout.projectDirectory.dir("native/host")

// Builds libgenui_jni for this machine into native/host. `cargo` does its own up-to-date
// check, so this always runs and is quick when nothing changed.
val buildNative = tasks.register<Exec>("buildNative") {
    workingDir = projectDir
    commandLine("sh", "build-native.sh", "host")
}

tasks.test {
    dependsOn(buildNative)
    useJUnit()
    systemProperty("java.library.path", hostLib.asFile.absolutePath)
    systemProperty("genui.fixtures", repo.resolve("crates/genui-lang/tests/fixtures").absolutePath)
    testLogging {
        events("failed")
        exceptionFormat = org.gradle.api.tasks.testing.logging.TestExceptionFormat.FULL
        showStandardStreams = true
    }
}

// For android-test.sh: the test runtime classpath, one entry per line.
tasks.register("printTestClasspath") {
    val classpath = sourceSets.test.get().runtimeClasspath
    dependsOn(tasks.testClasses)
    doLast { classpath.files.forEach { println(it) } }
}
