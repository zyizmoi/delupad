#!/usr/bin/env python3
"""Check a mounted installer's .DS_Store against dmg-layout.env.

Usage: check-dmg-dsstore.py <mountpoint> <dmg-layout.env>

Prints one line per failed expectation and exits 1 if any failed; a corrupt
or incomplete .DS_Store fails with one plain error line. The background
alias fields are matched exactly (volume name, volume mountpoint,
volume-relative target path, carbon path, filename and folder name), never
by suffix, so a record pointing at another volume or path is refused.
"""

import os
import sys

sys.path.insert(0, os.path.join(os.path.dirname(os.path.abspath(__file__)), "dmgtools"))

from ds_store import DSStore  # noqa: E402
from mac_alias import Alias  # noqa: E402


def read_layout(path):
    layout = {}
    with open(path, encoding="utf-8") as fh:
        for line in fh:
            line = line.strip()
            if not line or line.startswith("#"):
                continue
            key, _, value = line.partition("=")
            layout[key.strip()] = value.strip().strip('"')
    return layout


def text(value):
    if isinstance(value, bytes):
        return value.decode("utf-8", "replace")
    return value


def main(argv):
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    mountpoint, layout_path = argv[1], argv[2]
    layout = read_layout(layout_path)
    failures = []

    def expect(what, got, want):
        if got != want:
            failures.append("%s: got %r, want %r" % (what, got, want))

    store_path = os.path.join(mountpoint, ".DS_Store")
    if not os.path.isfile(store_path):
        print("check-dmg: .DS_Store is missing", file=sys.stderr)
        return 1
    try:
        with DSStore.open(store_path, "r") as store:
            root = store["."]
            bwsp = root["bwsp"]
            icvp = root["icvp"]
            expect(
                "window bounds",
                bwsp.get("WindowBounds"),
                "{{%s, %s}, {%s, %s}}"
                % (
                    layout["DMG_WINDOW_X"],
                    layout["DMG_WINDOW_Y"],
                    layout["DMG_WINDOW_W"],
                    layout["DMG_WINDOW_H"],
                ),
            )
            expect("toolbar hidden", bwsp.get("ShowToolbar"), False)
            expect("status bar hidden", bwsp.get("ShowStatusBar"), False)
            expect("sidebar hidden", bwsp.get("ShowSidebar"), False)
            expect("icon size", icvp.get("iconSize"), float(layout["DMG_ICON_SIZE"]))
            expect("text size", icvp.get("textSize"), float(layout["DMG_TEXT_SIZE"]))
            expect("background type", icvp.get("backgroundType"), 2)
            alias_bytes = icvp.get("backgroundImageAlias")
            if not isinstance(alias_bytes, bytes):
                failures.append("background alias: missing or not bytes")
            else:
                alias = Alias.from_bytes(alias_bytes)
                volume = layout["DMG_VOLUME_NAME"]
                parts = layout["DMG_BG_PATH"].split("/")
                expect("background volume name", text(alias.volume.name), volume)
                expect(
                    "background volume mountpoint",
                    text(alias.volume.posix_path),
                    "/Volumes/" + volume,
                )
                expect(
                    "background target path",
                    text(alias.target.posix_path),
                    "/" + layout["DMG_BG_PATH"],
                )
                expect(
                    "background carbon path",
                    text(alias.target.carbon_path),
                    volume + ":" + ":\x00".join(parts),
                )
                expect("background filename", text(alias.target.filename), parts[-1])
                expect("background folder name", text(alias.target.folder_name), parts[-2])
            expect(
                "Delupad.app position",
                tuple(store["Delupad.app"]["Iloc"]),
                (int(layout["DMG_APP_X"]), int(layout["DMG_APP_Y"])),
            )
            expect(
                "Applications position",
                tuple(store["Applications"]["Iloc"]),
                (int(layout["DMG_APPS_X"]), int(layout["DMG_APPS_Y"])),
            )
    except Exception as exc:
        print(
            "check-dmg: .DS_Store is corrupt or incomplete (%s: %s)"
            % (type(exc).__name__, exc),
            file=sys.stderr,
        )
        return 1

    if failures:
        for failure in failures:
            print("check-dmg: .DS_Store: " + failure, file=sys.stderr)
        return 1
    print("check-dmg: .DS_Store matches the layout (window, icons, background)")
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
