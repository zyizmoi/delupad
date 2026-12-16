"""The one launcher for every script under tools/ that starts the app.

A scripted run works on a copied library and must never open the owner's real
keychain or prompt for it, in any build profile: every launch through here
sets `DELU_IN_MEMORY_SECRETS=1` on the child (inherited values never weaken
it), refuses a binary built before the switch existed, and defaults to the
debug binary. A release binary is for a named speed measurement only: the
caller passes `allow_release=True` (a CLI flag such as `--release` /
`--release-ok`, set by the perf drivers) or `DELU_ALLOW_RELEASE_BINARY=1`.

`guard no-keychain-dev` holds every direct app launch under tools/, scripts/
and cicd/ to this helper.
"""

import os
import sys
from pathlib import Path

REPO = Path(__file__).resolve().parent.parent
SWITCH = b"DELU_IN_MEMORY_SECRETS"


def _is_release(binary: Path) -> bool:
    return "release" in binary.parts or "release" in binary.name


def bundle_exe(path) -> Path:
    """The executable for a bundle path (or the path itself): a `.app` bundle
    anywhere in the path maps to its `Contents/MacOS/delu-pad`, so packaged
    builds (tools/perf/launch) launch by the same rules as a bare binary."""
    parts = Path(path).expanduser().parts
    bundle_at = [i for i, part in enumerate(parts) if part.endswith(".app")]
    if bundle_at:
        # The last .app component: a bundle path may sit under a directory
        # whose name merely ends in .app; the innermost bundle is the app.
        return Path(*parts[: bundle_at[-1] + 1]) / "Contents" / "MacOS" / "delu-pad"
    return Path(path).expanduser()


def resolve_binary(explicit=None, allow_release: bool = False) -> Path:
    """The app binary to run: `explicit`, else $FDL_BIN, else the debug build.

    Refuses (before anything starts) a binary without the in-memory-secrets
    switch, and a release binary unless the caller acknowledged it with
    `allow_release` or `DELU_ALLOW_RELEASE_BINARY=1`.
    """
    chosen = explicit or os.environ.get("FDL_BIN") or str(REPO / "target" / "debug" / "delu-pad")
    binary = bundle_exe(chosen).resolve()
    if not binary.is_file():
        sys.exit(f"no app binary at {binary}: build it with `cargo build --features devtools -p delu-pad`")
    if SWITCH not in binary.read_bytes():
        sys.exit(f"{binary} has no in-memory secrets switch: rebuild it from this checkout")
    if _is_release(binary) and not (
        allow_release or os.environ.get("DELU_ALLOW_RELEASE_BINARY") == "1"
    ):
        sys.exit(
            f"{binary} is a release binary: pass the caller's release flag "
            "(--release / --release-ok) or set DELU_ALLOW_RELEASE_BINARY=1"
        )
    print(f"app binary: {binary} (DELU_IN_MEMORY_SECRETS=1)", file=sys.stderr)
    return binary


def app_env(base=None) -> dict:
    """The child environment: `base` (or the current environment) with the
    in-memory-secrets switch forced on, whatever was inherited."""
    env = dict(os.environ if base is None else base)
    env["DELU_IN_MEMORY_SECRETS"] = "1"
    return env
