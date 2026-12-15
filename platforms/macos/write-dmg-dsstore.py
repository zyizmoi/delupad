#!/usr/bin/env python3
"""Write the installer window's .DS_Store into a mounted disk image.

Usage: write-dmg-dsstore.py <mountpoint> <dmg-layout.env>

The record set follows dmgbuild (see dmgtools/README.md): bwsp/icvp for the
window and icon view, Iloc per file. The background alias is created for the
mounted background file, then its locating fields are set explicitly to a
Finder-made record's form (see dmgtools/README.md): volume mountpoint
/Volumes/<volume name>, the volume-relative target path, and the matching
carbon path and filename. No build-machine path reaches the image. The
volume creation date and catalog ids still come from the mounted image
itself, exactly as Finder captures them for the volume it had open.
No Finder, no Apple Events, and no builder path in the shipped records.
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


def background_alias(mountpoint, layout):
    # Created for the real mounted file (volume creation date, catalog ids),
    # then the locating fields are set explicitly, so no build path survives:
    # volume mountpoint /Volumes/<name> (tag 19), volume-relative target path
    # (tag 18), carbon path (tag 2) and filename, as in a Finder-made record
    # (Saffsanity/sill FinderAlias.swift). Catalog ids are masked to 32 bits:
    # on APFS builders they exceed the field; on the HFS+ image they already fit.
    bg_path = os.path.join(mountpoint, layout["DMG_BG_PATH"])
    alias = Alias.for_file(bg_path)
    volume = layout["DMG_VOLUME_NAME"].encode("utf-8")
    parts = layout["DMG_BG_PATH"].split("/")
    alias.volume.name = volume
    alias.volume.posix_path = b"/Volumes/" + volume
    alias.target.posix_path = b"/" + layout["DMG_BG_PATH"].encode("utf-8")
    alias.target.carbon_path = volume + b":" + b":\x00".join(p.encode("utf-8") for p in parts)
    alias.target.filename = parts[-1].encode("utf-8")
    alias.target.folder_name = parts[-2].encode("utf-8")
    alias.target.cnid &= 0xFFFFFFFF
    alias.target.folder_cnid &= 0xFFFFFFFF
    alias.target.cnid_path = [c & 0xFFFFFFFF for c in alias.target.cnid_path]
    return alias.to_bytes()


def main(argv):
    if len(argv) != 3:
        print(__doc__, file=sys.stderr)
        return 2
    mountpoint, layout_path = argv[1], argv[2]
    layout = read_layout(layout_path)
    icon = float(layout["DMG_ICON_SIZE"])
    frame_w = int(layout["DMG_WINDOW_W"])
    frame_h = int(layout["DMG_WINDOW_H"])
    bwsp = {
        "ShowStatusBar": False,
        "WindowBounds": "{{%s, %s}, {%d, %d}}"
        % (layout["DMG_WINDOW_X"], layout["DMG_WINDOW_Y"], frame_w, frame_h),
        "ContainerShowSidebar": False,
        "PreviewPaneVisibility": False,
        "SidebarWidth": 0,
        "ShowTabView": False,
        "ShowToolbar": False,
        "ShowPathbar": False,
        "ShowSidebar": False,
    }
    icvp = {
        "viewOptionsVersion": 1,
        "backgroundType": 2,
        "backgroundImageAlias": background_alias(mountpoint, layout),
        "backgroundColorRed": 1.0,
        "backgroundColorGreen": 1.0,
        "backgroundColorBlue": 1.0,
        "gridOffsetX": 0.0,
        "gridOffsetY": 0.0,
        "gridSpacing": 100.0,
        "arrangeBy": "none",
        "showIconPreview": True,
        "showItemInfo": False,
        "labelOnBottom": True,
        "textSize": float(layout["DMG_TEXT_SIZE"]),
        "iconSize": icon,
        "scrollPositionX": 0.0,
        "scrollPositionY": 0.0,
    }
    store_path = os.path.join(mountpoint, ".DS_Store")
    with DSStore.open(store_path, "w+") as store:
        store["."]["vSrn"] = ("long", 1)
        store["."]["bwsp"] = bwsp
        store["."]["icvp"] = icvp
        store["."]["icvl"] = (b"type", b"icnv")
        store["Delupad.app"]["Iloc"] = (
            int(layout["DMG_APP_X"]),
            int(layout["DMG_APP_Y"]),
        )
        store["Applications"]["Iloc"] = (
            int(layout["DMG_APPS_X"]),
            int(layout["DMG_APPS_Y"]),
        )
    print(store_path)
    return 0


if __name__ == "__main__":
    raise SystemExit(main(sys.argv))
