"""The pinned Perfetto trace_processor_shell, verified by SHA-256 before it ever runs.

Shared by android_energy_probe.py and android_frames_probe.py. The digests come from Perfetto's
own prebuilt manifest for the pinned release (python/perfetto/prebuilts/manifests/
trace_processor_shell.py at the "Roll prebuilts to v59.1" commit). A download, the repo-local
copy under target/tools and the old ~/.cache copy are all checked against them; a copy that does
not match is never made executable or run.
"""
import hashlib
import os
import platform
import shutil
import subprocess
import sys
import urllib.request
from pathlib import Path

VERSION = "v59.1"

SHA256 = {
    "mac-amd64": "df38039845244c353c399994748599345cf08f740491b5832e7feb9a4dbcc476",
    "mac-arm64": "8488edbefadfc4be152cda1d42d9bfcede8b47638295eb85eb3bad8cd148fdf4",
    "linux-amd64": "2434129a3af4dc9e2034a476f7b76447b490975213e301769310d3bd0d5d6458",
    "linux-arm64": "a08e4836171c87be3ba5834eef3489aa8803476d35f292ed7feaccae252747d0",
}


def platform_key():
    machine = platform.machine().lower()
    osname = {"darwin": "mac", "linux": "linux"}.get(platform.system().lower(), "mac")
    arch = "arm64" if machine in ("arm64", "aarch64") else "amd64"
    return f"{osname}-{arch}"


def sha256_of(path):
    h = hashlib.sha256()
    with open(path, "rb") as f:
        for chunk in iter(lambda: f.read(1 << 20), b""):
            h.update(chunk)
    return h.hexdigest()


def verified(path, want):
    return Path(path).is_file() and sha256_of(path) == want


def find(repo):
    """The trace processor to run.

    Order: $TRACE_PROCESSOR or a copy on PATH (the developer's own choice, used as given), then
    target/tools/trace_processor_shell and the old ~/.cache copy when their digest matches the
    pin, else a fresh download of the pinned build into target/tools, verified before it is
    made executable."""
    for cand in (os.environ.get("TRACE_PROCESSOR"), shutil.which("trace_processor_shell")):
        if cand and Path(cand).exists():
            return cand
    key = platform_key()
    want = SHA256.get(key)
    if want is None:
        sys.exit(f"trace_processor_shell: no pinned digest for {key}; set TRACE_PROCESSOR")
    local = Path(repo) / "target" / "tools" / "trace_processor_shell"
    if verified(local, want):
        return str(local)
    cache = Path.home() / ".cache" / "delu-pad" / "perfetto" / f"trace_processor_shell-{VERSION}"
    if verified(cache, want):
        return str(cache)
    url = (
        "https://commondatastorage.googleapis.com/perfetto-luci-artifacts/"
        f"{VERSION}/{key}/trace_processor_shell"
    )
    local.parent.mkdir(parents=True, exist_ok=True)
    part = local.with_name(local.name + ".part")
    part.unlink(missing_ok=True)
    print(f"trace_processor_shell: downloading pinned {VERSION} to {local}", file=sys.stderr)
    try:
        urllib.request.urlretrieve(url, part)
    except Exception:
        # Framework pythons without a CA bundle fail verify here; curl (the same pinned URL,
        # still a dev-only download, still checked below) is the fallback.
        subprocess.run(["curl", "-fsSL", "-o", str(part), url], check=True)
    got = sha256_of(part)
    if got != want:
        part.unlink(missing_ok=True)
        sys.exit(f"trace_processor_shell: downloaded {key} build has sha256 {got}, expected {want}; not running it")
    part.chmod(0o755)
    part.replace(local)
    return str(local)
