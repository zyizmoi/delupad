// Workerd conformance client for the Delu Sync Worker adapter
// (slice-5 review C1: the slice 2 conformance scenarios, over HTTP,
// against the real Rust Worker in local workerd — no account, no
// deploy). Run via scripts/workerd-conformance.sh.
//
// Requests are signed exactly as a client would (canonical request per
// delu-crypt signing); blob bodies are opaque envelopes (kind byte at
// index 1) because the server never inspects beyond size/kind.

import { createHash, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import http from "node:http";

const PORT = Number(process.env.SYNC_PORT || 8841);
const BASE = `http://127.0.0.1:${PORT}`;
const ORIGIN = process.env.SYNC_ORIGIN || BASE;
const CREATION_SECRET = "slice5-test-secret";
const ALPHABET = "0123456789ABCDEFGHJKMNPQRSTVWXYZ";
function encode128(bytes) {
  let value = BigInt("0x" + Buffer.from(bytes).toString("hex"));
  let out = "";
  for (let i = 0; i < 26; i++) {
    out = ALPHABET[Number(value & 31n)] + out;
    value >>= 5n;
  }
  return out;
}

function b64url(buf) {
  return Buffer.from(buf).toString("base64url");
}

function sha256hex(buf) {
  return createHash("sha256").update(buf).digest("hex");
}

let nonceCounter = 0;
function freshNonce() {
  nonceCounter += 1;
  const bytes = Buffer.alloc(16);
  bytes.writeBigUInt64BE(BigInt(nonceCounter), 8);
  return bytes;
}

class Client {
  constructor() {
    const { publicKey, privateKey } = generateKeyPairSync("ed25519");
    this.privateKey = privateKey;
    const der = publicKey.export({ type: "spki", format: "der" });
    this.edPub = der.subarray(der.length - 32);
    this.xPub = randomBytes(32);
    this.fingerprint = b64url(createHash("sha256").update(this.edPub).digest().subarray(0, 16));
  }

  signed(method, path, body, extraHeaders = {}) {
    const nonce = freshNonce();
    const timestamp = String(Date.now());
    const bodyHash = sha256hex(body);
    const canonical = [
      "delu-sync-v1",
      method,
      ORIGIN,
      path,
      bodyHash,
      timestamp,
      b64url(nonce),
      this.fingerprint,
    ].join("\n");
    const signature = sign(null, Buffer.from(canonical), this.privateKey);
    return {
      "X-Delu-Device": this.fingerprint,
      "X-Delu-Timestamp": timestamp,
      "X-Delu-Nonce": b64url(nonce),
      "X-Delu-Signature": b64url(signature),
      ...extraHeaders,
    };
  }
}

let passed = 0;
let failed = 0;
function check(name, condition, detail = "") {
  if (condition) {
    passed += 1;
    console.log(`ok - ${name}`);
  } else {
    failed += 1;
    console.log(`FAIL - ${name} ${detail}`);
  }
}

async function call(method, path, { headers = {}, body = null } = {}) {
  const response = await fetch(BASE + path, { method, headers, body });
  const text = await response.text();
  let json = null;
  try {
    json = JSON.parse(text);
  } catch {}
  return { status: response.status, json, text, bytes: Buffer.from(text) };
}

function code(resp) {
  return resp.json?.error?.code ?? "";
}

const vaultId = encode128(randomBytes(16));
const blobId = encode128(randomBytes(16));
const otherBlobId = encode128(randomBytes(16));
const creator = new Client();
const device = new Client();

function envelope(payload) {
  return Buffer.concat([Buffer.from([0, 1]), Buffer.from(payload)]);
}

const createBody = Buffer.from(
  JSON.stringify({
    vault_id: vaultId,
    ed_pub: b64url(creator.edPub),
    x25519_pub: b64url(creator.xPub),
    slot: b64url(randomBytes(104)),
    enrol_pub: b64url(randomBytes(32)),
  }),
);
const vpath = (suffix) => `/v1/vaults/${vaultId}${suffix}`;

// Unknown route is answered by the entry, no object involved.
{
  const resp = await call("GET", "/nope");
  check("unknown route 404 not_found", resp.status === 404 && code(resp) === "not_found", JSON.stringify(resp));
}

// Lower-case vault id is refused by the entry (no second object).
{
  const resp = await call("GET", `/v1/vaults/${vaultId.toLowerCase()}/slot`);
  check("lowercase vault id refused", resp.status === 404 && code(resp) === "not_found", JSON.stringify(resp));
}

// Unknown vault slot: object answers vault_not_found (and writes nothing).
{
  const resp = await call("GET", vpath("/slot"));
  check("unknown vault slot 404", resp.status === 404 && code(resp) === "vault_not_found", JSON.stringify(resp));
}

// Creation gate: wrong secret refused.
{
  const headers = creator.signed("POST", "/v1/vaults", createBody, {
    "X-Delu-Creation-Secret": b64url(Buffer.from("wrong-secret")),
  });
  const resp = await call("POST", "/v1/vaults", { headers, body: createBody });
  check("create wrong gate secret 403", resp.status === 403 && code(resp) === "creation_closed", JSON.stringify(resp));
}

// Creation: right secret creates (the creator becomes the admin device).
{
  const headers = creator.signed("POST", "/v1/vaults", createBody, {
    "X-Delu-Creation-Secret": b64url(Buffer.from(CREATION_SECRET)),
  });
  const resp = await call("POST", "/v1/vaults", { headers, body: createBody });
  check("create vault 201", resp.status === 201, JSON.stringify(resp));
}

// Duplicate creation conflicts.
{
  const headers = creator.signed("POST", "/v1/vaults", createBody, {
    "X-Delu-Creation-Secret": b64url(Buffer.from(CREATION_SECRET)),
  });
  const resp = await call("POST", "/v1/vaults", { headers, body: createBody });
  check("create duplicate 409", resp.status === 409 && code(resp) === "vault_exists", JSON.stringify(resp));
}

// Slot is public to a vault-id holder.
{
  const resp = await call("GET", vpath("/slot"));
  check("slot fetch 200", resp.status === 200 && typeof resp.json?.slot === "string", JSON.stringify(resp));
}

// Unsigned call on a signed route: refused at the entry (401), no object.
{
  const resp = await call("GET", vpath("/changes?since=0"));
  check("unsigned changes 401", resp.status === 401 && code(resp) === "bad_signature", JSON.stringify(resp));
}

// Well-formed but invalid signature on blob PUT: core refuses, no bytes.
const sealed = envelope("note text");
{
  const headers = device.signed("PUT", vpath(`/blobs/${blobId}`), sealed);
  headers["X-Delu-Signature"] = b64url(Buffer.alloc(64, 9));
  const resp = await call("PUT", vpath(`/blobs/${blobId}`), { headers, body: sealed });
  check("bad-signature PUT 401", resp.status === 401, JSON.stringify(resp));
  const got = await call("GET", vpath(`/blobs/${blobId}`), {
    headers: creator.signed("GET", vpath(`/blobs/${blobId}`), Buffer.alloc(0)),
  });
  check("bad-signature PUT stored nothing", got.status === 404, JSON.stringify(got));
}

// Signed PUT round-trips through R2: 201 seq 1, re-PUT 200, conflict 409.
{
  const headers = creator.signed("PUT", vpath(`/blobs/${blobId}`), sealed);
  const resp = await call("PUT", vpath(`/blobs/${blobId}`), { headers, body: sealed });
  check("blob PUT 201 seq 1", resp.status === 201 && resp.json?.seq === 1, JSON.stringify(resp));
}
{
  const headers = creator.signed("PUT", vpath(`/blobs/${blobId}`), sealed);
  const resp = await call("PUT", vpath(`/blobs/${blobId}`), { headers, body: sealed });
  check("blob re-PUT 200 seq 1", resp.status === 200 && resp.json?.seq === 1, JSON.stringify(resp));
}
{
  const other = envelope("different");
  const headers = creator.signed("PUT", vpath(`/blobs/${blobId}`), other);
  const resp = await call("PUT", vpath(`/blobs/${blobId}`), { headers, body: other });
  check("blob conflict 409", resp.status === 409 && code(resp) === "blob_conflict", JSON.stringify(resp));
}

// Authorised GET streams the exact bytes back.
{
  const headers = creator.signed("GET", vpath(`/blobs/${blobId}`), Buffer.alloc(0));
  const resp = await call("GET", vpath(`/blobs/${blobId}`), { headers });
  check("blob GET round-trip", resp.status === 200 && resp.bytes.equals(sealed), JSON.stringify(resp.status));
}

// Unknown blob (authorised) answers not_found.
{
  const headers = creator.signed("GET", vpath(`/blobs/${otherBlobId}`), Buffer.alloc(0));
  const resp = await call("GET", vpath(`/blobs/${otherBlobId}`), { headers });
  check("unknown blob 404", resp.status === 404 && code(resp) === "not_found", JSON.stringify(resp));
}

// Change feed: one entry, cursor 1, no more.
{
  const path = vpath("/changes?since=0&limit=500");
  const headers = creator.signed("GET", path, Buffer.alloc(0));
  const resp = await call("GET", path, { headers });
  const changes = resp.json?.changes ?? [];
  check(
    "changes feed",
    resp.status === 200 &&
      changes.length === 1 &&
      changes[0].blob_id === blobId &&
      resp.json?.next_cursor === "1" &&
      resp.json?.has_more === false,
    JSON.stringify(resp.json),
  );
}

// Oversized body on the blob route is refused at the cap. (A real
// body: workerd dispatches fetch only for complete requests, so the
// counted-stream stop is what fires here.)
{
  const big = Buffer.alloc(17 * 1024 * 1024 + 1, 0x61);
  big[1] = 1;
  const headers = creator.signed("PUT", vpath(`/blobs/${otherBlobId}`), big);
  const resp = await call("PUT", vpath(`/blobs/${otherBlobId}`), { headers, body: big });
  check("oversized blob body 413", resp.status === 413 && code(resp) === "body_too_large", JSON.stringify(resp.status));
}

// Oversized control body (creation route, 64 KiB cap).
{
  const resp = await call("POST", "/v1/vaults", { body: Buffer.alloc(70 * 1024, 0x78) });
  check("oversized creation body 413", resp.status === 413 && code(resp) === "body_too_large", JSON.stringify(resp.status));
}

// Vault delete grace: DELETE -> slot 410 -> cancel -> slot 200.
{
  const headers = creator.signed("DELETE", vpath(""), Buffer.alloc(0));
  const resp = await call("DELETE", vpath(""), { headers });
  check("vault delete 200 deleting", resp.status === 200 && resp.json?.status === "deleting", JSON.stringify(resp));
}
{
  const resp = await call("GET", vpath("/slot"));
  check("slot while deleting 410", resp.status === 410 && code(resp) === "vault_deleting", JSON.stringify(resp));
}
{
  const headers = creator.signed("POST", vpath("/cancel-delete"), Buffer.alloc(0));
  const resp = await call("POST", vpath("/cancel-delete"), { headers });
  check("cancel delete 200 active", resp.status === 200 && resp.json?.status === "active", JSON.stringify(resp));
}
{
  const resp = await call("GET", vpath("/slot"));
  check("slot after cancel 200", resp.status === 200, JSON.stringify(resp.status));
}

console.log(`\nworkerd conformance: ${passed} passed, ${failed} failed`);
process.exit(failed === 0 ? 0 : 1);
