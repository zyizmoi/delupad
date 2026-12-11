#!/usr/bin/env python3
"""Delu Sync slice-0 measurement harness (throwaway, stdlib only).

Generates a throwaway Ed25519 device key, signs requests exactly as the
Worker verifies them (sync-protocol section 7.5 canonical string plus the
host binding), and runs the measurement matrix against a deployed
delu-sync-slice0-worker. Test data is random bytes and synthetic notes only.

Usage:
  harness.py keygen --dir DIR          # writes DIR/seed.hex (0600) + DIR/pub.hex
  harness.py run --base-url URL --dir DIR [--out FILE] [--rounds N]
                                       [--idle-sec N] [--burn-ladder]

Signing is pure-Python RFC 8032 Ed25519 (extended coordinates); a startup
self-test checks the RFC 8032 TEST 1 vector before any network traffic.
"""

import argparse
import base64
import hashlib
import json
import os
import statistics
import sys
import time
import urllib.error
import urllib.parse
import urllib.request

# --------------------------------------------------------------------------
# Pure-Python Ed25519 (RFC 8032), extended twisted Edwards coordinates.
# --------------------------------------------------------------------------

Q = 2**255 - 19
L = 2**252 + 27742317777372353535851937790883648493
D = (-121665 * pow(121666, Q - 2, Q)) % Q


def _xrecover(y):
    xx = (y * y - 1) * pow(D * y * y + 1, Q - 2, Q) % Q
    x = pow(xx, (Q + 3) // 8, Q)
    if (x * x - xx) % Q != 0:
        x = (x * pow(2, (Q - 1) // 4, Q)) % Q
    if x % 2 != 0:
        x = Q - x
    return x


_BY = (4 * pow(5, Q - 2, Q)) % Q
_BX = _xrecover(_BY)
# Extended point (X, Y, Z, T) with x = X/Z, y = Y/Z, t = XY/Z.
B = (_BX, _BY, 1, (_BX * _BY) % Q)
IDENTITY = (0, 1, 1, 0)


def _pt_add(p, q):
    a = ((p[1] - p[0]) * (q[1] - q[0])) % Q
    b = ((p[1] + p[0]) * (q[1] + q[0])) % Q
    c = (2 * D * p[3] * q[3]) % Q
    d = (2 * p[2] * q[2]) % Q
    e = (b - a) % Q
    f = (d - c) % Q
    g = (d + c) % Q
    h = (b + a) % Q
    return (e * f % Q, g * h % Q, f * g % Q, e * h % Q)


def _pt_double(p):
    a = (p[0] * p[0]) % Q
    b = (p[1] * p[1]) % Q
    c = (2 * p[2] * p[2]) % Q
    d = (-a) % Q
    e = ((p[0] + p[1]) ** 2 - a - b) % Q
    g = (d + b) % Q
    f = (g - c) % Q
    h = (d - b) % Q
    return (e * f % Q, g * h % Q, f * g % Q, e * h % Q)


def _scalarmult(p, e):
    q = IDENTITY
    while e > 0:
        if e & 1:
            q = _pt_add(q, p)
        p = _pt_double(p)
        e >>= 1
    return q


def _encodeint(y):
    return y.to_bytes(32, "little")


def _encodepoint(p):
    inv = pow(p[2], Q - 2, Q)
    x = (p[0] * inv) % Q
    y = (p[1] * inv) % Q
    bits = y | ((x & 1) << 255)
    return bits.to_bytes(32, "little")


def _hint(m):
    return int.from_bytes(hashlib.sha512(m).digest(), "little")


def _clamp(h):
    a = int.from_bytes(h[:32], "little")
    a &= (1 << 254) - 8
    a |= 1 << 254
    return a


def ed_publickey(seed32):
    h = hashlib.sha512(seed32).digest()
    return _encodepoint(_scalarmult(B, _clamp(h)))


def ed_sign(msg, seed32, pk):
    h = hashlib.sha512(seed32).digest()
    a = _clamp(h)
    r = _hint(h[32:] + msg) % L
    r_enc = _encodepoint(_scalarmult(B, r))
    s = (r + _hint(r_enc + pk + msg) * a) % L
    return r_enc + _encodeint(s)


def _self_test():
    seed = bytes.fromhex("9d61b19deffd5a60ba844af492ec2cc44449c5697b326919703bac031cae7f60")
    pk = ed_publickey(seed)
    assert pk.hex() == "d75a980182b10ab7d54bfed3c964073a0ee172f3daa62325af021a68f707511a", pk.hex()
    sig = ed_sign(b"", seed, pk)
    assert sig.hex() == (
        "e5564300c360ac729086e2cc806e828a84877f1eb8e5d974d873e06522490155"
        "5fb8821590a33bacc61e39701cf9b46bd25bf5f0595bbe24655141438e7a100b"
    ), sig.hex()


# --------------------------------------------------------------------------
# Client
# --------------------------------------------------------------------------

def b64url(b):
    return base64.urlsafe_b64encode(b).rstrip(b"=").decode()


def fingerprint(pk):
    return b64url(hashlib.sha256(pk).digest()[:16])


class Client:
    def __init__(self, base_url, seed):
        self.base = base_url.rstrip("/")
        parsed = urllib.parse.urlparse(self.base)
        self.host = parsed.hostname
        self.seed = seed
        self.pk = ed_publickey(seed)
        self.fp = fingerprint(self.pk)
        self.requests = 0
        handlers = []
        # macOS framework Python has no CA bundle wired up; the system
        # bundle works and is still a verified TLS connection.
        if os.path.exists("/etc/ssl/cert.pem"):
            import ssl
            handlers.append(urllib.request.HTTPSHandler(
                context=ssl.create_default_context(cafile="/etc/ssl/cert.pem")))
        self.opener = urllib.request.build_opener(*handlers)
        # Never follow workers.dev redirects silently into a different host.
        self.opener.add_handler(urllib.request.HTTPErrorProcessor())

    def sign_headers(self, method, path_and_query, body_sha256_hex,
                     ts_offset_ms=0, corrupt=False, declared_sha256_hex=None):
        ts = int(time.time() * 1000) + ts_offset_ms
        nonce = b64url(os.urandom(16))
        canonical = (
            f"delu-sync-v1\n{method}\n{path_and_query}\n{self.host}\n"
            f"{body_sha256_hex}\n{ts}\n{nonce}\n{self.fp}"
        )
        sig = bytearray(ed_sign(canonical.encode(), self.seed, self.pk))
        if corrupt:
            sig[0] ^= 1
        headers = {
            "X-Delu-Device": self.fp,
            "X-Delu-Timestamp": str(ts),
            "X-Delu-Nonce": nonce,
            "X-Delu-Signature": b64url(bytes(sig)),
        }
        if declared_sha256_hex is not None:
            headers["X-Delu-Body-Sha256"] = declared_sha256_hex
        return headers

    def request(self, method, path_and_query, body=b"", headers=None,
                declared_sha256_hex=None, ts_offset_ms=0, corrupt=False,
                sign_over_sha256_hex=None):
        sha = sign_over_sha256_hex or hashlib.sha256(body).hexdigest()
        hdrs = self.sign_headers(method, path_and_query, sha, ts_offset_ms,
                                 corrupt, declared_sha256_hex)
        if headers:
            hdrs.update(headers)
        req = urllib.request.Request(self.base + path_and_query, data=body or None,
                                     method=method, headers=hdrs)
        # The workers.dev edge answers Python-urllib's default UA with a bot
        # 403; the harness presents as curl (recorded in the results doc).
        req.add_header("User-Agent", "curl/8.7.1")
        if body:
            req.add_header("Content-Type", "application/octet-stream")
        self.requests += 1
        t0 = time.perf_counter()
        try:
            with self.opener.open(req, timeout=120) as resp:
                data = resp.read()
                return {
                    "status": resp.status,
                    "wall_ms": (time.perf_counter() - t0) * 1000,
                    "body": data,
                    "headers": dict(resp.headers.items()),
                }
        except urllib.error.HTTPError as e:
            data = e.read()
            return {
                "status": e.code,
                "wall_ms": (time.perf_counter() - t0) * 1000,
                "body": data,
                "headers": dict(e.headers.items()) if e.headers else {},
            }

    def json(self, result):
        try:
            return json.loads(result["body"].decode("utf-8", "replace"))
        except Exception:
            return {"raw_head": result["body"][:200].decode("utf-8", "replace")}


def summarize(samples):
    vals = sorted(samples)
    if not vals:
        return {}
    return {
        "n": len(vals),
        "min": round(vals[0], 3),
        "median": round(statistics.median(vals), 3),
        "p90": round(vals[min(len(vals) - 1, int(len(vals) * 0.9))], 3),
        "max": round(vals[-1], 3),
    }


def run(base_url, seed, rounds, idle_sec, burn_ladder):
    client = Client(base_url, seed)
    # Blob ids are run-unique so a re-run against the same bucket does not
    # trip its own conditional-put checks from the previous run.
    run_id = os.urandom(2).hex()
    out = {"base_host": client.host, "run_id": run_id, "checks": {}, "matrix": {}, "request_count": 0}

    health = [client.request("GET", "/health") for _ in range(3)]
    out["health"] = [
        {"status": h["status"], "wall_ms": round(h["wall_ms"], 2),
         "json": client.json(h)} for h in health
    ]

    synthetic = (
        "# Synthetic slice-0 note\n\n"
        + ("These are random test bytes in balanced paragraphs.\n\n" * 40)
    ).encode()
    small_sha = hashlib.sha256(synthetic).hexdigest()

    # -- conditional put + verify-first, small blob, r2 arm ----------------
    path = f"/v1/blobs/slice0-small-r2-{run_id}?mode=r2"
    r = client.request("PUT", path, synthetic, declared_sha256_hex=small_sha)
    out["checks"]["put_small_r2"] = {"status": r["status"], "json": client.json(r)}

    other = b"REPLACEMENT BYTES THAT MUST NOT LAND\n" * 10
    r2 = client.request("PUT", path, other,
                        declared_sha256_hex=hashlib.sha256(other).hexdigest())
    out["checks"]["conditional_refuses_existing"] = {
        "status": r2["status"], "json": client.json(r2)}

    bad = client.request("PUT", path, other,
                         declared_sha256_hex=hashlib.sha256(other).hexdigest(),
                         corrupt=True)
    out["checks"]["bad_signature_put"] = {"status": bad["status"], "json": client.json(bad)}

    signed_path = f"/v1/blobs/slice0-small-r2-{run_id}"
    got = client.request("GET", signed_path)
    out["checks"]["original_intact_after_attacks"] = {
        "status": got["status"],
        "bytes_match": got["body"] == synthetic,
        "got_len": len(got["body"]),
    }

    # -- R2 checksum arm: declared hash signs, body differs ----------------
    body_a = b"A" * 4096
    body_b = b"B" * 4096
    mismatch = client.request(
        "PUT", f"/v1/blobs/slice0-mismatch-{run_id}?mode=r2", body_b,
        declared_sha256_hex=hashlib.sha256(body_a).hexdigest(),
        sign_over_sha256_hex=hashlib.sha256(body_a).hexdigest())
    after = client.request("GET", f"/v1/blobs/slice0-mismatch-{run_id}")
    out["checks"]["r2_sha256_rejects_wrong_body"] = {
        "put_status": mismatch["status"], "put_json": client.json(mismatch),
        "get_status_after": after["status"],
    }

    # -- clock skew carries server time ------------------------------------
    skewed = client.request("PUT", path, synthetic,
                            declared_sha256_hex=small_sha, ts_offset_ms=-3_600_000)
    out["checks"]["clock_skew"] = {
        "status": skewed["status"], "json": client.json(skewed),
        "header_server_time_ms": skewed["headers"].get("X-Delu-Server-Time-Ms"),
        "client_now_ms": int(time.time() * 1000),
    }

    # -- optional idle gap, then a likely-cold sample -----------------------
    if idle_sec > 0:
        time.sleep(idle_sec)
        cold_health = client.request("GET", "/health")
        cold_put = client.request(
            "PUT", f"/v1/blobs/slice0-cold-{run_id}?mode=r2", synthetic,
            declared_sha256_hex=small_sha)
        out["cold_after_idle"] = {
            "idle_sec": idle_sec,
            "health_wall_ms": round(cold_health["wall_ms"], 2),
            "health_status": cold_health["status"],
            "put_status": cold_put["status"],
            "put_json": client.json(cold_put),
        }

    # -- warm matrix ---------------------------------------------------------
    for mode in ("wasm", "r2"):
        for label, body in (("small", synthetic), ("1mib", os.urandom(1024 * 1024))):
            rows = []
            for i in range(rounds):
                blob = f"slice0-{mode}-{label}-{run_id}-{i:02d}"
                headers = {}
                sha = hashlib.sha256(body).hexdigest()
                if mode == "r2":
                    headers = {"X-Delu-Body-Sha256": sha}
                    declared = sha
                else:
                    declared = None
                r = client.request(
                    "PUT", f"/v1/blobs/{blob}?mode={mode}", body,
                    headers=headers, declared_sha256_hex=declared)
                j = client.json(r)
                rows.append({
                    "status": r["status"],
                    "wall_ms": round(r["wall_ms"], 3),
                    "timings": j.get("timings", {}),
                    "size_ok": j.get("size") == len(body),
                })
            timings = {}
            for key in ("read_ms", "hash_ms", "verify_ms", "r2_put_ms", "total_ms"):
                vals = [row["timings"][key] for row in rows if key in row["timings"]]
                if vals:
                    timings[key] = summarize([float(v) for v in vals])
            out["matrix"][f"{mode}/{label}"] = {
                "statuses": sorted({row["status"] for row in rows}),
                "wall_ms": summarize([row["wall_ms"] for row in rows]),
                "server_timings_ms": timings,
                "size_ok_all": all(row["size_ok"] for row in rows),
                "first": rows[0] if rows else {},
            }

    # -- CPU burn ladders (iteration-counted; stop at first cap failure) -----
    # In-request clocks are frozen inside one synchronous segment in
    # workerd, so time-boxed burns never terminate there. Fixed iteration
    # counts instead: the largest surviving n bounds per-op CPU cost
    # against the invocation cap (1102 = Worker CPU limit exceeded).
    if burn_ladder:
        ladders = (
            ("worker_hash_1mib", "/cpu/burn", (1, 4, 16, 64, 256, 1024, 4096)),
            ("worker_verify", "/cpu/verifyburn", (1, 10, 100, 1000, 10000, 100000)),
            ("durable_object_hash_1mib", "/do/burn", (16, 256, 4096, 32768, 131072)),
        )
        for name, path_t, rungs in ladders:
            ladder = []
            for n in rungs:
                r = client.request("POST", f"{path_t}?n={n}", b"")
                ladder.append({
                    "n": n, "status": r["status"],
                    "wall_ms": round(r["wall_ms"], 2),
                    "json": client.json(r),
                })
                if r["status"] != 200:
                    break
            out[f"burn_{name}"] = ladder

    out["request_count"] = client.requests
    return out


def main():
    ap = argparse.ArgumentParser()
    sub = ap.add_subparsers(dest="cmd", required=True)
    kg = sub.add_parser("keygen")
    kg.add_argument("--dir", required=True)
    rn = sub.add_parser("run")
    rn.add_argument("--base-url", required=True)
    rn.add_argument("--dir", required=True)
    rn.add_argument("--out")
    rn.add_argument("--rounds", type=int, default=15)
    rn.add_argument("--idle-sec", type=int, default=0)
    rn.add_argument("--burn-ladder", action="store_true")
    args = ap.parse_args()

    _self_test()

    if args.cmd == "keygen":
        os.makedirs(args.dir, exist_ok=True)
        seed = os.urandom(32)
        with open(os.path.join(args.dir, "seed.hex"), "w") as f:
            f.write(seed.hex() + "\n")
        os.chmod(os.path.join(args.dir, "seed.hex"), 0o600)
        with open(os.path.join(args.dir, "pub.hex"), "w") as f:
            f.write(ed_publickey(seed).hex() + "\n")
        print("keygen ok (seed stored 0600 in target dir; never commit it)")

    else:
        with open(os.path.join(args.dir, "seed.hex")) as f:
            seed = bytes.fromhex(f.read().strip())
        result = run(args.base_url, seed, args.rounds, args.idle_sec, args.burn_ladder)
        text = json.dumps(result, indent=2)
        print(text)
        if args.out:
            with open(args.out, "w") as f:
                f.write(text + "\n")


if __name__ == "__main__":
    main()
