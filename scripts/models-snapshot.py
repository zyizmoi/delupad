#!/usr/bin/env python3
"""Refresh the bundled models.dev snapshot for the model picker.

Fetches https://models.dev/api.json (dev time only; the app never fetches it --
see docs/architecture/network.md) and writes the trimmed catalogue the app
embeds: crates/delu-ai/src/models-dev-snapshot.json

Only the providers Delupad offers keep models, and only the fields the picker
and the price table need: id, name, prices in micro-dollars per million
tokens (the units of delu_ai::ModelPrice), and the context limit. Deprecated
models are skipped; cloud models with no price are skipped (the daily cap
could not count them). OpenRouter and the Vercel gateway are capped: the
vendors the picker already names first, then the rest by id.

Usage: python3 scripts/models-snapshot.py [--from api.json] [--out path]
"""

import argparse
import json
import sys
import urllib.request

SOURCE_URL = "https://models.dev/api.json"
DEFAULT_OUT = "crates/delu-ai/src/models-dev-snapshot.json"

# models.dev provider id -> the key delu-ai's catalogue uses (ProviderKind).
PROVIDERS = {
    "anthropic": "anthropic",
    "openai": "openai",
    "google": "google",
    "openrouter": "openrouter",
    "opencode-go": "opencode-go",
    "vercel": "vercel-ai-gateway",
    "lmstudio": "lmstudio",
}

# Free local models keep their zero prices; cloud models without a price go.
FREE_OK = {"lmstudio"}

# Per-provider caps for the two aggregators (the picker shows a short list).
CAPS = {"openrouter": 60, "vercel-ai-gateway": 60}

# Vendors first on the aggregators: the ones the curated picker lists name.
VENDOR_PREFIXES = (
    "anthropic/",
    "openai/",
    "google/",
    "deepseek/",
    "meta-llama/",
    "mistralai/",
    "qwen/",
    "x-ai/",
    "cohere/",
    "moonshotai/",
    "z-ai/",
)


def micro(dollars):
    """Dollars per million tokens -> micro-dollars per million tokens."""
    if dollars is None:
        return None
    return int(round(float(dollars) * 1_000_000))


def trim_provider(models, key):
    priced = []
    for model in models.values():
        if model.get("status") in ("deprecated", "hidden"):
            continue
        cost = model.get("cost") or {}
        price_in = micro(cost.get("input"))
        price_out = micro(cost.get("output"))
        # An OpenCode Go id ending in `-free` costs 0 by name: the free
        # tier's ids are kept at $0 even when models.dev carries no price
        # for them (which otherwise dropped every free Go model from the
        # picker, subq-savant-1.4-free included).
        go_free = key == "opencode-go" and model["id"].endswith("-free")
        if go_free:
            price_in = price_in or 0
            price_out = price_out or 0
        if key not in FREE_OK and not go_free and (not price_in or not price_out):
            continue
        entry = {"id": model["id"], "name": model.get("name") or model["id"]}
        if price_in is not None:
            entry["input"] = price_in
        if price_out is not None:
            entry["output"] = price_out
        for src, dst in (
            ("cache_read", "cache_read"),
            ("cache_write", "cache_write"),
        ):
            value = micro(cost.get(src))
            if value:
                entry[dst] = value
        context = (model.get("limit") or {}).get("context")
        if context:
            entry["context"] = int(context)
        priced.append(entry)

    cap = CAPS.get(key)
    if cap and len(priced) > cap:
        def rank(entry):
            for i, prefix in enumerate(VENDOR_PREFIXES):
                if entry["id"].startswith(prefix):
                    return (i, entry["id"])
            return (len(VENDOR_PREFIXES), entry["id"])

        priced.sort(key=rank)
        priced = priced[:cap]
    priced.sort(key=lambda e: e["id"])
    return priced


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--from", dest="source_file", help="read api.json from this file instead of fetching")
    parser.add_argument("--out", default=DEFAULT_OUT)
    args = parser.parse_args()

    if args.source_file:
        with open(args.source_file, encoding="utf-8") as f:
            data = json.load(f)
    else:
        with urllib.request.urlopen(SOURCE_URL, timeout=60) as response:
            data = json.load(response)

    providers = {}
    for source_id, key in PROVIDERS.items():
        if source_id not in data:
            print(f"warning: models.dev has no {source_id}", file=sys.stderr)
            continue
        providers[key] = trim_provider(data[source_id].get("models", {}), key)

    snapshot = {"source": "models.dev", "providers": providers}
    text = json.dumps(snapshot, separators=(",", ":"), sort_keys=True) + "\n"
    with open(args.out, "w", encoding="utf-8") as f:
        f.write(text)
    counts = ", ".join(f"{k}={len(v)}" for k, v in sorted(providers.items()))
    print(f"wrote {args.out}: {len(text)} bytes ({counts})")


if __name__ == "__main__":
    main()
