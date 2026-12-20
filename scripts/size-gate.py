#!/usr/bin/env python3
"""Size gates: fail when a build is over its budget (.config/budgets.json, CONSTITUTION.md Article 1).

  scripts/size-gate.py web DIR            release web build: folder, first load, wasm, compressed folder
  scripts/size-gate.py apk FILE           Android release APK
  scripts/size-gate.py apk-payload FILE   dead space inside an APK (file at most 1.3 times its payload)
  scripts/size-gate.py macos --app Delupad.app [--dmg FILE]
  add --json FILE to write the numbers; --budgets FILE to use another budget file.
  scripts/size-gate.py binary FILE        macOS release binary (target/release/delu-pad)
  scripts/size-gate.py wasm FILE          FAST (no wasm-opt) wasm from the app-web CI step

Sizes are decimal bytes. Exit status: 0 every gate passed, 1 a gate failed, 2 bad input.
Compressed size uses brotli -q 11 when brotli is installed, else gzip -9 (both are reported).
"""
import argparse
import gzip
import json
import os
import shutil
import subprocess
import sys
import zipfile

HERE = os.path.dirname(os.path.abspath(__file__))
BUDGETS = os.path.join(HERE, "..", ".config", "budgets.json")
# An APK over this share of its own compressed entries keeps dead space (CONSTITUTION Article 1:
# a guardrail against accidental growth, not a byte budget).
APK_PAYLOAD_MAX_PERCENT = 130


def die(message):
    print(message, file=sys.stderr)
    sys.exit(2)


def fsize(path):
    return os.path.getsize(path)


def tree_size(root):
    total = 0
    for base, _dirs, files in os.walk(root):
        for name in files:
            p = os.path.join(base, name)
            if not os.path.islink(p):
                total += fsize(p)
    return total


def compressed(path, tool):
    data = open(path, "rb").read()
    if tool == "brotli":
        return len(subprocess.run(["brotli", "-q", "11", "-c"], input=data, capture_output=True, check=True).stdout)
    return len(gzip.compress(data, 9))


def first_load(root):
    """What index.html fetches at start: the script, the wasm, the library, the tab icon (its first
    icon link) and the web manifest."""
    files = ["delu_pad.js", "delu_pad_bg.wasm", "libraries/delu-demo.qmdb", "icons/favicon.svg", "manifest.webmanifest"]
    missing = [f for f in files if not os.path.isfile(os.path.join(root, f))]
    if missing:
        die("size-gate: first-load files missing: " + ", ".join(missing))
    return files


def web(root):
    if not os.path.isfile(os.path.join(root, "delu_pad_bg.wasm")):
        die(f"size-gate: {root} has no delu_pad_bg.wasm (a release web build is needed)")
    files = [os.path.join(b, n) for b, _d, ns in os.walk(root) for n in ns]
    tool = "brotli" if shutil.which("brotli") else "gzip"
    loads = first_load(root)
    out = {
        "web.folder_raw": sum(fsize(f) for f in files),
        "web.first_load_raw": sum(fsize(os.path.join(root, f)) for f in loads),
        "web.wasm_raw": fsize(os.path.join(root, "delu_pad_bg.wasm")),
        "web.folder_compressed": sum(compressed(f, tool) for f in files),
    }
    out["_compressed_with"] = tool
    out["_first_load_files"] = loads
    return out


def apk_payload(path):
    """An APK against the sum of its compressed entries.

    A compact APK is its payload plus the central directory, the APK signing block and a few bytes
    of local headers. zipflinger's incremental packaging keeps the space of a replaced entry as
    virtual local headers (ZipArchive.fillFreeLocation) instead of compacting the archive, so an
    APK rebuilt over an older one can be nearly twice its payload with no new content: the personal
    debug APK was 130,179,422 bytes for 66,945,695 bytes of entries on 6 Dec 2026.
    """
    with zipfile.ZipFile(path) as z:
        payload = sum(entry.compress_size for entry in z.infolist())
    size = fsize(path)
    if payload == 0:
        die(f"size-gate: {path} has no entries")
    percent = size * 100 // payload
    return size, payload, percent


def verdicts(measured, budgets):
    """Rows for the table, whether a gate failed, and the budget-file errors.

    A key absent from the budget file, or a stated or measured budget with no max, is an error
    (exit 2): the gate would otherwise pass having checked nothing. Only a proposed budget may
    leave its max unset, and it shows as "no budget yet"."""
    rows, failed, errors = [], False, []
    for key, value in measured.items():
        if key.startswith("_"):
            continue
        b = budgets.get(key)
        if not isinstance(b, dict):
            errors.append(f"size-gate: {key} has no entry in the budget file")
            rows.append((key, value, None, "NO BUDGET", "-"))
            continue
        limit = b.get("max")
        status = b.get("status", "-")
        if limit is None:
            if status != "proposed":
                errors.append(f"size-gate: {key} is {status} but has no max")
                rows.append((key, value, None, "NO MAX", status))
            else:
                rows.append((key, value, None, "no budget yet", status))
            continue
        over = value > limit
        failed |= over
        rows.append((key, value, limit, "OVER" if over else "ok", status))
    return rows, failed, errors


def main():
    ap = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = ap.add_subparsers(dest="kind", required=True)
    sub.add_parser("web").add_argument("dir")
    sub.add_parser("binary").add_argument("file")
    sub.add_parser("wasm").add_argument("file")
    sub.add_parser("apk").add_argument("file")
    sub.add_parser("apk-payload").add_argument("file")
    m = sub.add_parser("macos")
    m.add_argument("--app", required=True)
    m.add_argument("--dmg")
    for p in sub.choices.values():
        p.add_argument("--json")
        p.add_argument("--budgets", default=BUDGETS)
    a = ap.parse_args()
    budgets = json.load(open(a.budgets))
    try:
        if a.kind == "web":
            measured = web(a.dir)
        elif a.kind == "binary":
            measured = {"macos.binary": fsize(a.file)}
        elif a.kind == "wasm":
            measured = {"web.wasm_fast_raw": fsize(a.file)}
        elif a.kind == "apk":
            measured = {"android.apk": fsize(a.file)}
        elif a.kind == "apk-payload":
            size, payload, percent = apk_payload(a.file)
            ok = percent <= APK_PAYLOAD_MAX_PERCENT
            print(
                f"apk file {size:,} bytes, payload {payload:,} bytes "
                f"({percent} % of payload, max {APK_PAYLOAD_MAX_PERCENT} %)"
            )
            if a.json:
                measured = {
                    "android.apk_file": size,
                    "android.apk_payload": payload,
                    "android.apk_payload_percent": percent,
                }
                with open(a.json, "w") as fh:
                    json.dump({"measured": measured, "failed": not ok}, fh, indent=2, sort_keys=True)
                    fh.write("\n")
            if not ok:
                print(
                    "size-gate: the APK is over 1.3 times its payload: it keeps dead space from "
                    "incremental packaging; remove the previous APK output and build again",
                    file=sys.stderr,
                )
                return 1
            return 0
        else:
            measured = {"macos.app": tree_size(a.app)}
            if a.dmg:
                measured["macos.dmg"] = fsize(a.dmg)
    except OSError as e:
        print(f"size-gate: {e}", file=sys.stderr)
        return 2
    rows, failed, errors = verdicts(measured, budgets)
    print(f"{'gate':24} {'bytes':>13} {'max':>13}  {'status':9} verdict")
    for key, value, limit, verdict, status in rows:
        print(f"{key:24} {value:13,} {'-' if limit is None else format(limit, ',d'):>13}  {status:9} {verdict}")
    if "_compressed_with" in measured:
        print("compressed with " + measured["_compressed_with"])
    if a.json:
        with open(a.json, "w") as fh:
            json.dump({"measured": measured, "failed": failed}, fh, indent=2, sort_keys=True)
            fh.write("\n")
    if errors:
        for e in errors:
            print(e, file=sys.stderr)
        return 2
    if failed:
        print("size-gate: a budget is over (.config/budgets.json, CONSTITUTION.md)", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
