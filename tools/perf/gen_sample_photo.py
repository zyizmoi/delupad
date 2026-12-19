#!/usr/bin/env python3
"""Writes the synthetic 2000 x 400 picture the perf and harness tooling uses as a stand-in for a photo.

The picture is made from arithmetic only (a sky-to-ground gradient, a few soft discs and low, seeded noise so the JPEG
has real texture to decode), so it carries no rights of anyone. The tools read tools/perf/sample-photo.jpg, which was
made from this script's PNG:

    python3 tools/perf/gen_sample_photo.py target/sample-photo.png
    sips -s format jpeg -s formatOptions 70 target/sample-photo.png --out tools/perf/sample-photo.jpg
    jpegtran -copy none -optimize -outfile tools/perf/sample-photo.jpg tools/perf/sample-photo.jpg   # drops the metadata
    cp tools/perf/sample-photo.jpg tools/harness/npe_lib/photo.jpg

Standard library only; the output is the same bytes on every run.
"""
import struct
import sys
import zlib

W, H = 2000, 400
DISCS = [(320, 150, 120, (250, 214, 120)), (1180, 220, 170, (92, 150, 120)), (1650, 120, 90, (236, 236, 244))]


def pixel(x, y, noise):
    t = y / (H - 1)
    r, g, b = 70 + 120 * t, 130 + 60 * t, 200 - 110 * t
    for cx, cy, rad, (dr, dg, db) in DISCS:
        d2 = (x - cx) ** 2 + (y - cy) ** 2
        if d2 < rad * rad:
            k = 1 - (d2 / (rad * rad)) ** 0.5
            r, g, b = r + (dr - r) * k, g + (dg - g) * k, b + (db - b) * k
    return tuple(max(0, min(255, int(c + noise))) for c in (r, g, b))


def png(path):
    seed = 1
    rows = bytearray()
    for y in range(H):
        rows.append(0)
        for x in range(W):
            seed = (seed * 1103515245 + 12345) & 0x7FFFFFFF
            rows.extend(pixel(x, y, (seed >> 16) % 7 - 3))

    def chunk(kind, data):
        body = kind + data
        return struct.pack(">I", len(data)) + body + struct.pack(">I", zlib.crc32(body))

    with open(path, "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n")
        f.write(chunk(b"IHDR", struct.pack(">IIBBBBB", W, H, 8, 2, 0, 0, 0)))
        f.write(chunk(b"IDAT", zlib.compress(bytes(rows), 9)))
        f.write(chunk(b"IEND", b""))


if __name__ == "__main__":
    if len(sys.argv) != 2:
        sys.exit("usage: gen_sample_photo.py OUT.png")
    png(sys.argv[1])
