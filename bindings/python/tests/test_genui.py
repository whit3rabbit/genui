# Runs against the shared library build-lib.sh puts in genui/ (or the one GENUI_LIB names).
#   cd bindings/python && ./build-lib.sh && python3 -m unittest discover -s tests -v

from __future__ import annotations

import gc
import json
import resource
import sys
import threading
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parents[1]))

from genui import ABI_VERSION, ErrorCode, Genui, GenuiError

FIXTURES = Path(__file__).resolve().parents[3] / "crates/genui-lang/tests/fixtures"
LIBRARY_SPEC = (FIXTURES / "1.0/library.json").read_text(encoding="utf-8")

genui = Genui()


class Basics(unittest.TestCase):
    def test_abi_version(self) -> None:
        self.assertEqual(genui.abi_version(), ABI_VERSION)

    def test_prompt_is_byte_identical_to_lang_core(self) -> None:
        spec_text = (FIXTURES / "prompt/expected-spec.json").read_text(encoding="utf-8")
        expected = (FIXTURES / "prompt/expected-prompt.txt").read_text(encoding="utf-8")
        spec = json.loads(spec_text)
        # Text passes through as written; a dict keeps its key order through json.dumps.
        with genui.library(spec_text) as lib:
            self.assertEqual(lib.prompt({"tools": spec["tools"]}), expected)
        with genui.library(spec) as lib:
            self.assertEqual(lib.prompt(json.dumps({"tools": spec["tools"]})), expected)

    def test_diagnostics_and_repair(self) -> None:
        spec = {"root": "T", "schema": {"$defs": {"T": {"properties": {"v": {}}}}}}
        bad = "root = T(r)\nr = (1 + 2)^3"
        with genui.library(spec) as lib:
            (d,) = lib.render(bad)["diagnostics"]
            self.assertEqual((d["code"], d["severity"], d["text"]), ("trailing-tokens", "error", "^3"))
            self.assertIn("`r`", lib.repair_prompt(bad) or "")
            self.assertIsNone(lib.repair_prompt("root = T(1)"))
            self.assertEqual(lib.render("root = T(1)")["diagnostics"], [])

    def test_env_gives_a_clock_and_a_zone(self) -> None:
        today = {"params": {"properties": {}}, "returns": {"type": "string"}}
        spec = {"schema": {"$defs": {"T": {"properties": {"v": {}}}}, "functions": {"Today": today}}}
        with genui.library(spec) as lib, lib.stream() as s:
            s.push("root = T(@Today())")
            self.assertEqual(s.finish()["errors"][0]["code"], "runtime-error")
            # 21:30 UTC is already the next day at +05:30.
            s.set_env({"nowMs": 1791581400000, "offsets": [[0, 330]]})
            self.assertEqual(s.finish()["root"]["props"]["v"], "2026-10-10")
            with self.assertRaises(GenuiError):
                s.set_env([])

    def test_merge_and_validate(self) -> None:
        self.assertEqual(
            genui.merge('root = Stack([a])\na = Text("x")', 'a = Text("y")'),
            'root = Stack([a])\na = Text("y")',
        )
        self.assertEqual(genui.validate("", {"required": True}), {"result": "invalid", "rule": "required"})
        self.assertEqual(genui.validate("ab", {"pattern": "^[a-z]+$"}), {"result": "valid"})
        self.assertEqual(genui.validate("ab", {"pattern": "(?=a)"}), {"result": "unchecked", "rule": "pattern"})

    def test_actions_come_back_as_data(self) -> None:
        with genui.library(LIBRARY_SPEC) as lib:
            r = lib.render('root = Stack([b])\nb = Button("Go", Action([@ToAssistant("hi")]))')
        button = r["root"]["props"]["children"][0]  # type: ignore[index]
        self.assertEqual(button["props"]["action"], {"actions": [{"action": "ToAssistant", "args": ["hi"]}]})


class Conformance(unittest.TestCase):
    def test_program_cases(self) -> None:
        """Level 1 program cases: input.oui + expected.json. Streaming, editing and
        validation cases need chunks, a patch or rules, and are covered by the Rust suite."""
        ran = 0
        with genui.library(LIBRARY_SPEC) as lib:
            for area in sorted((FIXTURES / "1.0").iterdir()):
                if not area.is_dir():
                    continue
                for case in sorted(area.iterdir()):
                    src = case / "input.oui"
                    if not src.is_file() or (case / "patch.oui").exists() or (case / "validation.json").exists():
                        continue
                    text = src.read_text(encoding="utf-8")
                    expected = json.loads((case / "expected.json").read_text(encoding="utf-8"))
                    got = lib.render(text, True)
                    with self.subTest(case=f"{area.name}/{case.name}"):
                        self.assertEqual(got["root"], expected["root"])
                        self.assertEqual(got["incomplete"], expected["incomplete"])
                        self.assertEqual(set(got["unresolved"]), set(expected["unresolved"]))
                        self.assertEqual(set(got["orphans"]), set(expected["orphans"]))
                        self.assertEqual(
                            sorted(e["code"] for e in got["errors"]),
                            sorted(e["code"] for e in expected["errors"]),
                        )
                        if "state" in expected:
                            self.assertEqual(got["state"], expected["state"])
                    ran += 1
        print(f"\n  {ran} conformance cases", file=sys.stderr)
        self.assertGreaterEqual(ran, 30)


class Streams(unittest.TestCase):
    def setUp(self) -> None:
        self.lib = genui.library(LIBRARY_SPEC)

    def tearDown(self) -> None:
        self.lib.close()

    def test_split_utf8_equals_batch(self) -> None:
        text = 'root = Stack([t])\nt = Text("café ☕")\n'
        data = text.encode("utf-8")
        with self.lib.stream() as s:
            for i in range(0, len(data), 3):
                s.push(data[i : i + 3])
                s.render()
            streamed = s.finish()
        self.assertEqual(streamed, self.lib.render(text, True))
        self.assertEqual(streamed["errors"], [])

    def test_user_state_survives_renders(self) -> None:
        with self.lib.stream() as s:
            s.push('$n = 1\nroot = Stack([b])\nb = Button("Go", Action([@Set($n, 5)]))\n')
            s.set_state("$n", 42)
            self.assertEqual(s.finish()["state"]["$n"], 42)
            with self.assertRaises(GenuiError) as cm:
                s.set_state("n", 1)
            self.assertEqual(cm.exception.code, ErrorCode.INVALID_ARGUMENT)

    def test_closing_library_before_stream_is_safe(self) -> None:
        s = self.lib.stream()
        self.lib.close()
        s.push("root = Stack([])")
        self.assertEqual(s.finish()["errors"], [])
        s.close()

    def test_runtime_queries_mutations_and_forms(self) -> None:
        with self.lib.stream() as s:
            s.push(
                '$title = "Bug"\nt = Query("list", {}, {n: 0})\nm = Mutation("create", {title: $title})\n'
                'root = Stack([Metric("N", t.n), Form("f", [Input("note", "Note")]), '
                'Button("Go", Action([@Run(m), @Set($title, m.data.title), @ToAssistant("Done")]))])'
            )
            self.assertEqual(s.tool_calls()["calls"], [], "nothing runs before finish")
            s.finish()
            due = s.tool_calls()
            self.assertEqual(len(due["calls"]), 1)
            self.assertEqual(due["calls"][0]["kind"], "query")
            self.assertTrue(due["queries"]["t"]["loading"])
            s.tool_result(due["calls"][0]["id"], {"n": 4})
            root = s.finish()["root"]
            self.assertEqual(root["props"]["children"][0]["props"]["value"], 4)  # type: ignore[index]
            self.assertEqual(s.finish()["state"]["$title"], "Bug")

            s.set_field("f", "note", "hi", "input")
            pointer = "/props/children/2/props/action"
            started = s.dispatch(pointer, form="f")
            self.assertEqual(started["events"], [])
            self.assertEqual(started["calls"][0]["kind"], "mutation")
            self.assertEqual(started["calls"][0]["args"], {"title": "Bug"})
            # A second click while the mutation runs is refused.
            self.assertEqual(len(s.dispatch(pointer, form="f")["errors"]), 1)
            done = s.tool_result(started["calls"][0]["id"], {"title": "Fixed"})
            self.assertEqual(len(done["events"]), 1)
            event = done["events"][0]
            self.assertEqual(event["humanFriendlyMessage"], "Done")
            self.assertEqual(event.get("formName"), "f")
            self.assertEqual(event["formState"], {"f": {"note": {"value": "hi", "componentType": "input"}}})
            self.assertEqual(s.finish()["state"]["$title"], "Fixed", "@Set read the mutation's data")

            label = s.dispatch(None, label="Hello")
            self.assertEqual(label["events"][0]["type"], "continue_conversation")
            self.assertEqual(label["events"][0]["humanFriendlyMessage"], "Hello")

            failed = s.dispatch(pointer)
            stopped = s.tool_error(failed["calls"][0]["id"], "tool-not-found: no tool")
            self.assertEqual(stopped["events"], [])
            self.assertEqual(stopped["errors"][0]["code"], "tool-not-found")

            s.invalidate("t")
            self.assertTrue(s.tool_calls()["queries"]["t"]["refetching"])
            self.assertEqual(s.tool_error(due["calls"][0]["id"] + 100, "ignored")["events"], [])

            with self.assertRaises(GenuiError) as cm:
                s.dispatch("/props/children/0")
            self.assertEqual(cm.exception.code, ErrorCode.INVALID_ARGUMENT)
            for bad in (-1, 2**64, True, 1.0):
                with self.assertRaises(GenuiError):
                    s.tool_result(bad, None)  # type: ignore[arg-type]


class Errors(unittest.TestCase):
    def test_codes_and_messages(self) -> None:
        with self.assertRaises(GenuiError) as cm:
            genui.library("{")
        self.assertEqual(cm.exception.code, ErrorCode.JSON)
        with self.assertRaises(GenuiError) as cm:
            genui.library({"root": "Nope", "components": {}})
        self.assertEqual(cm.exception.code, ErrorCode.LIBRARY)
        self.assertTrue(cm.exception.message)

    def test_nul_and_bad_text_refused_before_the_call(self) -> None:
        with genui.library(LIBRARY_SPEC) as lib:
            for call in (
                lambda: lib.render("root = Stack([])\0"),
                lambda: lib.prompt('{"preamble": "a"}\0'),
                lambda: genui.merge("a\0", "b"),
                lambda: lib.render("\ud800"),
            ):
                with self.assertRaises(GenuiError) as cm:
                    call()
                self.assertEqual(cm.exception.code, ErrorCode.INVALID_ARGUMENT)
            with lib.stream() as s:
                for call in (
                    lambda: s.set_state("$a\0", 1),
                    lambda: s.dispatch(None, form="f\0"),
                    lambda: s.set_field("f", "n", 1, "in\0put"),
                    lambda: s.invalidate("t\0"),
                    lambda: s.tool_error(1, "x\0"),
                ):
                    with self.assertRaises(GenuiError) as cm:
                        call()
                    self.assertEqual(cm.exception.code, ErrorCode.INVALID_ARGUMENT)
            with self.assertRaises(GenuiError) as cm:
                genui.validate(float("nan"), {})
            self.assertEqual(cm.exception.code, ErrorCode.JSON)

    def test_limits_bad_utf8_and_closed_handles(self) -> None:
        lib = genui.library(LIBRARY_SPEC)
        s = lib.stream()
        with self.assertRaises(GenuiError) as cm:
            s.push("x" * (600 * 1024))
        self.assertEqual(cm.exception.code, ErrorCode.LIMIT)
        s.push(b"\xc3")
        with self.assertRaises(GenuiError) as cm:
            s.finish()
        self.assertEqual(cm.exception.code, ErrorCode.INVALID_ARGUMENT)
        s.close()
        s.close()
        self.assertTrue(s.closed)
        with self.assertRaisesRegex(GenuiError, "closed"):
            s.render()
        lib.close()
        with self.assertRaisesRegex(GenuiError, "closed"):
            lib.render("root = Stack([])")
        self.assertEqual(genui.validate(1, {})["result"], "valid")

    def test_missing_library_path(self) -> None:
        with self.assertRaises(OSError):
            Genui("/nonexistent/libgenui_ffi.dylib")


class Ownership(unittest.TestCase):
    """Counts the free calls: one genui_string_free per returned string, one handle free
    per handle however it is released."""

    def test_every_string_and_handle_is_freed_once(self) -> None:
        g = Genui(genui.path)
        native = g._core.lib
        counts = {"genui_string_free": 0, "genui_library_free": 0, "genui_stream_free": 0}

        def counting(name: str):
            real = getattr(native, name)

            def wrapper(ptr):  # type: ignore[no-untyped-def]
                counts[name] += 1
                return real(ptr)

            return wrapper

        for name in counts:
            setattr(native, name, counting(name))

        lib = g.library(LIBRARY_SPEC)
        lib.prompt()
        lib.render("root = Stack([])")
        with self.assertRaises(GenuiError):
            lib.render("x\0")  # refused in Python: nothing returned, nothing freed
        s = lib.stream()
        s.push('t = Query("q", {}, {})\nroot = Stack([])')
        s.render()
        s.finish()
        s.tool_calls()
        with self.assertRaises(GenuiError):
            s.dispatch("/nowhere")  # fails in the library: no string returned
        self.assertEqual(g.merge("root = Stack([])", "root = Stack([])").count("Stack"), 1)
        g.validate("", {"required": True})
        self.assertEqual(counts["genui_string_free"], 7)
        s.close()
        s.close()
        del s
        lib2 = g.library(LIBRARY_SPEC)
        del lib2  # collected without close()
        gc.collect()
        lib.close()
        self.assertEqual(counts["genui_stream_free"], 1)
        self.assertEqual(counts["genui_library_free"], 2)

    def test_memory_stays_flat(self) -> None:
        def round_() -> None:
            with genui.library(LIBRARY_SPEC) as lib:
                with lib.stream() as s:
                    s.push(
                        't = Query("q", {}, {})\nm = Mutation("w", {})\nroot = Stack([Button("Go", Action([@Run(m)]))])'
                    )
                    s.finish()
                    due = s.tool_calls()
                    s.tool_result(due["calls"][0]["id"], {"n": 1})
                    s.set_field("f", "note", "x", "input")
                    d = s.dispatch("/props/children/0/props/action", form="f")
                    s.tool_error(d["calls"][0]["id"], "boom")
                    s.invalidate("t")
                    try:
                        s.dispatch("/nowhere")
                    except GenuiError:
                        pass
                lib.prompt({"bindings": True})
                lib.render("root = Stack([")
                try:
                    genui.library("{")
                except GenuiError:
                    pass

        def rss() -> int:
            r = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
            return r if sys.platform == "darwin" else r * 1024  # bytes on macOS, KiB on Linux

        for _ in range(100):
            round_()
        before = rss()
        for _ in range(2000):
            round_()
        grown = rss() - before
        # The prompt alone is ~10 KB, so leaking it would add ~20 MB over 2000 rounds.
        self.assertLess(grown, 4 * 1024 * 1024, f"peak RSS grew {grown} bytes")


class Threads(unittest.TestCase):
    def test_close_while_other_threads_render(self) -> None:
        lib = genui.library(LIBRARY_SPEC)
        errors: list = []

        def work() -> None:
            for _ in range(200):
                try:
                    lib.render('root = Stack([Text("x")])')
                except GenuiError as e:
                    if "closed" not in e.message:
                        errors.append(e)
                    return

        threads = [threading.Thread(target=work) for _ in range(4)]
        for t in threads:
            t.start()
        lib.close()
        for t in threads:
            t.join()
        self.assertEqual(errors, [])


if __name__ == "__main__":
    unittest.main()
