#!/usr/bin/env python3
"""Delu usage lines (`delu-usage {...}` on the app's stderr) for VM live runs.

  usage-report.py poll <app-log>        prints "<calls> <cost_micro_usd>"
  usage-report.py extract <app-log> <out.jsonl> <totals.txt>

Mock rows (model=mock) never count as calls: a silent fallback to the mock reads as
zero live calls, and the `mock` subcommand counts them so a guest guard can fail at once.
The spend guard (scripts/vm-test.sh): guests poll while the app runs and
stop it at 40 calls or about $0.50 estimated (500_000 micro-USD);
`extract` writes the per-call JSON rows and the printout totals the host
script audits.
"""
import json
import sys

PREFIX = "delu-usage "


def rows(path):
    out = []
    try:
        with open(path, errors="replace") as f:
            for line in f:
                if line.startswith(PREFIX):
                    try:
                        out.append(json.loads(line[len(PREFIX):]))
                    except ValueError:
                        pass
    except FileNotFoundError:
        pass
    return out


def mock_rows(rs):
    return [r for r in rs if r.get("model") == "mock"]


def totals(rs):
    real = [r for r in rs if r.get("model") != "mock"]
    calls = len(real)
    micro = sum(int(r.get("cost_micro_usd") or 0) for r in real)
    return calls, micro


def main():
    cmd = sys.argv[1]
    if cmd == "poll":
        calls, micro = totals(rows(sys.argv[2]))
        print(f"{calls} {micro}")
    elif cmd == "mock":
        print(len(mock_rows(rows(sys.argv[2]))))
    elif cmd == "extract":
        rs = rows(sys.argv[2])
        with open(sys.argv[3], "w") as f:
            for r in rs:
                f.write(json.dumps(r) + "\n")
        calls, micro = totals(rs)
        by_task = {}
        for r in rs:
            by_task[r.get("task", "?")] = by_task.get(r.get("task", "?"), 0) + 1
        with open(sys.argv[4], "w") as f:
            f.write(f"calls={calls} cost_micro_usd={micro} (${micro / 1e6:.4f})\n")
            f.write(f"mock_calls={len(mock_rows(rs))}\n")
            for task in sorted(by_task):
                f.write(f"task {task}: {by_task[task]}\n")
            for r in rs:
                f.write(
                    "call task={task} model={model} ms={ms} in={inp} "
                    "cache_read={cr} cache_write={cw} out={out} "
                    "reasoning={rea} cost_micro_usd={cost} error={err}\n".format(
                        task=r.get("task"), model=r.get("model"), ms=r.get("ms"),
                        inp=r.get("input"), cr=r.get("cache_read"),
                        cw=r.get("cache_write"), out=r.get("output"),
                        rea=r.get("reasoning"), cost=r.get("cost_micro_usd"),
                        err=r.get("error"),
                    )
                )
    else:
        print(f"usage-report: unknown command {cmd}", file=sys.stderr)
        return 2
    return 0


if __name__ == "__main__":
    sys.exit(main())
