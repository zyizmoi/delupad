// Browser glue for the web build's storage (src/web/storage.rs): the Origin Private File
// System (OPFS) copy of the library, an optional real folder (File System Access API,
// Chromium) whose handle is remembered in IndexedDB, and a small non-blocking notice.
// A "target" is null for OPFS, or a FileSystemDirectoryHandle. Paths are "a/b/c", no leading slash.

const IDB_NAME = "delu-pad";
const IDB_STORE = "handles";
const FOLDER_KEY = "folder";

export function opfsSupported() {
  return !!(navigator.storage && navigator.storage.getDirectory);
}
export function folderPickerSupported() {
  return typeof window.showDirectoryPicker === "function";
}
export async function requestPersist() {
  try {
    if (navigator.storage && navigator.storage.persist && !(await navigator.storage.persisted())) {
      return await navigator.storage.persist();
    }
  } catch (_) {}
  return false;
}

// M3: one tab leads the saver for this origin's library. The first tab to
// ask holds an exclusive Web Lock for its lifetime; a second tab's
// ifAvailable request resolves null, and it runs read-only (the Rust side
// disables saving there). Without navigator.locks (an older browser)
// every tab leads, as before this guard.
export async function claimLibraryLock() {
  if (!navigator.locks) return true;
  return await new Promise((resolve) => {
    navigator.locks
      .request("delu-pad-library", { mode: "exclusive", ifAvailable: true }, async (lock) => {
        if (!lock) {
          resolve(false);
          return;
        }
        resolve(true);
        await new Promise(() => {}); // held until the tab goes away
      })
      .catch(() => resolve(true));
  });
}

// M3 hand-off: queue for the lock without ifAvailable. A waiting request is
// granted once the holder releases it, which closing, reloading or crashing its
// tab does (https://www.w3.org/TR/web-locks/#termination-of-locks). `canTake()`
// (the Rust side's answer, false while this tab holds words the person typed)
// decides — a tab that cannot take it releases the lock to the next in line and
// stays read-only; a clean tab reloads the page, which loads the leader's saved
// tree and claims the lock as the new leader.
export function queueLibraryLeadership(canTake) {
  if (!navigator.locks) return;
  navigator.locks
    .request("delu-pad-library", { mode: "exclusive" }, async () => {
      if (!canTake()) return;
      location.reload();
      await new Promise(() => {}); // until the reload lands
    })
    .catch(() => {});
}
export function sleep(ms) {
  return new Promise((r) => setTimeout(r, ms));
}
export function installLifecycle(cb, unsaved) {
  document.addEventListener("visibilitychange", () => { if (document.visibilityState === "hidden") cb(); });
  addEventListener("pagehide", () => cb());
  // A save is asynchronous and a closing tab does not wait for it: while edits are not stored
  // yet, the browser asks before leaving, and the save started on "hidden" gets its time.
  addEventListener("beforeunload", (e) => {
    if (!unsaved()) return;
    cb();
    e.preventDefault();
    e.returnValue = "";
  });
}
export function reloadPage() {
  location.reload();
}

async function opfsDir(name, create) {
  const root = await navigator.storage.getDirectory();
  return root.getDirectoryHandle(name, { create });
}
// The saved library of `name`: a "tree" folder and a "ready" marker written once the first save is complete.
async function treeRoot(target, name, create) {
  if (target) return target;
  const top = await opfsDir("delu-vault-" + name, create);
  return top.getDirectoryHandle("tree", { create });
}
export async function opfsReady(name) {
  try {
    const top = await opfsDir("delu-vault-" + name, false);
    await top.getFileHandle("ready");
    return true;
  } catch (e) {
    if (e && e.name === "NotFoundError") return false;
    throw e;
  }
}
export async function opfsMarkReady(name) {
  const top = await opfsDir("delu-vault-" + name, true);
  const f = await top.getFileHandle("ready", { create: true });
  const w = await f.createWritable();
  await w.write("1");
  await w.close();
}

// The embedding model (slice E): one private folder beside the libraries, two files.
// Reads and writes are single files; the Rust side checks size and SHA-256 before
// keeping any bytes, so an interrupted write is fetched again next time.
const MODEL_STORE = "delu-model-potion-base-8M";
export async function readModelFile(name) {
  try {
    const dir = await opfsDir(MODEL_STORE, false);
    const f = await dir.getFileHandle(name);
    return new Uint8Array(await (await f.getFile()).arrayBuffer());
  } catch (e) {
    if (notFound(e)) return null;
    throw e;
  }
}
export async function writeModelFile(name, bytes) {
  const dir = await opfsDir(MODEL_STORE, true);
  const f = await dir.getFileHandle(name, { create: true });
  const w = await f.createWritable();
  await w.write(bytes);
  await w.close();
}
export async function removeModelFile(name) {
  try {
    const dir = await opfsDir(MODEL_STORE, false);
    await dir.removeEntry(name);
  } catch (e) {
    if (!notFound(e)) throw e;
  }
}
// onProgress answers false to stop the download. A connection that gives way throws with
// "connection lost" in front, so it is told apart from a server's refusal.
export async function fetchModelFile(url, maxBytes, onProgress) {
  const lost = (e) => { throw new Error("connection lost: " + (e && e.message || e)); };
  const r = await fetch(url).catch(lost);
  if (!r.ok) throw new Error("the server answered " + r.status);
  const total = Number(r.headers.get("content-length")) || -1;
  if (!r.body || !r.body.getReader) {
    const b = new Uint8Array(await r.arrayBuffer().catch(lost));
    if (b.length > maxBytes) throw new Error("the file is larger than expected (" + b.length + " bytes)");
    if (onProgress) onProgress(b.length, b.length);
    return b;
  }
  const reader = r.body.getReader();
  const chunks = [];
  let received = 0;
  for (;;) {
    const { done, value } = await reader.read().catch(lost);
    if (done) break;
    chunks.push(value);
    received += value.length;
    if (received > maxBytes) throw new Error("the file is larger than expected (" + received + " bytes)");
    if (onProgress && onProgress(received, total) === false) {
      await reader.cancel();
      throw new Error("stopped");
    }
  }
  const b = new Uint8Array(received);
  let at = 0;
  for (const c of chunks) { b.set(c, at); at += c.length; }
  return b;
}

// Delu Sync state (slice 6): the sync engine's blobs (cursor state, journal,
// sealed manifests, merge bases) in their own OPFS folder beside the
// libraries, keyed by the sanitised path the Rust side builds
// ("state/<vault>", "sealed/<vault>/<blob>", ...). Kept apart from the
// library tree so an evicted or fresh library copy re-downloads from the
// server (empty base) without touching the sync journal.
const SYNC_STATE_DIR = "delu-sync-state";
export async function readSyncStateFile(path) {
  try {
    const segs = path.split("/");
    const name = segs.pop();
    const dir = await dirAt(await opfsDir(SYNC_STATE_DIR, false), segs, false);
    const f = await dir.getFileHandle(name);
    return new Uint8Array(await (await f.getFile()).arrayBuffer());
  } catch (e) {
    if (notFound(e)) return null;
    throw e;
  }
}
export async function writeSyncStateFile(path, bytes) {
  await putFile(await opfsDir(SYNC_STATE_DIR, true), path, bytes);
}
export async function deleteSyncStateFile(path) {
  try {
    await removePath(await opfsDir(SYNC_STATE_DIR, false), path);
  } catch (e) {
    if (!notFound(e)) throw e;
  }
}
export async function listSyncStateFiles(prefix) {
  let root;
  try {
    root = await opfsDir(SYNC_STATE_DIR, false);
  } catch (e) {
    if (notFound(e)) return [];
    throw e;
  }
  const segs = prefix.split("/").filter((s) => s.length > 0);
  const base = segs.join("/");
  try {
    const dir = await dirAt(root, segs, false);
    const out = [];
    const walk = async (handle, rel) => {
      for await (const entry of handle.values()) {
        const child = rel ? rel + "/" + entry.name : entry.name;
        if (entry.kind === "directory") await walk(entry, child);
        else out.push(child);
      }
    };
    await walk(dir, base);
    return out.sort();
  } catch (e) {
    if (!notFound(e)) throw e;
  }
  try {
    const dir = await dirAt(root, segs.slice(0, -1), false);
    await dir.getFileHandle(segs[segs.length - 1]);
    return [base];
  } catch (e) {
    if (notFound(e)) return [];
    throw e;
  }
}
// Delu Sync secrets (slice 6, the web deviation recorded in sync-protocol
// section 7.6): device-identity seeds and the creation secret are stored
// ONLY as AES-GCM ciphertext in IndexedDB, under a non-extractable
// WebCrypto wrapping key that never leaves this browser's IndexedDB.
// Nothing secret is written to localStorage or stored in plain text; the
// plaintext exists only in memory while a ceremony or round uses it.
// Honest limit (review M3): the wrapping key stops only an at-rest copy of
// the profile. Any script running on this origin can unwrap the seeds
// (the key name is bound as AES-GCM additionalData, so records cannot be
// swapped between names, but the names are known). That lasts until the
// async signer port (§7.8) makes the device keys themselves
// non-extractable; see sync-protocol section 7.6.
const SECRET_DB = "delu-sync-secrets";
function secretDb() {
  return new Promise((resolve, reject) => {
    const r = indexedDB.open(SECRET_DB, 1);
    r.onupgradeneeded = () => {
      r.result.createObjectStore("kv", { keyPath: "k" });
      r.result.createObjectStore("keys", { keyPath: "k" });
    };
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
async function secretRun(store, mode, f) {
  const db = await secretDb();
  try {
    return await new Promise((resolve, reject) => {
      const req = f(db.transaction(store, mode).objectStore(store));
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
  } finally {
    db.close();
  }
}
let wrapKeyPromise = null;
function wrapKey() {
  if (!wrapKeyPromise) {
    wrapKeyPromise = (async () => {
      const load = () => secretRun("keys", "readonly", (s) => s.get("wrap"));
      const found = await load();
      if (found) return found.key;
      const key = await crypto.subtle.generateKey(
        { name: "AES-GCM", length: 256 },
        false,
        ["encrypt", "decrypt"],
      );
      try {
        // `add`, not `put`: a second tab that generated at the same moment
        // must never overwrite the first tab's key (records wrapped under
        // it would become unreadable). The loser re-reads the winner's.
        await secretRun("keys", "readwrite", (s) => s.add({ k: "wrap", key }));
        return key;
      } catch (e) {
        if (!e || e.name !== "ConstraintError") throw e;
        const winner = await load();
        if (!winner) throw e;
        return winner.key;
      }
    })();
    wrapKeyPromise.catch(() => { wrapKeyPromise = null; });
  }
  return wrapKeyPromise;
}
const b64encode = (bytes) => {
  let s = "";
  for (const b of bytes) s += String.fromCharCode(b);
  return btoa(s);
};
const b64decode = (text) => Uint8Array.from(atob(text), (c) => c.charCodeAt(0));
export async function syncSecretSet(key, value) {
  const wk = await wrapKey();
  const iv = crypto.getRandomValues(new Uint8Array(12));
  const ct = new Uint8Array(
    await crypto.subtle.encrypt({ name: "AES-GCM", iv, additionalData: new TextEncoder().encode(key) }, wk, new TextEncoder().encode(value)),
  );
  const bytes = new Uint8Array(iv.length + ct.length);
  bytes.set(iv, 0);
  bytes.set(ct, iv.length);
  await secretRun("kv", "readwrite", (s) => s.put({ k: key, v: bytes.buffer }));
}
export async function syncSecretGet(key) {
  const rec = await secretRun("kv", "readonly", (s) => s.get(key));
  if (!rec) return null;
  const wk = await wrapKey();
  const bytes = new Uint8Array(rec.v);
  const plain = await crypto.subtle.decrypt(
    { name: "AES-GCM", iv: bytes.subarray(0, 12), additionalData: new TextEncoder().encode(key) },
    wk,
    bytes.subarray(12),
  );
  return new TextDecoder().decode(plain);
}
export async function syncSecretDelete(key) {
  await secretRun("kv", "readwrite", (s) => s.delete(key));
}

async function dirAt(root, segs, create) {
  let d = root;
  for (const s of segs) d = await d.getDirectoryHandle(s, { create });
  return d;
}
const notFound = (e) => e && (e.name === "NotFoundError" || e.name === "TypeMismatchError");

async function putFile(root, path, bytes) {
  const segs = path.split("/");
  const name = segs.pop();
  const dir = await dirAt(root, segs, true);
  let fh;
  try {
    fh = await dir.getFileHandle(name, { create: true });
  } catch (e) {
    if (e && e.name !== "TypeMismatchError") throw e;
    await dir.removeEntry(name, { recursive: true });
    fh = await dir.getFileHandle(name, { create: true });
  }
  const w = await fh.createWritable();
  await w.write(bytes);
  await w.close();
}
async function putDir(root, path) {
  const segs = path.split("/");
  const name = segs.pop();
  const dir = await dirAt(root, segs, true);
  try {
    await dir.getDirectoryHandle(name, { create: true });
  } catch (e) {
    if (e && e.name !== "TypeMismatchError") throw e;
    await dir.removeEntry(name);
    await dir.getDirectoryHandle(name, { create: true });
  }
}
async function removePath(root, path) {
  const segs = path.split("/");
  const name = segs.pop();
  let dir;
  try { dir = await dirAt(root, segs, false); } catch (e) { if (notFound(e)) return; throw e; }
  try { await dir.removeEntry(name, { recursive: true }); } catch (e) { if (!notFound(e)) throw e; }
}

// The checked writes for a user's own folder (`real`): other apps and other tabs edit the same
// files, so a file is written only when it is still the version this tab read (its lastModified,
// `expect`, null for a file the tab never read); otherwise the tab's version goes to `copy`
// beside it and the folder's version comes back to be shown. Nothing on disk is deleted to make
// room for something of another kind, and a file changed on disk is not removed.
async function fileAt(dir, name) {
  try {
    const fh = await dir.getFileHandle(name);
    return { fh, file: await fh.getFile() };
  } catch (e) {
    if (e && e.name === "NotFoundError") return null;
    if (e && e.name === "TypeMismatchError") throw new Error(name + " is a folder on disk");
    throw e;
  }
}
async function writeHandle(fh, bytes) {
  const w = await fh.createWritable();
  await w.write(bytes);
  await w.close();
  return (await fh.getFile()).lastModified;
}
function split(path) {
  const segs = path.split("/");
  return [segs, segs.pop()];
}
async function putFileChecked(root, c) {
  const [segs, name] = split(c.path);
  const dir = await dirAt(root, segs, true);
  const found = await fileAt(dir, name);
  if (found && found.file.lastModified !== c.expect) {
    const [csegs, cname] = split(c.copy);
    const cdir = await dirAt(root, csegs, true);
    const copyModified = await writeHandle(await cdir.getFileHandle(cname, { create: true }), c.bytes);
    return {
      path: c.path, conflict: true, copy: c.copy, copyModified,
      disk: new Uint8Array(await found.file.arrayBuffer()), modified: found.file.lastModified,
    };
  }
  const fh = found ? found.fh : await dir.getFileHandle(name, { create: true });
  return { path: c.path, modified: await writeHandle(fh, c.bytes) };
}
async function putDirChecked(root, path) {
  const [segs, name] = split(path);
  const dir = await dirAt(root, segs, true);
  try {
    await dir.getDirectoryHandle(name, { create: true });
  } catch (e) {
    if (e && e.name === "TypeMismatchError") throw new Error(name + " is a file on disk");
    throw e;
  }
  return { path };
}
async function removeChecked(root, c) {
  const [segs, name] = split(c.path);
  let dir;
  try { dir = await dirAt(root, segs, false); } catch (e) { if (notFound(e)) return { path: c.path, gone: true }; throw e; }
  if (c.expect !== null && c.expect !== undefined) {
    let found = null;
    try { found = await fileAt(dir, name); } catch (_) {}
    if (found && found.file.lastModified !== c.expect) {
      return { path: c.path, kept: true, disk: new Uint8Array(await found.file.arrayBuffer()), modified: found.file.lastModified };
    }
  }
  try { await dir.removeEntry(name, { recursive: true }); } catch (e) { if (!notFound(e)) throw e; }
  return { path: c.path, gone: true };
}

// changes: [{op: "rm" | "dir" | "file", path, bytes?, expect?, copy?}], removals first. Idempotent.
// A whole-tree save is a few hundred files: writes go out a few at a time instead of one
// createWritable/close round trip after another, which on a first visit would take seconds
// while the page waits. The bound keeps the memory and the open-writable count small.
// `real` (a user's folder): every change is checked (above) and reports how it went, one result
// per change ({path, modified} | {path, conflict, copy, copyModified, disk, modified} |
// {path, kept, disk, modified} | {path, gone} | {path, error}); a failed change does not stop
// the others. OPFS (private to this site) is written as it is and returns [].
const WRITE_PARALLEL = 8;
export async function applyChanges(target, name, changes, real) {
  const root = await treeRoot(target, name, true);
  if (real) {
    const results = [];
    const guard = async (c, f) => {
      try { results.push(await f()); } catch (e) { results.push({ path: c.path, error: String((e && e.message) || e) }); }
    };
    for (const c of changes) if (c.op === "rm") await guard(c, () => removeChecked(root, c));
    for (const c of changes) if (c.op === "dir") await guard(c, () => putDirChecked(root, c.path));
    const files = changes.filter((c) => c.op === "file");
    let next = 0;
    const write = async () => {
      while (next < files.length) {
        const c = files[next++];
        await guard(c, () => putFileChecked(root, c));
      }
    };
    await Promise.all(Array.from({ length: Math.min(WRITE_PARALLEL, files.length) }, write));
    return results;
  }
  for (const c of changes) if (c.op === "rm") await removePath(root, c.path);
  for (const c of changes) if (c.op === "dir") await putDir(root, c.path);
  const files = changes.filter((c) => c.op === "file");
  let next = 0;
  const write = async () => {
    while (next < files.length) {
      const c = files[next++];
      await putFile(root, c.path, c.bytes);
    }
  };
  await Promise.all(Array.from({ length: Math.min(WRITE_PARALLEL, files.length) }, write));
  return [];
}

const SKIP_DIRS = new Set(["node_modules", ".git", ".obsidian", ".trash", ".DS_Store"]);
const KEEP_DOT = new Set([".delu", ".delu/library"]);
const MAX_FILE = 32 * 1024 * 1024;
// Every folder and file under the target: [{path, dir, bytes?, modified?}]. `skip` is a path
// (or "") whose subtree is left out; `real` leaves out what is not notes in a user's own folder.
export async function readTree(target, name, skip, real) {
  const root = await treeRoot(target, name, false);
  const out = [];
  async function walk(dir, prefix) {
    const jobs = [];
    for await (const [n, h] of dir.entries()) {
      const path = prefix ? prefix + "/" + n : n;
      if (skip && path === skip) continue;
      if (h.kind === "directory") {
        if (real && (SKIP_DIRS.has(n) || (n.startsWith(".") && !KEEP_DOT.has(n)))) continue;
        out.push({ path, dir: true });
        jobs.push(walk(h, path));
      } else {
        if (real && n.startsWith(".") && n !== ".md") continue;
        jobs.push((async () => {
          const f = await h.getFile();
          if (f.size > MAX_FILE) return;
          out.push({ path, dir: false, bytes: new Uint8Array(await f.arrayBuffer()), modified: f.lastModified });
        })());
      }
    }
    await Promise.all(jobs);
  }
  await walk(root, "");
  out.sort((a, b) => (a.path < b.path ? -1 : 1));
  // Startup mark (src/startup.rs): the browser side of the restore, split from the wasm's seeding.
  window.__deluMark?.("restore:browser", out.length + " files");
  return out;
}
export async function folderIsEmpty(handle) {
  for await (const _ of handle.entries()) return false;
  return true;
}

function idb() {
  return new Promise((resolve, reject) => {
    const r = indexedDB.open(IDB_NAME, 1);
    r.onupgradeneeded = () => r.result.createObjectStore(IDB_STORE);
    r.onsuccess = () => resolve(r.result);
    r.onerror = () => reject(r.error);
  });
}
async function idbRun(mode, f) {
  const db = await idb();
  try {
    return await new Promise((resolve, reject) => {
      const req = f(db.transaction(IDB_STORE, mode).objectStore(IDB_STORE));
      req.onsuccess = () => resolve(req.result);
      req.onerror = () => reject(req.error);
    });
  } finally {
    db.close();
  }
}
export async function pickFolder() {
  try {
    return await window.showDirectoryPicker({ id: "delu-notes", mode: "readwrite" });
  } catch (e) {
    if (e && e.name === "AbortError") return null;
    throw e;
  }
}
export async function saveHandle(h) { await idbRun("readwrite", (s) => s.put(h, FOLDER_KEY)); }
export async function clearHandle() { await idbRun("readwrite", (s) => s.delete(FOLDER_KEY)); }
export async function loadHandle() {
  try { return (await idbRun("readonly", (s) => s.get(FOLDER_KEY))) || null; } catch (_) { return null; }
}
export function handleName(h) { return h.name; }
// "granted", "prompt" or "denied"; `ask` may show the browser's prompt (needs a click).
export async function permission(h, ask) {
  const opts = { mode: "readwrite" };
  try {
    let p = await h.queryPermission(opts);
    if (p !== "granted" && ask) p = await h.requestPermission(opts);
    return p;
  } catch (_) {
    return "denied";
  }
}

let noticeTimer = 0;
export function notice(text) {
  let el = document.getElementById("delu-notice");
  if (!el) {
    el = document.createElement("div");
    el.id = "delu-notice";
    el.setAttribute("role", "status");
    el.style.cssText = "position:fixed;right:16px;bottom:16px;max-width:340px;padding:9px 13px;border-radius:8px;" +
      "font:500 13px/1.4 -apple-system,BlinkMacSystemFont,'Segoe UI',Inter,sans-serif;color:#f4f5f4;background:#2b2e2c;" +
      "box-shadow:0 4px 16px rgba(0,0,0,.3);z-index:10;pointer-events:none;transition:opacity .2s";
    document.body.append(el);
  }
  el.textContent = text;
  el.style.opacity = "1";
  clearTimeout(noticeTimer);
  noticeTimer = setTimeout(() => { el.style.opacity = "0"; }, 7000);
}
