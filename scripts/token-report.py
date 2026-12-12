#!/usr/bin/env python3
"""Token report: cache hit rate, tokens per run and cost per run, with median and p95.

Input is one JSON line per model call, as `delu-evals --usage-out` writes it (the same fields a
per-run usage record in the app would carry): input, cache_read, cache_write, output, total_input
and cost_micro_usd. Cassettes feed it through the evals: `delu-evals --replay DIR --usage-out F`.

  scripts/token-report.py runs.jsonl [--baseline token-baseline.json] [--tolerance 0.05]
                          [--out report.json] [--write-baseline token-baseline.json]

Exit status: 0 ok, 1 a metric regressed past the tolerance, 2 bad input.
A regression is: tokens per run (median or p95) or cost per run (median or p95) up by more than
the tolerance, or the cache hit rate down by more than the tolerance (absolute, when the baseline
has cache data at all). The constitution budgets (Article 3) are printed beside the numbers; they
are advisory here because they are proposed, not yet binding.
"""
import argparse
import json
import sys

BUDGET_HIT_RATE = 0.80  # Article 3: prompt cache hit rate in a sustained writing session
BUDGET_P95_OVER_MEDIAN = 2.0  # Article 3: cost per reader run, p95 at most 2x the median


def percentile(values, q):
    """Linear interpolation between closest ranks (q in 0..100); None for no values."""
    if not values:
        return None
    ordered = sorted(values)
    pos = (len(ordered) - 1) * q / 100.0
    low = int(pos)
    high = min(low + 1, len(ordered) - 1)
    return ordered[low] + (ordered[high] - ordered[low]) * (pos - low)


def stats(values):
    return {"median": percentile(values, 50), "p95": percentile(values, 95)}


def load(paths):
    runs = []
    for path in paths:
        with open(path, encoding="utf-8") as fh:
            for n, line in enumerate(fh, 1):
                if not line.strip():
                    continue
                try:
                    runs.append(json.loads(line))
                except json.JSONDecodeError as e:
                    raise SystemExit(f"{path}:{n}: not JSON ({e})")
    if not runs:
        raise SystemExit("no usage records in " + ", ".join(paths))
    return runs


def summarise(runs):
    tokens = [r["total_input"] + r["output"] for r in runs]
    costs = [r["cost_micro_usd"] for r in runs if r.get("cost_micro_usd") is not None]
    read = sum(r["cache_read"] for r in runs)
    prompt = sum(r["total_input"] for r in runs)
    models = sorted({r.get("priced_as") or r.get("model") or "?" for r in runs})
    return {
        "runs": len(runs),
        "priced_as": models,
        "tokens_per_run": stats(tokens),
        "cost_micro_usd_per_run": stats(costs) if len(costs) == len(runs) else None,
        "cache_hit_rate": (read / prompt) if prompt else None,
        "has_cache_data": any(r["cache_read"] or r["cache_write"] for r in runs),
    }


def regressions(now, base, tol):
    found = []

    def rel(name, a, b):
        if a is not None and b:
            change = (a - b) / b
            if change > tol:
                found.append(f"{name}: {b:.6g} -> {a:.6g} (+{change * 100:.1f}%, tolerance {tol * 100:.1f}%)")

    for stat in ("median", "p95"):
        rel(f"tokens per run {stat}", now["tokens_per_run"][stat], base["tokens_per_run"][stat])
        if now["cost_micro_usd_per_run"] and base.get("cost_micro_usd_per_run"):
            rel(f"cost per run {stat}", now["cost_micro_usd_per_run"][stat], base["cost_micro_usd_per_run"][stat])
    if base.get("cost_micro_usd_per_run") and not now["cost_micro_usd_per_run"]:
        # The baseline was priced and this run is not: the cost check cannot run, which must not pass silently.
        found.append("cost per run: the baseline has cost data, this run has none (unpriced usage records)")
    if base.get("has_cache_data") and base.get("cache_hit_rate") is not None:
        hit = now["cache_hit_rate"] or 0.0
        if base["cache_hit_rate"] - hit > tol:
            found.append(f"cache hit rate: {base['cache_hit_rate']:.3f} -> {hit:.3f} (down more than {tol:.3f})")
    return found


def budgets(now):
    lines = []
    cost = now["cost_micro_usd_per_run"]
    if cost and cost["median"]:
        ratio = cost["p95"] / cost["median"]
        ok = ratio <= BUDGET_P95_OVER_MEDIAN
        lines.append(f"cost p95 / median = {ratio:.2f} (budget <= {BUDGET_P95_OVER_MEDIAN}, proposed): {'ok' if ok else 'OVER'}")
    if now["has_cache_data"]:
        ok = (now["cache_hit_rate"] or 0) >= BUDGET_HIT_RATE
        lines.append(f"cache hit rate = {(now['cache_hit_rate'] or 0) * 100:.1f}% (budget >= {BUDGET_HIT_RATE * 100:.0f}%, proposed): {'ok' if ok else 'UNDER'}")
    else:
        lines.append("cache hit rate: n/a (these records have no cache reads or writes, as with the mock)")
    return lines


def show(now):
    t, c = now["tokens_per_run"], now["cost_micro_usd_per_run"]
    print(f"runs: {now['runs']}   priced as: {', '.join(now['priced_as'])}")
    print(f"tokens per run   median {t['median']:.0f}   p95 {t['p95']:.0f}")
    if c:
        print(f"cost per run     median ${c['median'] / 1e6:.6f}   p95 ${c['p95'] / 1e6:.6f}")
    else:
        print("cost per run     n/a (a record has no price)")
    hit = now["cache_hit_rate"]
    print("cache hit rate   " + ("n/a" if hit is None else f"{hit * 100:.1f}%"))


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    ap.add_argument("runs", nargs="+", help="usage JSON lines (delu-evals --usage-out)")
    ap.add_argument("--baseline")
    ap.add_argument("--tolerance", type=float, default=0.05)
    ap.add_argument("--out")
    ap.add_argument("--write-baseline")
    a = ap.parse_args()
    if not 0 <= a.tolerance < 1:
        ap.error("--tolerance is a fraction, 0 to 1")
    try:
        now = summarise(load(a.runs))
    except KeyError as e:
        print(f"a record lacks the field {e}", file=sys.stderr)
        return 2
    except OSError as e:
        print(f"token report: {e}", file=sys.stderr)
        return 2
    show(now)
    notes = budgets(now)
    for n in notes:
        print("budget:", n)
    found = []
    if a.baseline:
        with open(a.baseline, encoding="utf-8") as fh:
            base = json.load(fh)
        found = regressions(now, base, a.tolerance)
    report = {"now": now, "budgets": notes, "regressions": found, "tolerance": a.tolerance}
    for path, body in ((a.out, report), (a.write_baseline, now)):
        if path:
            with open(path, "w", encoding="utf-8") as fh:
                json.dump(body, fh, indent=2, sort_keys=True)
                fh.write("\n")
    if found:
        print("\nRegressions against the baseline:", file=sys.stderr)
        for line in found:
            print("  " + line, file=sys.stderr)
        return 1
    print("token report: ok" + ("" if a.baseline else " (no baseline given)"))
    return 0


if __name__ == "__main__":
    sys.exit(main())
