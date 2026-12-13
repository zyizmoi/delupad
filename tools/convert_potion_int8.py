#!/usr/bin/env python3
"""Convert minishlab/potion-base-8M f32 safetensors to per-row symmetric int8.

Output: a safetensors file with an I8 `embeddings` tensor plus an F32
`scales` tensor (one scale per row), readable by delu-embed's StaticModel
on every platform including wasm32. The original f32 files stay the live
pinned download until the owner hosts these int8 files (see
docs/architecture/embeddings.md, "Switching the download pin to int8").

Usage: python3 tools/convert_potion_int8.py IN.safetensors OUT.safetensors
Needs numpy. Prints the new file size and SHA-256 (the future pin).
"""
import hashlib
import json
import struct
import sys

import numpy as np


def main() -> int:
    if len(sys.argv) != 3:
        print(__doc__)
        return 2
    src, dst = sys.argv[1], sys.argv[2]
    raw = open(src, "rb").read()
    hlen = struct.unpack("<Q", raw[:8])[0]
    header = json.loads(raw[8 : 8 + hlen])
    t = header["embeddings"]
    start = 8 + hlen + t["data_offsets"][0]
    end = 8 + hlen + t["data_offsets"][1]
    w = np.frombuffer(raw[start:end], dtype=np.float32).reshape(t["shape"])
    if t["dtype"] != "F32":
        print(f"expected F32 embeddings, got {t['dtype']}")
        return 1
    rows, dim = w.shape
    scales = (np.abs(w).max(axis=1) / 127.0).astype(np.float32)
    scales[scales == 0] = 1.0
    q = np.round(w / scales[:, None]).clip(-127, 127).astype(np.int8)
    qbytes = q.tobytes()
    sbytes = scales.tobytes()
    hdr = {
        "embeddings": {
            "dtype": "I8",
            "shape": [rows, dim],
            "data_offsets": [0, len(qbytes)],
        },
        "scales": {
            "dtype": "F32",
            "shape": [rows],
            "data_offsets": [len(qbytes), len(qbytes) + len(sbytes)],
        },
    }
    h = json.dumps(hdr, separators=(",", ":")).encode()
    # safetensors pads the header to 8-byte alignment with spaces.
    h += b" " * ((8 - len(h) % 8) % 8)
    out = struct.pack("<Q", len(h)) + h + qbytes + sbytes
    with open(dst, "wb") as f:
        f.write(out)
    print(f"{dst}: {len(out)} bytes rows={rows} dim={dim}")
    print(f"sha256 {hashlib.sha256(out).hexdigest()}")
    return 0


if __name__ == "__main__":
    raise SystemExit(main())
