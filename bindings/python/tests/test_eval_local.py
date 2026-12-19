# examples/eval_local.py against a scripted server on this machine. No model is involved.

from __future__ import annotations

import json
import subprocess
import sys
import tempfile
import threading
import unittest
from http.server import BaseHTTPRequestHandler, HTTPServer
from pathlib import Path

SCRIPT = Path(__file__).resolve().parents[1] / "examples/eval_local.py"


class Scripted(BaseHTTPRequestHandler):
    seen: list = []

    def log_message(self, *args: object) -> None:
        pass

    def answer(self, body: dict) -> None:
        data = json.dumps(body).encode()
        self.send_response(200)
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self) -> None:
        self.answer({"data": [{"id": "scripted"}]})

    def do_POST(self) -> None:
        body = json.loads(self.rfile.read(int(self.headers["Content-Length"])))
        self.seen.append(body)
        jsx = "{@body" in body["messages"][0]["content"]
        repair = len(body["messages"]) == 4
        # The first prompt gets a clean page, the second one that needs a repair.
        second = "tip calculator" in body["messages"][1]["content"]
        if jsx:
            text = "<text>Today</text>"
            if second and not repair:
                text = "<text>{fetch(1)}</text>"
        elif repair:
            text = 'b = Text("" + (1 + 2) * 3)'
        else:
            text = "root = Col([a, b])\na = Text(@FormatDate(@Today()))\nb = Text("
            text += '"" + (1 + 2)^3)' if second else '"x")'
        self.answer(
            {
                "choices": [{"message": {"content": text}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": 100, "completion_tokens": 10},
            }
        )


class EvalLocal(unittest.TestCase):
    def test_counts_clean_and_repaired_pages(self) -> None:
        server = HTTPServer(("127.0.0.1", 0), Scripted)
        threading.Thread(target=server.serve_forever, daemon=True).start()
        with tempfile.TemporaryDirectory() as d:
            out = Path(d) / "replies.jsonl"
            r = subprocess.run(
                [sys.executable, str(SCRIPT), "--prompts", "2", "--seeds", "2", "--out", str(out)]
                + ["--url", f"http://127.0.0.1:{server.server_port}/v1"],
                capture_output=True,
                text=True,
                timeout=60,
            )
            self.assertEqual(r.returncode, 0, r.stderr)
            rows = [json.loads(line) for line in out.read_text(encoding="utf-8").splitlines()]
        server.shutdown()
        server.server_close()
        self.assertEqual(len(rows), 8)
        for row in rows:
            self.assertEqual(row["clean"], row["prompt"] == 0, row)
            self.assertTrue(row["clean_after"], row)
        fixed = next(r for r in rows if r["format"] == "openui" and r["prompt"] == 1)
        # Merged into the first reply, not instead of it.
        self.assertIn("a = Text", fixed["repaired"])
        self.assertIn("(1 + 2) * 3", fixed["repaired"])
        self.assertIn("skipped-character", fixed["first"]["codes"])
        self.assertEqual({b["seed"] for b in Scripted.seen}, {1, 2})
        self.assertRegex(r.stdout, r"openui +4 +50% +100%")
        self.assertRegex(r.stdout, r"jsx +4 +50% +100%")

    def test_refuses_another_machine(self) -> None:
        for url in ("http://example.com/v1", "http://127.0.0.1.example.com/v1", "file:///etc"):
            r = subprocess.run(
                [sys.executable, str(SCRIPT), "--url", url], capture_output=True, text=True, timeout=60
            )
            self.assertEqual(r.returncode, 2, url)


if __name__ == "__main__":
    unittest.main()
