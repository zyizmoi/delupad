// Tests for persist.js's checked writes to a user's own folder (A08-07), against an in-memory
// stand-in for the File System Access handles. Run: node --test apps/delu-pad/src/web/persist.test.mjs
import { test } from "node:test";
import assert from "node:assert/strict";
import { applyChanges } from "./persist.js";

let clock = 100;
const err = (name) => Object.assign(new Error(name), { name });
const enc = (s) => new TextEncoder().encode(s);
const dec = (b) => new TextDecoder().decode(b);

class FileH {
  kind = "file";
  data = new Uint8Array();
  lastModified = ++clock;
  async getFile() {
    const data = this.data;
    return { size: data.length, lastModified: this.lastModified, arrayBuffer: async () => data.slice().buffer };
  }
  async createWritable() {
    let buf = new Uint8Array();
    return {
      write: async (b) => { buf = typeof b === "string" ? enc(b) : b; },
      close: async () => { this.data = buf; this.lastModified = ++clock; },
    };
  }
}
class DirH {
  kind = "directory";
  m = new Map();
  async getDirectoryHandle(n, { create } = {}) {
    let e = this.m.get(n);
    if (!e) {
      if (!create) throw err("NotFoundError");
      e = new DirH();
      this.m.set(n, e);
    } else if (e.kind !== "directory") throw err("TypeMismatchError");
    return e;
  }
  async getFileHandle(n, { create } = {}) {
    let e = this.m.get(n);
    if (!e) {
      if (!create) throw err("NotFoundError");
      e = new FileH();
      this.m.set(n, e);
    } else if (e.kind !== "file") throw err("TypeMismatchError");
    return e;
  }
  async removeEntry(n) {
    if (!this.m.delete(n)) throw err("NotFoundError");
  }
  async *values() {
    for (const [name, e] of this.m) {
      e.name = name;
      yield e;
    }
  }
}
async function put(dir, name, text) {
  const fh = await dir.getFileHandle(name, { create: true });
  const w = await fh.createWritable();
  await w.write(enc(text));
  await w.close();
  return fh;
}

test("a file changed outside since the tab read it is not overwritten", async () => {
  const root = new DirH();
  const fh = await put(root, "Plan.md", "A");
  const read = fh.lastModified;
  await put(root, "Plan.md", "A + B"); // Obsidian, or another tab
  const [r] = await applyChanges(root, "lib", [
    { op: "file", path: "Plan.md", bytes: enc("A C"), expect: read, copy: "Plan (conflict).md" },
  ], true);
  assert.equal(r.conflict, true);
  assert.equal(dec(root.m.get("Plan.md").data), "A + B");
  assert.equal(dec(root.m.get("Plan (conflict).md").data), "A C");
  assert.equal(dec(r.disk), "A + B");
});

test("an unchanged file is written and its new time comes back", async () => {
  const root = new DirH();
  const fh = await put(root, "a.md", "old");
  const [r] = await applyChanges(root, "lib", [
    { op: "file", path: "a.md", bytes: enc("new"), expect: fh.lastModified, copy: "x" },
  ], true);
  assert.equal(r.conflict, undefined);
  assert.equal(dec(root.m.get("a.md").data), "new");
  assert.equal(r.modified, root.m.get("a.md").lastModified);
});

test("a new note never replaces a file someone else made at that name", async () => {
  const root = new DirH();
  await put(root, "n.md", "theirs");
  const [r] = await applyChanges(root, "lib", [
    { op: "file", path: "n.md", bytes: enc("mine"), expect: null, copy: "n (copy).md" },
  ], true);
  assert.equal(r.conflict, true);
  assert.equal(dec(root.m.get("n.md").data), "theirs");
});

test("a folder on disk is not deleted to make room for a file", async () => {
  const root = new DirH();
  const sub = await root.getDirectoryHandle("x.md", { create: true });
  await put(sub, "inner.md", "keep");
  const results = await applyChanges(root, "lib", [
    { op: "file", path: "x.md", bytes: enc("f"), expect: null, copy: "y" },
    { op: "file", path: "ok.md", bytes: enc("ok"), expect: null, copy: "z" },
  ], true);
  assert.ok(results.find((r) => r.path === "x.md").error);
  assert.equal(root.m.get("x.md").kind, "directory");
  // One failed change does not stop the others.
  assert.equal(dec(root.m.get("ok.md").data), "ok");
});

test("a removal keeps a file that changed on disk", async () => {
  const root = new DirH();
  const fh = await put(root, "r.md", "1");
  const read = fh.lastModified;
  await put(root, "r.md", "2");
  const [r] = await applyChanges(root, "lib", [{ op: "rm", path: "r.md", expect: read }], true);
  assert.equal(r.kept, true);
  assert.equal(dec(root.m.get("r.md").data), "2");
});

// --- Delu Sync slice-6 storage: OPFS sync-state files + wrapped secrets ---

// Minimal IndexedDB stand-in: databases of named stores (keyPath "k"),
// requests completed on a microtask. `staleWrapRead` makes the next
// keys-store get("wrap") miss once, simulating a second tab that read
// before the first tab's wrapping key landed (the M3 race).
const idbDbs = new Map();
let staleWrapRead = false;
function idbRequest(run) {
  const req = { result: undefined, error: null, onsuccess: null, onerror: null };
  queueMicrotask(() => {
    try {
      req.result = run();
      req.onsuccess?.();
    } catch (e) {
      req.error = e;
      req.onerror?.();
    }
  });
  return req;
}
function idbStore(db, name) {
  const records = db.stores.get(name);
  const keyOf = (v) => v.k;
  return {
    get: (k) =>
      idbRequest(() => {
        if (name === "keys" && k === "wrap" && staleWrapRead) {
          staleWrapRead = false;
          return undefined;
        }
        return records.get(k);
      }),
    put: (v) =>
      idbRequest(() => {
        records.set(keyOf(v), v);
        return keyOf(v);
      }),
    add: (v) =>
      idbRequest(() => {
        if (records.has(keyOf(v))) throw err("ConstraintError");
        records.set(keyOf(v), v);
        return keyOf(v);
      }),
    delete: (k) =>
      idbRequest(() => {
        records.delete(k);
      }),
  };
}
const fakeIDB = {
  open(name) {
    let db = idbDbs.get(name);
    const fresh = !db;
    if (fresh) {
      db = {
        stores: new Map(),
        createObjectStore: (s) => db.stores.set(s, new Map()),
        transaction: (store) => ({ objectStore: () => idbStore(db, store) }),
        close() {},
      };
      idbDbs.set(name, db);
    }
    const req = { result: db, error: null, onsuccess: null, onerror: null, onupgradeneeded: null };
    queueMicrotask(() => {
      if (fresh) req.onupgradeneeded?.();
      req.onsuccess?.();
    });
    return req;
  },
};
async function installBrowserGlobals() {
  const root = new DirH();
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: { storage: { getDirectory: async () => root } },
  });
  globalThis.indexedDB = fakeIDB;
  return root;
}

test("sync-state files list cleanly under a folder prefix, trailing slash or not (M1)", async () => {
  await installBrowserGlobals();
  const p = await import("./persist.js?m1");
  await p.writeSyncStateFile("sealed/V/blob1", enc("one"));
  await p.writeSyncStateFile("sealed/V/blob2", enc("two"));
  await p.writeSyncStateFile("state/V", enc("{}"));
  assert.deepEqual(await p.listSyncStateFiles("sealed/V"), ["sealed/V/blob1", "sealed/V/blob2"]);
  // The engine's clear prefixes end in "/": the listed keys must be the
  // deletable paths, with no doubled slash and no empty listing.
  assert.deepEqual(await p.listSyncStateFiles("sealed/V/"), ["sealed/V/blob1", "sealed/V/blob2"]);
  assert.deepEqual(await p.readSyncStateFile("sealed/V/blob1"), enc("one"));
  assert.equal(await p.readSyncStateFile("sealed/V/missing"), null);
  for (const key of await p.listSyncStateFiles("sealed/V/")) {
    await p.deleteSyncStateFile(key);
  }
  assert.deepEqual(await p.listSyncStateFiles("sealed/V/"), []);
  assert.deepEqual(await p.listSyncStateFiles("state/V"), ["state/V"]);
});

test("wrapped secrets roundtrip, delete, and records cannot be swapped between keys (M3)", async () => {
  await installBrowserGlobals();
  const p = await import("./persist.js?m3");
  assert.equal(await p.syncSecretGet("absent"), null);
  await p.syncSecretSet("delu-sync/V/identity", "seed-a");
  await p.syncSecretSet("delu-sync/V/vault-key", "seed-b");
  assert.equal(await p.syncSecretGet("delu-sync/V/identity"), "seed-a");
  assert.equal(await p.syncSecretGet("delu-sync/V/vault-key"), "seed-b");
  // Swap the two stored records in IndexedDB: a record wrapped for one
  // key name must not open under another (AES-GCM additionalData).
  const kv = idbDbs.get("delu-sync-secrets").stores.get("kv");
  const a = kv.get("delu-sync/V/identity");
  kv.set("delu-sync/V/vault-key", { k: "delu-sync/V/vault-key", v: a.v });
  await assert.rejects(() => p.syncSecretGet("delu-sync/V/vault-key"));
  await p.syncSecretDelete("delu-sync/V/identity");
  assert.equal(await p.syncSecretGet("delu-sync/V/identity"), null);
});

test("a second tab losing the wrap-key race re-reads the winner's key (M3)", async () => {
  await installBrowserGlobals();
  const first = await import("./persist.js?race1");
  await first.syncSecretSet("delu-sync/V/identity", "first-tab-seed");
  // Second module instance (the other tab): its wrapping-key read misses
  // once, as if it ran before the first tab's key landed.
  const second = await import("./persist.js?race2");
  staleWrapRead = true;
  await second.syncSecretSet("delu-sync/V/vault-key", "second-tab-value");
  // The first tab's record must still open, and the second tab's too:
  // both under the one surviving wrapping key.
  assert.equal(await second.syncSecretGet("delu-sync/V/identity"), "first-tab-seed");
  assert.equal(await first.syncSecretGet("delu-sync/V/vault-key"), "second-tab-value");
});

test("the first tab claims the library lock; a second tab does not (M3 tabs)", async () => {
  const held = new Set();
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: {
      locks: {
        request: async (name, opts, cb) => {
          // ifAvailable with the lock held elsewhere: the callback runs
          // with a null lock and the request resolves.
          if (held.has(name)) return cb(null);
          held.add(name);
          return cb({}); // the leader's callback never settles (lock held)
        },
      },
    },
  });
  const p = await import("./persist.js?locktab");
  assert.equal(await p.claimLibraryLock(), true);
  assert.equal(await p.claimLibraryLock(), false);
  Object.defineProperty(globalThis, "navigator", { configurable: true, value: {} });

  assert.equal(await p.claimLibraryLock(), true, "no Web Locks: lead, as before");
});
test("queued leadership reloads only when this tab can take over (M3 tabs)", async () => {
  let grant = null;
  Object.defineProperty(globalThis, "navigator", {
    configurable: true,
    value: {
      locks: {
        // Queued (no ifAvailable): store the callback for the test to
        // grant manually, as the browser does when the lock frees.
        request: (name, opts, cb) => {
          grant = cb;
          return new Promise(() => {});
        },
      },
    },
  });
  let reloads = 0;
  Object.defineProperty(globalThis, "location", {
    configurable: true,
    value: { reload: () => reloads++ },
  });
  const p = await import("./persist.js?lockq");
  let take = false;
  p.queueLibraryLeadership(() => take);
  grant({}); // the leader tab closed; this tab cannot take over yet
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(reloads, 0);
  take = true;
  p.queueLibraryLeadership(() => take);
  grant({});
  await Promise.resolve();
  await Promise.resolve();
  assert.equal(reloads, 1);
});
