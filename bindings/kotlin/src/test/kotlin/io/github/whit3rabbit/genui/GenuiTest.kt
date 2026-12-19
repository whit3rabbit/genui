package io.github.whit3rabbit.genui

import java.io.File
import kotlin.test.Test
import kotlin.test.assertEquals
import kotlin.test.assertFailsWith
import kotlin.test.assertNotNull
import kotlin.test.assertTrue

/** crates/genui-lang/tests/fixtures, passed in by build.gradle.kts. */
private val fixtures = File(System.getProperty("genui.fixtures") ?: error("genui.fixtures is not set"))

private fun text(path: String): String = fixtures.resolve(path).readText()

private fun library(): GenuiLibrary = GenuiLibrary(text("1.0/library.json"))

private inline fun genuiError(code: GenuiException.Code, body: () -> Unit): GenuiException {
    val e = assertFailsWith<GenuiException> { body() }
    assertEquals(code, e.code, e.message)
    return e
}

class GenuiTest {
    @Test
    fun abiVersionMatches() {
        assertEquals(Genui.EXPECTED_ABI_VERSION, Genui.abiVersion)
    }

    /**
     * Level 1 program cases (input.oui + expected.json). Streaming, editing and validation
     * cases are covered by the Rust suite.
     */
    @Test
    fun conformanceProgramCases() {
        library().use { lib ->
            var ran = 0
            val failures = mutableListOf<String>()
            val base = fixtures.resolve("1.0")
            for (area in base.listFiles()!!.filter { it.isDirectory }.sortedBy { it.name }) {
                for (dir in area.listFiles()!!.filter { it.isDirectory }.sortedBy { it.name }) {
                    val input = dir.resolve("input.oui")
                    if (!input.exists() || dir.resolve("patch.oui").exists() || dir.resolve("validation.json").exists()) continue
                    val source = input.readText()
                    val expected = JsonValue.parse(dir.resolve("expected.json").readText())
                    val got = lib.render(source)
                    val at = "${area.name}/${dir.name}"
                    fun expect(ok: Boolean, what: String) { if (!ok) failures += "$at: $what" }
                    expect(got.root == expected["root"], "root")
                    expect(got.incomplete == expected["incomplete"]?.boolean, "incomplete")
                    expect(got.unresolved.toSet() == strings(expected["unresolved"]).toSet(), "unresolved")
                    expect(got.orphans.toSet() == strings(expected["orphans"]).toSet(), "orphans")
                    val codes = (expected["errors"] as JsonValue.Arr).items.map { it["code"]!!.string!! }.sorted()
                    expect(got.errors.map { it.code }.sorted() == codes, "errors ${got.errors.map { it.code }} != $codes")
                    // Compared as maps: equal whatever the key order.
                    (expected["state"] as? JsonValue.Obj)?.let { expect(got.state == it.fields, "state") }
                    ran++
                }
            }
            assertTrue(failures.isEmpty(), failures.joinToString("\n"))
            assertTrue(ran >= 30, "only $ran cases ran")
            println("conformanceProgramCases: $ran cases")
        }
    }

    private fun strings(v: JsonValue?): List<String> = (v as JsonValue.Arr).items.map { it.string!! }

    @Test
    fun streamSplitInsideACharacterEqualsBatch() {
        library().use { lib ->
            val source = "root = Stack([t])\nt = Text(\"café ☕\")\n"
            val bytes = source.encodeToByteArray()
            lib.makeStream().use { stream ->
                for (start in bytes.indices step 3) {
                    stream.push(bytes.copyOfRange(start, minOf(start + 3, bytes.size)))
                    stream.render()
                }
                val streamed = stream.finish()
                assertEquals(lib.render(source), streamed)
                assertTrue(streamed.errors.isEmpty())
            }
        }
    }

    @Test
    fun userStateSurvivesAndActionsAreData() {
        library().use { lib ->
            lib.makeStream().use { stream ->
                stream.push("\$n = 1\nroot = Stack([b])\nb = Button(\"Go\", Action([@ToAssistant(\"hi\")]))\n")
                stream.setState("\$n", "42")
                val r = stream.finish()
                assertEquals(JsonValue.Num(42.0), r.state["\$n"])
                val root = assertNotNull(r.root.component)
                assertEquals("Stack", root.type)
                val button = assertNotNull(root.props["children"]?.get(0)?.component)
                assertEquals(listOf(ActionStep("ToAssistant", listOf(JsonValue.Str("hi")))), button.props["action"]?.actionSteps)
                genuiError(GenuiException.Code.INVALID_ARGUMENT) { stream.setState("n", "1") }
            }
        }
    }

    @Test
    fun promptIsByteIdenticalToLangCore() {
        // The Rust test passes `{ tools: spec.tools }`. Options are merged over the spec, which
        // already holds `tools`, so no options is the same input.
        GenuiLibrary(text("prompt/expected-spec.json")).use { lib ->
            assertEquals(text("prompt/expected-prompt.txt"), lib.prompt())
        }
    }

    @Test
    fun envGivesAClockAndAZone() {
        GenuiLibrary("""{"root": "T", "schema": {"${'$'}defs": {"T": {"properties": {"v": {}}}}, "functions": {"Today": {"params": {"properties": {}}, "returns": {"type": "string"}}}}}""").use { lib ->
            lib.makeStream().use { s ->
                s.push("root = T(@Today())")
                assertEquals("runtime-error", s.finish().errors.single().code)
                // 21:30 UTC is already the next day at +05:30.
                s.setEnv("""{"nowMs": 1791581400000, "offsets": [[0, 330]]}""")
                assertTrue(s.finish().root.toJson().contains("2026-10-10"))
                genuiError(GenuiException.Code.INVALID_ARGUMENT) { s.setEnv("[]") }
            }
        }
    }

    @Test
    fun diagnosticsAndRepair() {
        GenuiLibrary("""{"root": "T", "schema": {"${'$'}defs": {"T": {"properties": {"v": {}}}}}}""").use { lib ->
            val bad = "root = T(r)\nr = (1 + 2)^3"
            val d = lib.render(bad).diagnostics.single()
            assertEquals(listOf("trailing-tokens", "error", "r", "^3"), listOf(d.code, d.severity, d.statementId, d.text))
            assertTrue(lib.repairPrompt(bad)!!.contains("`r`"))
            assertEquals(null, lib.repairPrompt("root = T(1)"))
        }
    }

    @Test
    fun mergeAndValidate() {
        assertEquals(
            "root = Stack([a])\na = Text(\"y\")",
            Genui.merge("root = Stack([a])\na = Text(\"x\")", "a = Text(\"y\")"),
        )
        assertEquals(ValidationResult.Invalid("required"), Genui.validate("\"\"", "{\"required\": true}"))
        assertEquals(ValidationResult.Valid, Genui.validate("\"ab\"", "{\"pattern\": \"^[a-z]+$\"}"))
        assertEquals(ValidationResult.Unchecked("pattern"), Genui.validate("\"ab\"", "{\"pattern\": \"(?=a)\"}"))
    }

    @Test
    fun errorsCarryCodeAndMessage() {
        genuiError(GenuiException.Code.JSON) { GenuiLibrary("{") }
        val e = genuiError(GenuiException.Code.LIBRARY) { GenuiLibrary("{\"root\": \"Nope\", \"components\": {}}") }
        assertTrue(!e.message.isNullOrEmpty())
        library().use { lib ->
            genuiError(GenuiException.Code.INVALID_ARGUMENT) { lib.render("root = Stack([])\u0000") }
            genuiError(GenuiException.Code.INVALID_ARGUMENT) { lib.render("root = Stack([\"\uD800\"])") }
            lib.makeStream().use { stream ->
                genuiError(GenuiException.Code.LIMIT) { stream.push("x".repeat(600 * 1024)) }
                stream.push(byteArrayOf(0xC3.toByte()))
                genuiError(GenuiException.Code.INVALID_ARGUMENT) { stream.finish() }
            }
        }
    }

    @Test
    fun lastErrorIsPerCall() {
        // A failed call's message must not leak into the next failure's.
        library().use { lib ->
            lib.makeStream().use { s ->
                val a = genuiError(GenuiException.Code.INVALID_ARGUMENT) { s.setState("bad", "1") }
                val b = genuiError(GenuiException.Code.JSON) { s.setState("\$ok", "{") }
                assertTrue(a.message != b.message, "${a.message} / ${b.message}")
            }
        }
    }

    @Test
    fun streamOutlivesItsLibrary() {
        val lib = library()
        val stream = lib.makeStream()
        lib.close()
        stream.use {
            it.push("root = Stack([])")
            assertTrue(it.finish().errors.isEmpty())
        }
    }

    @Test
    fun closedHandlesRefuseCalls() {
        val lib = library()
        lib.close()
        lib.close() // twice is fine
        assertFailsWith<IllegalStateException> { lib.render("root = Stack([])") }
        val stream = library().use { it.makeStream() }
        stream.close()
        assertFailsWith<IllegalStateException> { stream.push("x") }
    }

    @Test
    fun jsonReaderKeepsOrderAndRoundTrips() {
        val text = """{"b":1,"a":[true,null,"x\n\u00e9\ud83d\ude00"],"c":{"z":-1.5e3,"y":0}}"""
        val v = JsonValue.parse(text)
        assertEquals(listOf("b", "a", "c"), (v as JsonValue.Obj).fields.keys.toList())
        assertEquals("x\né\uD83D\uDE00", v["a"]?.get(2)?.string)
        assertEquals(v, JsonValue.parse(v.toJson()))
        for (bad in listOf("", "{", "[1,]", "01", "1.", "\"\\x\"", "{\"a\" 1}", "nul", "[1] 2", "\"\\u+123\"")) {
            assertFailsWith<IllegalArgumentException>(bad) { JsonValue.parse(bad) }
        }
        assertFailsWith<IllegalArgumentException> { JsonValue.parse("[".repeat(10_000)) }
    }

    @Test
    fun runtimeQueriesMutationsAndForms() {
        library().use { lib ->
            lib.makeStream().use { s ->
                s.push(
                    """
                    ${'$'}title = "Bug"
                    t = Query("list", {}, {n: 0})
                    m = Mutation("create", {title: ${'$'}title})
                    root = Stack([Metric("N", t.n), Form("f", [Input("note", "Note")]), Button("Go", Action([@Run(m), @Set(${'$'}title, m.data.title), @ToAssistant("Done")]))])
                    """.trimIndent(),
                )
                assertTrue(s.toolCalls().calls.isEmpty())
                s.finish()
                val due = s.toolCalls()
                assertEquals(1, due.calls.size)
                assertEquals(true, due.queries["t"]?.loading)
                s.toolResult(due.calls[0].id, """{"n": 4}""")
                val root = s.finish().root
                assertEquals(JsonValue.Num(4.0), root["props"]?.get("children")?.get(0)?.get("props")?.get("value"))

                s.setField("f", "note", "\"hi\"", "input")
                val pointer = "/props/children/2/props/action"
                val started = s.dispatch(pointer, form = "f")
                assertTrue(started.events.isEmpty())
                assertEquals("mutation", started.calls.firstOrNull()?.kind)
                assertEquals(JsonValue.Str("Bug"), started.calls.first().args["title"])
                val done = s.toolResult(started.calls[0].id, """{"title": "Fixed"}""")
                assertEquals("Done", done.events.firstOrNull()?.humanFriendlyMessage)
                assertEquals("f", done.events.first().formName)
                assertEquals(JsonValue.Str("hi"), done.events.first().formState["f"]?.get("note")?.get("value"))
                assertEquals(JsonValue.Str("Fixed"), s.finish().state["\$title"])

                val label = s.dispatch(null, label = "Hello")
                assertEquals("Hello", label.events.firstOrNull()?.humanFriendlyMessage)

                val failed = s.dispatch(pointer)
                val stopped = s.toolError(failed.calls[0].id, "tool-not-found: no tool")
                assertTrue(stopped.events.isEmpty())
                assertEquals("tool-not-found", stopped.errors.firstOrNull()?.code)

                s.invalidate("t")
                assertEquals(true, s.toolCalls().queries["t"]?.refetching)
                genuiError(GenuiException.Code.INVALID_ARGUMENT) { s.dispatch("/props/children/0") }
            }
        }
    }
}
