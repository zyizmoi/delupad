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
