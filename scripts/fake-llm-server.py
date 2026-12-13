#!/usr/bin/env python3
"""A fake LLM server for tests only: it backs `scripts/test-dev-keys.sh`, the manual check that
the dev proxy adds the keychain key. No app build points at it any more (the app's local fake
provider is gone; app runs and QA use live AI through the dev proxy).

It speaks two wire formats on 127.0.0.1:8819 (CORS open, so the web build can call it):
  POST /anthropic/v1/messages   Anthropic Messages  (the "Local fake server" > fake-anthropic model)
  POST /v1/chat/completions     OpenAI chat         (the "Local fake server" > fake-openai-compatible model)

Every reply is a canned critique in the reader's JSON schema, with quotes copied verbatim from the
blocks the request asks to be reviewed (the reader drops a note whose quote is not in the text).
Usage includes cache tokens: the first request writes the prompt cache, later ones read it.
No key is checked beyond being present. Nothing here calls out to the network.

  python3 scripts/fake-llm-server.py [--port 8819]
"""
import argparse
import json
import os
import re
import subprocess
import sys
import threading
import time
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

KINDS = [
    ("counterpoint", "", "Many quotas trace back to old survey data", "Parking minimums often come from trip-generation surveys of suburban sites. Would the same numbers hold in a walkable district?"),
    ("assumption", "", "This holds only if costs stay private", "The claim assumes the people who bear the cost are the ones who decide. If neighbours pay instead, does it still follow?"),
    ("fallacy", "hasty_generalisation", "One town is not every town", "The step from the cases named to 'everyone' is wider than the evidence. How many places did you check?"),
    ("question", "", "What would change your mind?", "What would you expect to see if this were false?"),
    ("steelman", "", "Strongest case against this", "A careful opponent would say the quota protects shared street space and prevents spillover. Does that deserve a reply?"),
]

LOCK = threading.Lock()
STATE = {"calls": 0}


def message_texts(body):
    """Every text part of the request, joined (system first)."""
    parts = []
    system = body.get("system")
    if isinstance(system, str):
        parts.append(system)
    elif isinstance(system, list):
        parts += [p.get("text", "") for p in system if isinstance(p, dict)]
    for m in body.get("messages", []):
        c = m.get("content")
        if isinstance(c, str):
            parts.append(c)
        elif isinstance(c, list):
            parts += [p.get("text", "") for p in c if isinstance(p, dict)]
    return "\n".join(parts)


def critique(text):
    """A canned critique of the blocks under <review>, with verbatim quotes."""
    review_ids = re.findall(r'<review block_id="([^"]+)"', text)
    paras = {m.group(1): m.group(2) for m in re.finditer(r'<p id="([^"]+)">\n(.*?)\n</p>', text, re.S)}
    notes = []
    for i, bid in enumerate(review_ids[:6]):
        para = paras.get(bid, "")
        words = list(re.finditer(r"\S+", para))
        if len(words) < 6:
            continue
        # a quote of up to 12 words from the middle of the block, copied exactly as written
        first = min(2, len(words) - 6)
        last = min(first + 11, len(words) - 1)
        quote = para[words[first].start():words[last].end()]
        kind, fallacy, title, body = KINDS[i % len(KINDS)]
        notes.append({
            "block_id": bid, "quote": quote, "kind": kind, "fallacy_name": fallacy,
            "severity": "moderate", "confidence": "high", "title": title, "body": body,
            "question_for_author": "", "sources": [],
        })
    return {"annotations": notes, "nothing_to_flag": not notes}


def usage_numbers():
    """First call writes the cache, later calls read it."""
    with LOCK:
        STATE["calls"] += 1
        first = STATE["calls"] == 1
    return {"fresh": 240, "read": 0 if first else 1800, "write": 1800 if first else 0, "out": 190}


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"

    def log_message(self, fmt, *args):
        sys.stderr.write("fake-llm: " + (fmt % args) + "\n")

    def cors(self):
        self.send_header("Access-Control-Allow-Origin", "*")
        self.send_header("Access-Control-Allow-Headers", self.headers.get("Access-Control-Request-Headers", "*"))
        self.send_header("Access-Control-Allow-Methods", "POST, OPTIONS")
        self.send_header("Access-Control-Max-Age", "600")

    def reply(self, status, obj):
        data = json.dumps(obj).encode()
        self.send_response(status)
        self.cors()
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_OPTIONS(self):
        self.send_response(204)
        self.cors()
        self.send_header("Content-Length", "0")
        self.end_headers()

    def do_POST(self):
        length = int(self.headers.get("Content-Length", "0") or 0)
        try:
            body = json.loads(self.rfile.read(length) or b"{}")
        except ValueError:
            return self.reply(400, {"error": {"message": "bad json"}})
        if not (self.headers.get("x-api-key") or self.headers.get("Authorization")):
            return self.reply(401, {"type": "error", "error": {"type": "authentication_error", "message": "no key"}})
        text = json.dumps(critique(message_texts(body)))
        u = usage_numbers()
        time.sleep(0.4)  # so "reading..." is visible
        path = self.path.split("?")[0]
        if path.endswith("/messages"):
            self.reply(200, {
                "id": "msg_fake", "type": "message", "role": "assistant", "model": body.get("model", "fake"),
                "content": [{"type": "text", "text": text}], "stop_reason": "end_turn", "stop_sequence": None,
                "usage": {"input_tokens": u["fresh"], "output_tokens": u["out"],
                          "cache_creation_input_tokens": u["write"], "cache_read_input_tokens": u["read"]},
            })
        elif path.endswith("/chat/completions"):
            self.reply(200, {
                "id": "chatcmpl-fake", "object": "chat.completion", "created": int(time.time()), "model": body.get("model", "fake"),
                "choices": [{"index": 0, "message": {"role": "assistant", "content": text}, "finish_reason": "stop"}],
                "usage": {"prompt_tokens": u["fresh"] + u["read"] + u["write"], "completion_tokens": u["out"],
                          "total_tokens": u["fresh"] + u["read"] + u["write"] + u["out"],
                          "prompt_tokens_details": {"cached_tokens": u["read"], "cache_write_tokens": u["write"]}},
            })
        else:
            self.reply(404, {"error": {"message": "unknown path " + path}})


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("--port", type=int, default=8819)
    args = ap.parse_args()
    # Port guard (docs/development/ports.md): fail fast if taken, or AUTO_PORT=1 picks the next free one.
    guard = subprocess.run([os.path.join(os.path.dirname(os.path.abspath(__file__)), "port-check.sh"), str(args.port), "fake-llm"],
                           stdout=subprocess.PIPE, text=True)
    if guard.returncode != 0:
        sys.exit(guard.returncode)
    args.port = int(guard.stdout.strip())
    srv = ThreadingHTTPServer(("127.0.0.1", args.port), Handler)
    sys.stderr.write("fake-llm: listening on http://127.0.0.1:%d\n" % args.port)
    srv.serve_forever()


if __name__ == "__main__":
    main()
