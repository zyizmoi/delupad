// Workerd conformance client for the Delu Sync Worker adapter
// (slice-5 review C1: the slice 2 conformance scenarios, over HTTP,
// against the real Rust Worker in local workerd — no account, no
// deploy). Run via scripts/workerd-conformance.sh.
//
// Requests are signed exactly as a client would (canonical request per
// delu-crypt signing); blob bodies are opaque envelopes (kind byte at
// index 1) because the server never inspects beyond size/kind.

import { Database } from "bun:sqlite";
import { createHash, createPrivateKey, createPublicKey, generateKeyPairSync, randomBytes, sign } from "node:crypto";
import { readdirSync, readFileSync, writeFileSync } from "node:fs";
import http from "node:http";

const PORT = Number(process.env.SYNC_PORT || 8841);
const BASE = `http://127.0.0.1:${PORT}`;
const ORIGIN = process.env.SYNC_ORIGIN || BASE;
// The script serves several secrets in turn: PHASE says what this run proves.
const PHASE = process.env.SYNC_PHASE || "main";
const CREATION_SECRET = process.env.SYNC_SECRET || "";
const STATE_FILE = process.env.SYNC_STATE_FILE || "";
const PERSIST_DIR = process.env.SYNC_PERSIST_DIR || "";
// What one phase leaves for the later ones.
const kept = {};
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
  // A new device, or one an earlier phase saved.
  constructor(saved = null) {
    const { publicKey, privateKey } = saved
      ? { privateKey: createPrivateKey(saved), publicKey: createPublicKey(saved) }
      : generateKeyPairSync("ed25519");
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

// Every answer names the server's version (sync-protocol.md §7.5): the
// entry's own refusals and the object's answers alike.
const unversioned = [];
const plainFetch = globalThis.fetch;
globalThis.fetch = async (url, options) => {
  const response = await plainFetch(url, options);
  if (response.headers.get("x-delu-sync-version") !== "1") {
    unversioned.push(`${response.status} ${url}`);
  }
  return response;
};

async function call(method, path, { headers = {}, body = null } = {}) {
  const response = await fetch(BASE + path, { method, headers, body });
  const text = await response.text();
  let json = null;
  try {
    json = JSON.parse(text);
  } catch {}
  return {
    status: response.status,
    json,
    text,
    bytes: Buffer.from(text),
    headers: response.headers,
  };
}

function code(resp) {
  return resp.json?.error?.code ?? "";
}

function finish() {
  check("every answer names the server's version", unversioned.length === 0, unversioned.join(", "));
  console.log(`\nworkerd conformance (${PHASE}): ${passed} passed, ${failed} failed`);
  process.exit(failed === 0 ? 0 : 1);
}

// A recovery challenge, fresh: two asked for in the same millisecond are one.
async function challengeOf(vault) {
  await new Promise((done) => setTimeout(done, 2));
  const issued = await call("GET", `/v1/vaults/${vault}/recovery-challenge`);
  const challenge = Buffer.from(issued.json?.challenge ?? "", "base64url");
  check("recovery challenge issued", issued.status === 200 && challenge.length === 32, JSON.stringify(issued.json));
  return { challenge, expires_at_ms: issued.json?.expires_at_ms };
}

// Recovers as `device` with the recovery key, keeping the devices in `keep`.
async function recover(vault, vaultBytes, recoveryKey, device, keep = []) {
  const { challenge, expires_at_ms } = await challengeOf(vault);
  const message = Buffer.concat([
    Buffer.from("delu-recover-v1"),
    vaultBytes,
    challenge,
    device.edPub,
    device.xPub,
    ...keep.map((kept) => Buffer.from(kept.fingerprint, "base64url")),
  ]);
  const body = Buffer.from(
    JSON.stringify({
      ed_pub: b64url(device.edPub),
      x25519_pub: b64url(device.xPub),
      keep: keep.map((kept) => kept.fingerprint),
      signature: b64url(sign(null, message, recoveryKey)),
      expires_at_ms,
    }),
  );
  const enrolled = await call("POST", `/v1/vaults/${vault}/devices/recovery`, { body });
  check("recover 201", enrolled.status === 201, JSON.stringify(enrolled.json));
  return body;
}

// Deletes with the recovery key.
async function keyDelete(vault, vaultBytes, recoveryKey) {
  const { challenge, expires_at_ms } = await challengeOf(vault);
  const message = Buffer.concat([Buffer.from("delu-recovery-delete-v1"), vaultBytes, challenge]);
  const body = Buffer.from(
    JSON.stringify({ signature: b64url(sign(null, message, recoveryKey)), expires_at_ms }),
  );
  return call("POST", `/v1/vaults/${vault}/recovery-delete`, { body });
}

// The vaults' own databases, as local workerd keeps them. Read only while the
// server is stopped.
function databaseOf(vault) {
  for (const entry of readdirSync(PERSIST_DIR, { recursive: true })) {
    if (!String(entry).endsWith(".sqlite")) continue;
    const db = new Database(`${PERSIST_DIR}/${entry}`);
    try {
      if (db.query("SELECT 1 FROM vaults WHERE vault_id = ?").get(vault)) return db;
    } catch {}
    db.close();
  }
  return null;
}

// How many rows of `table` a vault holds, for one blob or for all.
function rows(db, table, vault, blob) {
  const only = blob ? " AND blob_id = ?" : "";
  const args = blob ? [vault, blob] : [vault];
  return db.query(`SELECT COUNT(*) AS n FROM ${table} WHERE vault_id = ?${only}`).get(...args).n;
}

const creationCheck = (secret) =>
  call("GET", "/v1/creation", { headers: { "X-Delu-Creation-Secret": b64url(Buffer.from(secret)) } });

const vaultIdBytes = randomBytes(16);
const vaultId = encode128(vaultIdBytes);
const blobId = encode128(randomBytes(16));
const otherBlobId = encode128(randomBytes(16));
const creator = new Client();
const device = new Client();

function envelope(payload) {
  return Buffer.concat([Buffer.from([0, 1]), Buffer.from(payload)]);
}

// The root of a new history: an envelope header saying kind 5 and the next
// key epoch. The server holds it back until a removal names it.
function rootEnvelope(epoch) {
  return Buffer.concat([Buffer.from([1, 5, 0, epoch]), randomBytes(60)]);
}

const createBody = Buffer.from(
  JSON.stringify({
    vault_id: vaultId,
    ed_pub: b64url(creator.edPub),
    x25519_pub: b64url(creator.xPub),
    slot: b64url(randomBytes(104)),
    enrol_pub: b64url(randomBytes(32)),
    recovery_pub: b64url(randomBytes(32)),
  }),
);
const vpath = (suffix) => `/v1/vaults/${vaultId}${suffix}`;

// A missing or weak secret: every route refuses, unknown ones too.
if (PHASE === "refused") {
  for (const [method, path] of [
    ["GET", "/nope"],
    ["GET", "/v1/creation"],
    ["POST", "/v1/vaults"],
    ["GET", vpath("/slot")],
    ["GET", vpath("/recovery-challenge")],
    ["GET", vpath("/changes?since=0")],
    ["PUT", vpath(`/blobs/${blobId}`)],
    ["DELETE", vpath("")],
    ["POST", vpath("/recovery-delete")],
  ]) {
    const resp = await call(method, path);
    check(`refused: ${method} ${path}`, resp.status === 500 && code(resp) === "internal_error", JSON.stringify(resp.json));
  }
  finish();
}

// Server stopped: what the main run left in the databases. Then the deleted
// vault is made to look past its grace, for the next run to find.
if (PHASE === "stored") {
  const left = JSON.parse(readFileSync(STATE_FILE, "utf8"));
  const db = databaseOf(left.main);
  check("the main vault has its database", db !== null);
  for (const [name, blob, pieces] of left.pieces) {
    const found = rows(db, "blob_parts", left.main, blob);
    check(`${name}: ${pieces} pieces`, found === pieces, `found ${found}`);
  }
  check("cut-off upload left no row", rows(db, "blobs", left.main, left.cut) === 0);
  db.close();
  const doomed = databaseOf(left.doomed);
  check("the deleted vault still holds its files in the grace", rows(doomed, "blob_parts", left.doomed) > 0);
  doomed.query("UPDATE vaults SET since_ms = 0 WHERE vault_id = ?").run(left.doomed);
  doomed.close();
  finish();
}

// Server stopped: after the purge nothing of the deleted vault is anywhere.
if (PHASE === "gone") {
  const { doomed } = JSON.parse(readFileSync(STATE_FILE, "utf8"));
  check("no database holds the deleted vault", databaseOf(doomed) === null);
  let pieces = 0;
  for (const entry of readdirSync(PERSIST_DIR, { recursive: true })) {
    if (!String(entry).endsWith(".sqlite")) continue;
    const db = new Database(`${PERSIST_DIR}/${entry}`);
    try {
      pieces += rows(db, "blob_parts", doomed);
    } catch {}
    db.close();
  }
  check("no piece of the deleted vault is left", pieces === 0, `found ${pieces}`);
  finish();
}

// The secret was changed over the same storage: the old one lets no library in,
// recovery still works, and a vault past its grace goes.
if (PHASE === "changed") {
  const kept = JSON.parse(readFileSync(STATE_FILE, "utf8"));
  const purged = await call("GET", `/v1/vaults/${kept.doomed}/slot`);
  check("vault past its grace is purged", purged.status === 404 && code(purged) === "vault_not_found", JSON.stringify(purged.json));
  const old = await creationCheck(kept.secret);
  check("old secret refused", old.status === 403 && code(old) === "creation_closed", JSON.stringify(old.json));
  const fresh = await creationCheck(CREATION_SECRET);
  check("new secret let in", fresh.status === 204, JSON.stringify(fresh.status));
  const bytes = Buffer.from(kept.vaultBytes, "base64url");
  await recover(kept.vault, bytes, createPrivateKey(kept.recoveryKey), new Client());
  finish();
}

// Clearing old versions, in four runs: two devices name files and a list, which stays
// (clear-name); with the server stopped the names are made eight days old, as no
// request can move workerd's clock (clear-age); one request clears (clear-run);
// and the database is smaller (clear-check).
const signedBy = (by, method, path, body = Buffer.alloc(0), extra = {}) =>
  call(method, path, { headers: by.signed(method, path, body, extra), body: method === "GET" ? null : body });
const namingBody = (ids) => Buffer.from(JSON.stringify({ ids }));
const bytesInUse = (db) =>
  db
    .query("SELECT (page_count - freelist_count) * page_size AS n FROM pragma_page_count, pragma_freelist_count, pragma_page_size")
    .get().n;
const FILE_BYTES = 16 * 1024;

if (PHASE === "clear-name") {
  const created = await signedBy(creator, "POST", "/v1/vaults", createBody, {
    "X-Delu-Creation-Secret": b64url(Buffer.from(CREATION_SECRET)),
  });
  check("clear: create 201", created.status === 201, JSON.stringify(created.json));
  const enrol = Buffer.from(JSON.stringify({ ed_pub: b64url(device.edPub), x25519_pub: b64url(device.xPub) }));
  const enrolled = await signedBy(creator, "POST", vpath("/devices"), enrol);
  check("clear: second device 201", enrolled.status === 201, JSON.stringify(enrolled.json));
  const send = async (kind) => {
    const id = encode128(randomBytes(16));
    const bytes = randomBytes(FILE_BYTES);
    bytes.set([1, kind, 0, 1]);
    const sent = await signedBy(creator, "PUT", vpath(`/blobs/${id}`), bytes);
    check("clear: sent", sent.status === 201, JSON.stringify(sent.json));
    return id;
  };
  const files = [];
  for (let i = 0; i < 100; i++) files.push(await send(1));
  const oldList = await send(2);
  const newestList = await send(2);
  for (const by of [creator, device]) {
    const named = await signedBy(by, "POST", vpath("/unneeded"), namingBody([...files, oldList]));
    check("clear: named, nothing goes yet", named.status === 200 && named.json?.cleared === 0, JSON.stringify(named.json));
  }
  const key = creator.privateKey.export({ type: "pkcs8", format: "pem" });
  writeFileSync(STATE_FILE, JSON.stringify({ vault: vaultId, key, files, oldList, newestList }));
  finish();
}

if (PHASE === "clear-age") {
  const left = JSON.parse(readFileSync(STATE_FILE, "utf8"));
  const db = databaseOf(left.vault);
  left.before = bytesInUse(db);
  db.query("UPDATE unneeded SET at_ms = at_ms - ? WHERE vault_id = ?").run(8 * 24 * 60 * 60 * 1000, left.vault);
  db.close();
  writeFileSync(STATE_FILE, JSON.stringify(left));
  finish();
}

if (PHASE === "clear-run") {
  const left = JSON.parse(readFileSync(STATE_FILE, "utf8"));
  const owner = new Client(left.key);
  const path = (suffix) => `/v1/vaults/${left.vault}${suffix}`;
  const run = await signedBy(owner, "POST", path("/unneeded"), namingBody([]));
  check("clear: 100 files go", run.status === 200 && run.json?.cleared === 100, JSON.stringify(run.json));
  const gone = await signedBy(owner, "GET", path(`/blobs/${left.files[0]}`));
  check("clear: a cleared file is not found", gone.status === 404, `${gone.status}`);
  const feed = await signedBy(owner, "GET", path("/changes?since=0"));
  const ids = (feed.json?.changes ?? []).map((row) => row.blob_id);
  check("clear: every row of the feed stays", ids.length === 102 && ids.includes(left.oldList), `${ids.length} rows`);
  const list = await signedBy(owner, "GET", path(`/blobs/${left.oldList}`));
  check("clear: a named list is still there", list.status === 200, `${list.status}`);
  finish();
}

if (PHASE === "clear-check") {
  const left = JSON.parse(readFileSync(STATE_FILE, "utf8"));
  const db = databaseOf(left.vault);
  const after = bytesInUse(db);
  console.log(`clear: database ${left.before} bytes before, ${after} after`);
  check("clear: the database is smaller", after + 100 * FILE_BYTES <= left.before, `${left.before} -> ${after}`);
  check("clear: no piece of a cleared file is left", rows(db, "blob_parts", left.vault) === 2);
  db.close();
  finish();
}

// A library filled to the ceiling: workerd's own databaseSize stops the files,
// and everything that cleans a full library up still works above it.
if (PHASE === "full") {
  const signedCall = (by, method, path, body = Buffer.alloc(0), extra = {}) =>
    call(method, path, { headers: by.signed(method, path, body, extra), body: method === "GET" ? null : body });
  // Its recovery key is held here, to delete and recover with at the end.
  const fullKey = new Client();
  const fullBody = Buffer.from(
    JSON.stringify({ ...JSON.parse(createBody), enrol_pub: b64url(fullKey.edPub) }),
  );
  const created = await signedCall(creator, "POST", "/v1/vaults", fullBody, {
    "X-Delu-Creation-Secret": b64url(Buffer.from(CREATION_SECRET)),
  });
  check("full: create 201", created.status === 201, JSON.stringify(created.json));
  const enrol = Buffer.from(JSON.stringify({ ed_pub: b64url(device.edPub), x25519_pub: b64url(device.xPub) }));
  const enrolled = await signedCall(creator, "POST", vpath("/devices"), enrol);
  check("full: second device 201", enrolled.status === 201, JSON.stringify(enrolled.json));
  // The largest file there is: a manifest of 16 MiB.
  const largest = (kind, epoch) => {
    const bytes = Buffer.alloc(16 * 1024 * 1024, 7);
    bytes.set([1, kind, 0, epoch]);
    return bytes;
  };
  const manifest = largest(2, 1);
  const put = (by, bytes) => signedCall(by, "PUT", vpath(`/blobs/${encode128(randomBytes(16))}`), bytes);
  let taken = 0;
  let last = await put(device, manifest);
  while (last.status === 201 && taken < 70) {
    taken += 1;
    last = await put(device, manifest);
  }
  check("full: 507 storage_full", last.status === 507 && code(last) === "storage_full", `${last.status} ${code(last)}`);
  check("full: 53 of the largest files fit", taken === 53, `taken=${taken}`);
  const paired = await signedCall(creator, "POST", vpath("/pairings"), Buffer.from("{}"));
  check("full: new invite 201", paired.status === 201, JSON.stringify(paired.json));
  const read = await signedCall(creator, "GET", vpath("/changes?since=0"));
  check("full: the feed reads", read.status === 200, `${read.status}`);
  const deleted = await signedCall(creator, "DELETE", vpath(""));
  check("full: delete 200", deleted.status === 200, JSON.stringify(deleted.json));
  const cancelled = await signedCall(creator, "POST", vpath("/cancel-delete"));
  check("full: cancel delete 200", cancelled.status === 200, JSON.stringify(cancelled.json));
  const rootId = encode128(randomBytes(16));
  const root = await signedCall(creator, "PUT", vpath(`/blobs/${rootId}`), largest(5, 2));
  check("full: the root of a removal is taken", root.status === 201, `${root.status} ${code(root)}`);
  const body = Buffer.from(
    JSON.stringify({
      epoch: 2,
      remove: [device.fingerprint],
      keep: [creator.fingerprint],
      after: Number.MAX_SAFE_INTEGER,
      record: b64url(randomBytes(16 * 1024)),
      root: rootId,
    }),
  );
  const removed = await signedCall(creator, "POST", vpath("/epochs"), body);
  check("full: the device is removed", removed.status === 201, JSON.stringify(removed.json));
  const last2 = await signedCall(creator, "DELETE", vpath(""));
  check("full: delete after the removal 200", last2.status === 200, JSON.stringify(last2.json));

  // A thief with two devices adds devices and removes them, each removal
  // leaving a smaller root, until the room for removals is used up.
  const back = await signedCall(creator, "POST", vpath("/cancel-delete"));
  check("full: cancel again 200", back.status === 200, JSON.stringify(back.json));
  const enrolled2 = (who) =>
    Buffer.from(JSON.stringify({ ed_pub: b64url(who.edPub), x25519_pub: b64url(who.xPub) }));
  const thieves = [new Client(), new Client()];
  for (const thief of thieves) {
    const added = await signedCall(creator, "POST", vpath("/devices"), enrolled2(thief));
    check("full: a thief is added", added.status === 201, JSON.stringify(added.json));
  }
  let epoch = 3;
  // A root of `size`, then a device added and removed with a record of
  // `record` bytes: the first step refused, and what it answered.
  const round = async (thief, size, record) => {
    const id = encode128(randomBytes(16));
    const bytes = Buffer.alloc(size, 7);
    bytes.set([1, 5, 0, epoch]);
    const held = await signedCall(thief, "PUT", vpath(`/blobs/${id}`), bytes);
    if (held.status !== 201) return ["root", held];
    const victim = new Client();
    const added = await signedCall(thief, "POST", vpath("/devices"), enrolled2(victim));
    if (added.status !== 201) return ["add", added];
    const removal = Buffer.from(
      JSON.stringify({
        epoch,
        remove: [victim.fingerprint],
        keep: [creator.fingerprint, ...thieves.map((t) => t.fingerprint)],
        after: Number.MAX_SAFE_INTEGER,
        record: b64url(randomBytes(record)),
        root: id,
      }),
    );
    const made = await signedCall(thief, "POST", vpath("/epochs"), removal);
    if (made.status === 201) epoch += 1;
    return ["remove", made];
  };
  let size = 16 * 1024 * 1024;
  let landed = 0;
  while (size >= 8 * 1024 && landed < 24) {
    const [step, answer] = await round(thieves[landed < 6 ? 0 : 1], size, 40);
    if (answer.status === 201) landed += 1;
    else if (code(answer) === "storage_full") size /= 2;
    else {
      check(`full: the thief's ${step}`, false, `${answer.status} ${code(answer)}`);
      break;
    }
  }
  check("full: removals landed past the files", landed >= 4, `landed=${landed}`);
  const [step, answer] = await round(thieves[1], 64, 16 * 1024);
  // With the room used up to the last pages, which of the two requests finds
  // none depends on where the pages fell.
  check(
    "full: a removal is refused for room",
    (step === "add" || step === "remove") && answer.status === 507 && code(answer) === "storage_full",
    `${step} ${answer.status} ${code(answer)}`,
  );
  for (const [name, method, path] of [
    ["delete", "DELETE", vpath("")],
    ["cancel delete", "POST", vpath("/cancel-delete")],
    ["delete again", "DELETE", vpath("")],
  ]) {
    const out = await signedCall(creator, method, path);
    check(`full: the person's ${name} 200`, out.status === 200, JSON.stringify(out.json));
  }
  // The key deletes a library a thief has filled, and no device takes it back.
  const byKey = await keyDelete(vaultId, vaultIdBytes, fullKey.privateKey);
  check("full: the key deletes 200", byKey.status === 200 && byKey.json?.by_key === true, JSON.stringify(byKey.json));
  const undone = await signedCall(thieves[0], "POST", vpath("/cancel-delete"));
  check("full: a device cannot cancel it", undone.status === 409 && code(undone) === "key_delete", JSON.stringify(undone.json));
  await recover(vaultId, vaultIdBytes, fullKey.privateKey, new Client());
  const thiefAfter = await signedCall(thieves[0], "GET", vpath("/changes?since=0"));
  check("full: the thief is signed out", thiefAfter.status === 403 && code(thiefAfter) === "revoked", JSON.stringify(thiefAfter.json));
  finish();
}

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

// Ending a pairing is a signed route. Refused at the entry, so no session is
// needed, and asked before the flood below spends this source's allowance.
{
  const bare = await call("POST", vpath("/pairings/none/end"), {
    body: Buffer.from(JSON.stringify({ reason: "digits" })),
  });
  check("unsigned end 401", bare.status === 401, `${bare.status}`);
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

// Signed PUT round-trips: 201 seq 1, re-PUT 200, conflict 409.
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

// A change list of the largest size goes in and comes back whole.
const listId = encode128(randomBytes(16));
{
  const list = randomBytes(16 * 1024 * 1024);
  // A change list of the first key.
  list.set([1, 2, 0, 1]);
  const path = vpath(`/blobs/${listId}`);
  const put = await call("PUT", path, { headers: creator.signed("PUT", path, list), body: list });
  check("16 MiB change list 201", put.status === 201, JSON.stringify(put.json));
  const got = await fetch(BASE + path, { headers: creator.signed("GET", path, Buffer.alloc(0)) });
  const bytes = Buffer.from(await got.arrayBuffer());
  check(
    "16 MiB change list comes back whole",
    got.status === 200 && bytes.length === list.length && sha256hex(bytes) === sha256hex(list),
    `status=${got.status} bytes=${bytes.length}`,
  );
}

// An upload cut off half-way leaves nothing readable.
const cutId = encode128(randomBytes(16));
{
  const whole = randomBytes(3 * 1024 * 1024);
  whole[0] = 0;
  whole[1] = 2;
  const path = vpath(`/blobs/${cutId}`);
  const headers = { ...creator.signed("PUT", path, whole), "Content-Length": whole.length };
  await new Promise((resolve) => {
    const req = http.request({ host: "127.0.0.1", port: PORT, path, method: "PUT", headers });
    req.on("error", () => {});
    req.on("close", resolve);
    req.write(whole.subarray(0, 2 * 1024 * 1024), () => req.destroy());
  });
  await new Promise((r) => setTimeout(r, 1000));
  const got = await call("GET", path, { headers: creator.signed("GET", path, Buffer.alloc(0)) });
  check("cut-off upload reads as absent", got.status === 404 && code(got) === "not_found", JSON.stringify(got.json));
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

// Auxiliary vaults are created up front: creation attempts share the
// per-source limiter with the flood cases below, so creating them
// later would starve on the local single-source buckets.
const recoveryCtx = {};
{
  const recoveryKey = new Client();
  const recoveryDevice = new Client();
  const vault3Bytes = randomBytes(16);
  const vault3 = encode128(vault3Bytes);
  const creator3 = new Client();
  const body3 = Buffer.from(
    JSON.stringify({
      vault_id: vault3,
      ed_pub: b64url(creator3.edPub),
      x25519_pub: b64url(creator3.xPub),
      slot: b64url(randomBytes(104)),
      enrol_pub: b64url(recoveryKey.edPub),
      recovery_pub: b64url(randomBytes(32)),
    }),
  );
  const h3 = creator3.signed("POST", "/v1/vaults", body3, {
    "X-Delu-Creation-Secret": b64url(Buffer.from(CREATION_SECRET)),
  });
  const created = await call("POST", "/v1/vaults", { headers: h3, body: body3 });
  check("recovery vault create 201", created.status === 201, JSON.stringify(created.json));
  Object.assign(recoveryCtx, { recoveryKey, recoveryDevice, vault3Bytes, vault3 });
}
const rateCtx = {};
{
  const vault2Bytes = randomBytes(16);
  const vault2 = encode128(vault2Bytes);
  const creator2 = new Client();
  const body2 = Buffer.from(
    JSON.stringify({
      vault_id: vault2,
      ed_pub: b64url(creator2.edPub),
      x25519_pub: b64url(creator2.xPub),
      slot: b64url(randomBytes(104)),
      enrol_pub: b64url(randomBytes(32)),
      recovery_pub: b64url(randomBytes(32)),
    }),
  );
  const hc = creator2.signed("POST", "/v1/vaults", body2, {
    "X-Delu-Creation-Secret": b64url(Buffer.from(CREATION_SECRET)),
  });
  const created = await call("POST", "/v1/vaults", { headers: hc, body: body2 });
  check("rate-limit vault create 201", created.status === 201, JSON.stringify(created.json));
  Object.assign(rateCtx, { vault2, creator2 });
}

// N2b: unsigned calls on a signed route are refused at the entry and
// charged to their source only, so slot, recovery and pairing still answer
// the same source.
{
  let refused = 0;
  for (let i = 0; i < 118; i++) {
    const resp = await call("GET", vpath("/changes?since=0"));
    if (resp.status === 401 || resp.status === 429) refused += 1;
  }
  // The tail may answer 429 once this source's own limiter fills;
  // what matters is slot below is not refused.
  check("118 unsigned changes refused", refused === 118, `refused=${refused}`);
  const slot = await call("GET", vpath("/slot"));
  check("slot answers after an unsigned flood", slot.status === 200, JSON.stringify(slot.status));
}

// Devices: enrol a second device, replay its enrolment request, list,
// revoke, and confirm the revoked device stops working.
const device2 = new Client();
{
  const body = Buffer.from(
    JSON.stringify({
      ed_pub: b64url(device2.edPub),
      x25519_pub: b64url(device2.xPub),
      scope: "admin",
    }),
  );
  const headers = creator.signed("POST", vpath("/devices"), body);
  const resp = await call("POST", vpath("/devices"), { headers, body });
  check("enrol second device 201", resp.status === 201 && resp.json?.fingerprint === device2.fingerprint, JSON.stringify(resp.json));
  const replay = await call("POST", vpath("/devices"), { headers, body });
  check("replayed enrolment 401 replay", replay.status === 401 && code(replay) === "replay", JSON.stringify(replay.json));
}
{
  const headers = creator.signed("GET", vpath("/devices"), Buffer.alloc(0));
  const resp = await call("GET", vpath("/devices"), { headers });
  const fingerprints = (resp.json?.devices ?? []).map((d) => d.fingerprint);
  check(
    "device list has both",
    resp.status === 200 && fingerprints.includes(creator.fingerprint) && fingerprints.includes(device2.fingerprint),
    JSON.stringify(resp.json),
  );
}
{
  const replacedId = encode128(randomBytes(16));
  const theirsId = encode128(randomBytes(16));
  for (const [by, id] of [[creator, replacedId], [device2, theirsId]]) {
    const bytes = rootEnvelope(2);
    const path = vpath(`/blobs/${id}`);
    const resp = await call("PUT", path, { headers: by.signed("PUT", path, bytes), body: bytes });
    check("earlier root held 201", resp.status === 201, JSON.stringify(resp.json));
  }
  const rootId = encode128(randomBytes(16));
  const root = rootEnvelope(2);
  kept.pieces = [
    ["a change list", listId, 16],
    ["the cut-off upload", cutId, 0],
    ["a root another took the place of", replacedId, 0],
    ["a root the removal did not name", theirsId, 0],
    ["the named root", rootId, 1],
  ];
  const rootHeaders = creator.signed("PUT", vpath(`/blobs/${rootId}`), root);
  const held = await call("PUT", vpath(`/blobs/${rootId}`), { headers: rootHeaders, body: root });
  check("root is held back 201", held.status === 201 && held.json?.seq === 0, JSON.stringify(held.json));
  const body = Buffer.from(
    JSON.stringify({
      epoch: 2,
      remove: [device2.fingerprint],
      keep: [creator.fingerprint],
      after: Number.MAX_SAFE_INTEGER,
      record: b64url(randomBytes(40)),
      root: rootId,
    }),
  );
  const headers = creator.signed("POST", vpath("/epochs"), body);
  const resp = await call("POST", vpath("/epochs"), { headers, body });
  check("remove device and start a new epoch 201", resp.status === 201, JSON.stringify(resp.json));
  const headers2 = device2.signed("GET", vpath("/changes?since=0"), Buffer.alloc(0));
  const after = await call("GET", vpath("/changes?since=0"), { headers: headers2 });
  check("revoked device 403 revoked", after.status === 403 && code(after) === "revoked", JSON.stringify(after.json));
}

// Pairing: create (signed), join (unsigned, opaque sealed bytes),
// join-status poll budget (61st poll in the minute answers 429).
{
  const headers = creator.signed("POST", vpath("/pairings"), Buffer.from("{}"));
  const created = await call("POST", vpath("/pairings"), { headers, body: Buffer.from("{}") });
  const pairingId = created.json?.pairing_id;
  check("pairing create 201", created.status === 201 && typeof pairingId === "string", JSON.stringify(created.json));
  const joinBody = Buffer.from(JSON.stringify({ sealed: b64url(randomBytes(32)) }));
  const joined = await call("POST", vpath(`/pairings/${pairingId}/join`), { body: joinBody });
  check("pairing join 200 joined", joined.status === 200 && joined.json?.status === "joined", JSON.stringify(joined.json));
  let pollsOk = true;
  let last = null;
  for (let i = 0; i < 61; i++) {
    last = await call("GET", vpath(`/pairings/${pairingId}/join-status`));
    if (i < 60 && last.status !== 200) pollsOk = false;
  }
  check("61st pairing poll 429", pollsOk && last.status === 429, `pollsOk=${pollsOk} last=${last.status}`);
}

// Ending a pairing: the adding device by its signature, the new one by what
// it sent; anyone else is told what an unknown session is told.
{
  const open = async () => {
    const headers = creator.signed("POST", vpath("/pairings"), Buffer.from("{}"));
    const created = await call("POST", vpath("/pairings"), { headers, body: Buffer.from("{}") });
    return created.json?.pairing_id;
  };
  const msgA = b64url(randomBytes(33));
  const join = (id) =>
    call("POST", vpath(`/pairings/${id}/join`), { body: Buffer.from(JSON.stringify({ pake_msg_a: msgA })) });
  const added = await open();
  await join(added);
  const body = Buffer.from(JSON.stringify({ reason: "digits" }));
  const headers = creator.signed("POST", vpath(`/pairings/${added}/end`), body);
  const ended = await call("POST", vpath(`/pairings/${added}/end`), { headers, body });
  check("adding device ends a pairing", ended.status === 200 && ended.json?.reason === "digits", JSON.stringify(ended.json));
  const stranger = await call("GET", vpath(`/pairings/${added}/join-status`));
  check("ended pairing 404 to a stranger", stranger.status === 404 && code(stranger) === "not_found", `${stranger.status}`);
  const told = await call("GET", vpath(`/pairings/${added}/join-status?proof=${msgA}`));
  check("ended pairing told to the new device", told.json?.status === "ended" && told.json?.reason === "digits", JSON.stringify(told.json));

  const left = await open();
  await join(left);
  const guess = await call("POST", vpath(`/pairings/${left}/join/end`), {
    body: Buffer.from(JSON.stringify({ proof: b64url(randomBytes(33)) })),
  });
  check("wrong proof 404", guess.status === 404 && code(guess) === "not_found", `${guess.status}`);
  const gone = await call("POST", vpath(`/pairings/${left}/join/end`), {
    body: Buffer.from(JSON.stringify({ proof: msgA })),
  });
  check("new device ends a pairing", gone.status === 200 && gone.json?.reason === "stopped", JSON.stringify(gone.json));
}

// Recovery: a dedicated vault whose enrolment public key is a test
// key we hold (the server only verifies the enrolment signature), so
// the full challenge -> enrol -> replay-refused flow runs over HTTP.
{
  const { recoveryKey, recoveryDevice, vault3Bytes, vault3 } = recoveryCtx;
  const recoveryBody = await recover(vault3, vault3Bytes, recoveryKey.privateKey, recoveryDevice);
  const replayed = await call("POST", `/v1/vaults/${vault3}/devices/recovery`, { body: recoveryBody });
  check("recovery replay refused", replayed.status === 401 && code(replayed) === "challenge_expired", JSON.stringify(replayed.json));
  const feed = `/v1/vaults/${vault3}/changes?since=0`;
  const poll = () => call("GET", feed, { headers: recoveryDevice.signed("GET", feed, Buffer.alloc(0)) });
  const polled = await poll();
  check("recovered device syncs 200", polled.status === 200, JSON.stringify(polled.status));
  // Until the key is changed nobody is added; the change may remove nobody.
  const send = (method, suffix, body) => {
    const path = `/v1/vaults/${vault3}${suffix}`;
    return call(method, path, { headers: recoveryDevice.signed(method, path, body), body });
  };
  const early = await send("POST", "/pairings", Buffer.from("{}"));
  check("a recover waiting opens no invite", early.status === 409 && code(early) === "recover_waiting", JSON.stringify(early.json));
  const rootId = encode128(randomBytes(16));
  const rootBytes = Buffer.alloc(64);
  rootBytes.set([1, 5, 0, 2]);
  const root = await send("PUT", `/blobs/${rootId}`, rootBytes);
  check("the root of the change is taken", root.status === 201, `${root.status} ${code(root)}`);
  const change = await send(
    "POST",
    "/epochs",
    Buffer.from(
      JSON.stringify({
        epoch: 2,
        remove: [],
        keep: [recoveryDevice.fingerprint],
        after: Number.MAX_SAFE_INTEGER,
        record: b64url(randomBytes(64)),
        root: rootId,
      }),
    ),
  );
  check("a change that removes nobody is taken", change.status === 201, JSON.stringify(change.json));
  const after = await send("POST", "/pairings", Buffer.from("{}"));
  check("the change ends the wait", after.status === 201, JSON.stringify(after.json));
  const byKey = await keyDelete(vault3, vault3Bytes, recoveryKey.privateKey);
  check("the key deletes 200", byKey.status === 200 && byKey.json?.by_key === true, JSON.stringify(byKey.json));
  const during = await poll();
  check("a device is told only the key cancels", during.status === 410 && during.json?.error?.by_key === true, JSON.stringify(during.json));
  await recover(vault3, vault3Bytes, recoveryKey.privateKey, new Client(), [recoveryDevice]);
  const back = await poll();
  check("recover takes the delete back", back.status === 200, JSON.stringify(back.json));
  Object.assign(kept, {
    vault: vault3,
    vaultBytes: b64url(vault3Bytes),
    recoveryKey: recoveryKey.privateKey.export({ type: "pkcs8", format: "pem" }),
    secret: CREATION_SECRET,
  });
}

// N1: per-vault rate limits are enforced by the object across
// requests (counters live in the object instance, not per-request):
// the 601st change poll and the 121st PUT in a minute answer 429.
{
  const { vault2, creator2 } = rateCtx;
  const v2 = (suffix) => `/v1/vaults/${vault2}${suffix}`;
  // Run until the first 429 (a loop straddling a minute boundary gets
  // a fresh window, so the count is "at least the limit", not exact).
  let pollCount = 0;
  let limited = null;
  // Align to a fresh minute so the pause below stays in-window.
  {
    const sec = new Date().getSeconds();
    if (sec > 20) await new Promise((r) => setTimeout(r, (61 - sec) * 1000));
  }
  for (let i = 0; i < 1300 && !limited; i++) {
    const headers = creator2.signed("GET", v2("/changes?since=0"), Buffer.alloc(0));
    const resp = await call("GET", v2("/changes?since=0"), { headers });
    if (resp.status === 429) limited = resp;
    else if (resp.status === 200) pollCount += 1;
  }
  check(
    "change polls limited at 600/min",
    pollCount >= 600 && limited !== null && limited.headers.get("retry-after") !== null,
    `accepted=${pollCount} status=${limited?.status}`,
  );
  // V2: pause past hibernation (~11s) inside the same minute; the
  // persisted window reloads, so less than one step (a tenth of the
  // limit, 60 polls) more is accepted before refusal resumes.
  await new Promise((r) => setTimeout(r, 12000));
  {
    let extra = 0;
    let refused = false;
    for (let i = 0; i < 61 && !refused; i++) {
      const headers = creator2.signed("GET", v2("/changes?since=0"), Buffer.alloc(0));
      const resp = await call("GET", v2("/changes?since=0"), { headers });
      if (resp.status === 429) refused = true;
      else if (resp.status === 200) extra += 1;
    }
    check("poll refusal resumes within step deficit after pause", refused && extra < 60, `extra=${extra} refused=${refused}`);
  }
  {
    const sec = new Date().getSeconds();
    if (sec > 20) await new Promise((r) => setTimeout(r, (61 - sec) * 1000));
  }
  let putCount = 0;
  let putLimited = null;
  for (let i = 0; i < 260 && !putLimited; i++) {
    const blobBody = envelope(`rate-${i}`);
    const path = v2(`/blobs/${encode128(randomBytes(16))}`);
    const headers = creator2.signed("PUT", path, blobBody);
    const resp = await call("PUT", path, { headers, body: blobBody });
    if (resp.status === 429) putLimited = resp;
    else if (resp.status === 201) putCount += 1;
  }
  check("PUTs limited at 120/min", putCount >= 120 && putLimited !== null, `accepted=${putCount} status=${putLimited?.status}`);
  await new Promise((r) => setTimeout(r, 12000));
  {
    let extra = 0;
    let refused = false;
    for (let i = 0; i < 7 && !refused; i++) {
      const body = envelope(`after-pause-${i}`);
      const path = v2(`/blobs/${encode128(randomBytes(16))}`);
      const headers = creator2.signed("PUT", path, body);
      const resp = await call("PUT", path, { headers, body });
      if (resp.status === 429) refused = true;
      else if (resp.status === 201) extra += 1;
    }
    check("PUT refusal resumes within step deficit after pause", refused && extra <= 6, `extra=${extra} refused=${refused}`);
  }
}

// A batched read: several blobs from the database in one reply.
{
  const { vault2, creator2 } = rateCtx;
  const blobId = encode128(randomBytes(16));
  const absent = encode128(randomBytes(16));
  const sealed = envelope("batched");
  const at = `/v1/vaults/${vault2}/blobs/${blobId}`;
  await new Promise((r) => setTimeout(r, (61 - new Date().getSeconds()) * 1000));
  const put = await call("PUT", at, { headers: creator2.signed("PUT", at, sealed), body: sealed });
  const path = `/v1/vaults/${vault2}/blobs:get`;
  const body = Buffer.from(JSON.stringify({ ids: [blobId, absent] }));
  const resp = await fetch(`${BASE}${path}`, {
    method: "POST",
    headers: creator2.signed("POST", path, body),
    body,
  });
  const reply = Buffer.from(await resp.arrayBuffer());
  const length = reply.length >= 20 ? reply.readUInt32LE(16) : 0;
  check(
    "batched read holds the stored blob and marks the absent one",
    put.status === 201 &&
      resp.status === 200 &&
      length === sealed.length &&
      reply.subarray(20, 20 + length).equals(sealed) &&
      reply.length === 40 + length &&
      reply.readUInt32LE(36 + length) === 0xffffffff,
    `status=${resp.status} bytes=${reply.length}`,
  );
}

// Vault delete grace: DELETE -> slot 410 -> cancel -> slot 200.
{
  const headers = creator.signed("DELETE", vpath(""), Buffer.alloc(0));
  const resp = await call("DELETE", vpath(""), { headers });
  check("vault delete 200 deleting", resp.status === 200 && resp.json?.status === "deleting", JSON.stringify(resp));
}
{
  const resp = await call("GET", vpath("/slot"));
  check("slot answers while deleting", resp.status === 200, JSON.stringify(resp.status));
  const path = vpath("/changes?since=0");
  const refused = await call("GET", path, { headers: creator.signed("GET", path, Buffer.alloc(0)) });
  check("a device's read while deleting 410", refused.status === 410 && code(refused) === "vault_deleting", JSON.stringify(refused.json));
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

// A vault left deleting, for the later runs to purge.
{
  const { vault2, creator2 } = rateCtx;
  const path = `/v1/vaults/${vault2}`;
  const resp = await call("DELETE", path, { headers: creator2.signed("DELETE", path, Buffer.alloc(0)) });
  check("second vault deleting", resp.status === 200, JSON.stringify(resp.json));
  Object.assign(kept, { main: vaultId, cut: cutId, doomed: vault2 });
}

const rawGet = (path, headers) =>
  new Promise((resolve, reject) => {
    const req = http.request(
      { host: "127.0.0.1", port: PORT, path, method: "GET", headers },
      (res) => {
        res.resume();
        res.on("end", () => resolve(res.statusCode));
      },
    );
    req.on("error", reject);
    req.end();
  });

// N2a: well-formed bad signatures charge their source; once that
// source passes 60 in a minute it is refused 429 before the handler,
// and the owner's valid poll from another source still passes.
{
  let unauthorized = 0;
  let throttled = 0;
  for (let i = 0; i < 65; i++) {
    const headers = device.signed("GET", vpath("/changes?since=0"), Buffer.alloc(0));
    headers["X-Delu-Signature"] = b64url(Buffer.alloc(64, 9));
    const resp = await call("GET", vpath("/changes?since=0"), { headers });
    if (resp.status === 401) unauthorized += 1;
    else if (resp.status === 429) throttled += 1;
  }
  check(
    "bad signatures refused per source after ~60",
    unauthorized >= 58 && unauthorized + throttled === 65,
    `401=${unauthorized} 429=${throttled}`,
  );
  const headers = creator.signed("GET", vpath("/changes?since=0"), Buffer.alloc(0));
  headers["CF-Connecting-IP"] = "198.51.100.99";
  const ownerStatus = await rawGet(vpath("/changes?since=0"), headers);
  check("owner poll passes after bad signatures", ownerStatus === 200, `status=${ownerStatus}`);
}

// V1: 600 well-formed bad signatures from ONE source (spoofed
// CF-Connecting-IP, which local workerd accepts) refuse only that
// source; the owner's poll from another source still passes. The
// loop is aligned to a fresh minute so the bucket cannot roll over
// mid-run (which would legitimately allow another 60).
{
  const sec0 = new Date().getSeconds();
  if (sec0 > 40) await new Promise((r) => setTimeout(r, (61 - sec0) * 1000));
  let unauthorized = 0;
  let throttled = 0;
  for (let i = 0; i < 600; i++) {
    const headers = device.signed("GET", vpath("/changes?since=0"), Buffer.alloc(0));
    headers["X-Delu-Signature"] = b64url(Buffer.alloc(64, 9));
    headers["CF-Connecting-IP"] = "198.51.100.50";
    const status = await rawGet(vpath("/changes?since=0"), headers);
    if (status === 401) unauthorized += 1;
    else if (status === 429) throttled += 1;
  }
  check("600 bad sigs: source refused after 60", unauthorized === 60 && throttled === 540, `401=${unauthorized} 429=${throttled}`);
  const headers = creator.signed("GET", vpath("/changes?since=0"), Buffer.alloc(0));
  headers["CF-Connecting-IP"] = "198.51.100.99";
  const ownerStatus = await rawGet(vpath("/changes?since=0"), headers);
  check("owner passes after 600 bad sigs from one source", ownerStatus === 200, `status=${ownerStatus}`);
}
writeFileSync(STATE_FILE, JSON.stringify(kept));
finish();
