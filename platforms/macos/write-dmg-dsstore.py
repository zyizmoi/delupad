#!/usr/bin/env python3
"""Write the installer window's .DS_Store into a mounted disk image.

Usage: write-dmg-dsstore.py <mountpoint> <dmg-layout.env>

The record set follows dmgbuild (see dmgtools/README.md): bwsp/icvp for the
window and icon view, Iloc per file. The background alias is created for the
mounted background file and retargeted at /Volumes/<volume name>, the name
the image carries when a user mounts it, whatever the build mountpoint was.
No Finder, no Apple Events: the same records on every run.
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
    # Created for the real mounted file (catalog ids, dates), then retargeted
    # at the volume name the image carries when mounted by the user. Catalog
    # ids are masked to 32 bits: on APFS builders they exceed the field, and
    # the volume plus path are what Finder resolves by.
    bg_path = os.path.join(mountpoint, layout["DMG_BG_PATH"])
    alias = Alias.for_file(bg_path)
    volume = layout["DMG_VOLUME_NAME"].encode("utf-8")
    alias.volume.name = volume
    parts = layout["DMG_BG_PATH"].split("/")
    alias.target.posix_path = b"/Volumes/" + volume + b"/" + layout["DMG_BG_PATH"].encode("utf-8")
    alias.target.carbon_path = volume + b":" + b":\x00".join(p.encode("utf-8") for p in parts)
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
