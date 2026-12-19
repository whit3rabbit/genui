#!/usr/bin/env python3
"""How well does a local model write genui pages?

Asks a model for about 20 pages in each format, renders every reply, lets the model repair a
reply once, and prints how many pages came out clean. It needs an OpenAI-compatible server
(turbospark-server, llama-server, LM Studio, Ollama) and only the standard library:

    ../build-lib.sh
    turbospark-server --model <name>
    python3 eval_local.py --out replies.jsonl

"Clean" means that genui has nothing to repair and the page shows something. It does not mean
that the page is good or its numbers right: read the replies in --out for that.

The prompts below go to the server. An address that is not this machine is refused unless you
pass --allow-remote. A key the server wants goes in GENUI_EVAL_API_KEY.
"""

import argparse
import ipaddress
import json
import os
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path.insert(0, os.path.dirname(HERE))

from genui import Genui, GenuiError  # noqa: E402

SPEC = os.path.join(HERE, "..", "..", "..", "docs", "libraries", "intelligent-ui.json")

PROMPTS = [
    "How much does a team plan cost per month at $29 a seat? Let me try different team sizes.",
    "Make a tip calculator: bill, tip percentage, number of people.",
    "Monthly payment on a car loan: let me set the amount, the rate and the years.",
    "Compare a laptop, a tablet and a phone for travel in a table.",
    "Show sales for January to June as a bar chart: 12, 18, 9, 22, 30, 27.",
    "A packing checklist for a weekend of hiking that I can tick off, with a progress count.",
    "Quiz me with one multiple-choice question about the planets and tell me if I am right.",
    "Convert between Celsius and Fahrenheit with a slider.",
    "Plan three days in Lisbon, one card per day.",
    "Split a monthly budget of $3,000 into rent, food, travel and savings, with sliders.",
    "Six flashcards for basic Spanish greetings.",
    "How many calories do I burn walking? Let me set my weight and the minutes.",
    "A form to book a table: name, date, party size. Send me the summary when I submit.",
    "Scale a pancake recipe for 4 people to any number of people.",
    "Compare compound interest with simple interest over 10 years in a line chart.",
    "A water intake tracker: buttons to add a glass, and progress to 8 glasses.",
    "Show the steps of the water cycle as a timeline.",
    "Which phone plan is cheapest for my data use? Basic $10 + $5/GB, Plus $25 + $2/GB, Max $45.",
    "A to-do list with three tasks and a filter for done and open.",
    "Explain what a prime number is.",
]

# Monday 5 January 2026, 12:00 UTC, so that a page with the date in it is the same every run.
ENV = {"nowMs": 1767614400000, "offsets": [[0, 0]], "seed": 1}


def is_local(url):
    host = urllib.parse.urlsplit(url).hostname or ""
    if host == "localhost":
        return True
    try:
        return ipaddress.ip_address(host).is_loopback
    except ValueError:
        return False


class NoRedirect(urllib.request.HTTPRedirectHandler):
    """A redirect could lead off this machine."""

    def redirect_request(self, *args):
        return None


class Server:
    def __init__(self, url, model, args):
        self.url = url.rstrip("/")
        self.args = args
        # No proxy either: it would see every request.
        self.opener = urllib.request.build_opener(urllib.request.ProxyHandler({}), NoRedirect)
        self.model = model or self.request("/models")["data"][0]["id"]

    def request(self, path, body=None):
        headers = {"Content-Type": "application/json"}
        # Its own name, so that a key for another service is never sent here.
        key = os.environ.get("GENUI_EVAL_API_KEY")
        if key:
            headers["Authorization"] = "Bearer " + key
        data = None if body is None else json.dumps(body).encode()
        req = urllib.request.Request(self.url + path, data, headers)
        with self.opener.open(req, timeout=self.args.timeout) as r:
            return json.load(r)

    def chat(self, messages, seed):
        r = self.request(
            "/chat/completions",
            {
                "model": self.model,
                "messages": messages,
                "seed": seed,
                "temperature": self.args.temperature,
                "max_tokens": self.args.max_tokens,
            },
        )
        choice = r["choices"][0]
        usage = r.get("usage") or {}
        return {
            "text": choice["message"].get("content") or "",
            "cut": choice.get("finish_reason") == "length",
            "prompt_tokens": usage.get("prompt_tokens", 0),
            "tokens": usage.get("completion_tokens", 0),
        }


def judge(lib, text):
    """The repair request, or None for a clean page, and what the page has in it."""
    with lib.stream() as s:
        s.set_env(ENV)
        s.push(text)
        page = s.finish()
    tree = json.dumps(page["root"])
    problem = lib.repair_prompt(text)
    if problem is None and page["root"] is None:
        problem = "The reply shows no interface. Write it again."
    return {
        "problem": problem,
        "codes": sorted(
            {e["code"] for e in page["errors"]}
            | {d["code"] for d in page["diagnostics"]}
            | ({"unresolved"} if page["unresolved"] else set())
        ),
        # Plain Markdown is a right answer to some prompts, so this is a number, not a rule.
        "interactive": '"$binding"' in tree or '"actions"' in tree,
    }


def run(genui, server, name, spec, prompts, args, out):
    spec = dict(spec, format=name)
    rows = []
    with genui.library(spec) as lib:
        system = lib.prompt({"bindings": True, "builtinActions": ["ToAssistant", "Set", "Reset"]})
        for i, prompt in enumerate(prompts):
            for seed in range(1, args.seeds + 1):
                chat = [{"role": "system", "content": system}, {"role": "user", "content": prompt}]
                began = time.monotonic()
                reply = server.chat(chat, seed)
                row = {"format": name, "prompt": i, "seed": seed, **reply}
                row["seconds"] = round(time.monotonic() - began, 2)
                row["first"] = first = judge(lib, reply["text"])
                row["clean"] = row["clean_after"] = first["problem"] is None and not reply["cut"]
                if not row["clean"] and first["problem"] and not args.no_repair:
                    fix = server.chat(
                        chat
                        + [
                            {"role": "assistant", "content": reply["text"]},
                            {"role": "user", "content": first["problem"]},
                        ],
                        seed,
                    )
                    text = fix["text"]
                    # The request says when the answer is the whole page.
                    if "Reply with only the statements" in first["problem"]:
                        try:
                            text = genui.merge(reply["text"], text)
                        except GenuiError:
                            pass
                    row["repaired"] = text
                    row["second"] = second = judge(lib, text)
                    row["clean_after"] = second["problem"] is None and not fix["cut"]
                rows.append(row)
                if out:
                    out.write(json.dumps(row, ensure_ascii=False) + "\n")
                    out.flush()
                mark = "clean" if row["clean"] else "repaired" if row["clean_after"] else "bad"
                codes = "" if row["clean"] else " ".join(first["codes"] or ["cut"])
                print(f"{name:7} {i + 1:2}.{seed} {mark:8} {codes}", file=sys.stderr)
    return rows


def main():
    p = argparse.ArgumentParser(description=__doc__.split("\n\n")[0])
    p.add_argument("--url", default="http://127.0.0.1:8080/v1")
    p.add_argument("--model", help="default: the first one the server lists")
    p.add_argument("--library", default=SPEC, help="a library spec (default: Intelligent UI)")
    p.add_argument("--formats", default="openui,jsx")
    p.add_argument("--seeds", type=int, default=3)
    p.add_argument("--prompts", type=int, default=len(PROMPTS), help="how many to ask")
    p.add_argument("--temperature", type=float, default=0.3)
    p.add_argument("--max-tokens", type=int, default=2500)
    p.add_argument("--timeout", type=float, default=600)
    p.add_argument("--no-repair", action="store_true")
    p.add_argument("--out", help="write every reply to this file, as JSON lines")
    p.add_argument("--allow-remote", action="store_true", help="permit a server elsewhere")
    args = p.parse_args()

    if urllib.parse.urlsplit(args.url).scheme not in ("http", "https"):
        p.error("--url must be http or https")
    if not args.allow_remote and not is_local(args.url):
        p.error(f"{args.url} is not this machine; pass --allow-remote to use it")
    formats = args.formats.split(",")
    if not set(formats) <= {"openui", "jsx"}:
        p.error("--formats takes openui, jsx or both")

    with open(args.library, encoding="utf-8") as f:
        spec = json.load(f)
    try:
        server = Server(args.url, args.model, args)
        out = open(args.out, "w", encoding="utf-8") if args.out else None
        try:
            results = {
                f: run(Genui(), server, f, spec, PROMPTS[: args.prompts], args, out)
                for f in formats
            }
        finally:
            if out:
                out.close()
    except (urllib.error.URLError, TimeoutError) as e:
        sys.exit(f"{args.url}: {e}")

    print(f"model {server.model}, temperature {args.temperature}, {args.seeds} seeds")
    print("format   replies  clean  after repair  interactive  prompt tokens  reply tokens  seconds")
    for name, rows in results.items():
        n = len(rows) or 1

        def rate(key):
            return f"{100 * sum(1 for r in rows if r[key]) / n:.0f}%"

        def mean(key):
            return sum(r[key] for r in rows) / n

        live = sum(1 for r in rows if (r.get("second") or r["first"])["interactive"])
        print(
            f"{name:7} {len(rows):8} {rate('clean'):>6} {rate('clean_after'):>13}"
            f" {100 * live / n:>11.0f}% {mean('prompt_tokens'):>14.0f}"
            f" {mean('tokens'):>13.0f} {mean('seconds'):>8.1f}"
        )


if __name__ == "__main__":
    main()
