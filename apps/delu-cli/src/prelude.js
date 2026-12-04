// The script API of `delu run`, over one native call: __q(op, argsJson)
// runs a Session operation and answers {ok} or {error}. Kept thin on
// purpose: every method here is a command of the CLI under another name.
"use strict";
const __call = (op, args) => {
  const r = JSON.parse(__q(op, JSON.stringify(args ?? {})));
  if (r.error) { const e = new Error(r.error.message); e.code = r.error.code; if (r.error.hint) e.hint = r.error.hint; throw e; }
  return r.ok;
};
const __anchor = (x) => x == null ? undefined : typeof x === "object" ? (x.id ?? x.ref) : String(x);
const __where = (w) => {
  if (w == null || w === "end") return { to: "end" };
  if (w === "start") return { to: "start" };
  if (typeof w === "object" && !w.id && !w.ref) {
    const o = {};
    for (const k of ["after", "before", "into"]) if (w[k] != null) o[k] = __anchor(w[k]);
    if (w.endOf != null) o.end_of = __anchor(w.endOf);
    if (w.to) o.to = w.to;
    if (Object.keys(o).length) return o;
  }
  throw Object.assign(new TypeError(`where: use "start", "end", {after: ref}, {before: ref}, {into: ref} or {endOf: heading}`), { code: "bad_args" });
};
const __fmt = (v) => typeof v === "string" ? v : v === undefined ? "undefined" : JSON.stringify(v);
globalThis.console = { log: (...a) => __print(a.map(__fmt).join(" ")), info: (...a) => __print(a.map(__fmt).join(" ")), warn: (...a) => __print(a.map(__fmt).join(" ")), error: (...a) => __print(a.map(__fmt).join(" ")) };
globalThis.print = console.log;

class Doc {
  constructor(info) { Object.assign(this, info); }
  _call(op, a = {}) { return __call(op, { ...a, doc: this.key }); }
  outline() { return this._call("outline"); }
  markdown(at, o = {}) { return this._call("read", { as: "md", at: __anchor(at), section: o.section, heading: o.heading }).text; }
  text(at, o = {}) { return this._call("read", { as: "text", at: __anchor(at), section: o.section, heading: o.heading }).text; }
  blocks(f = {}) { return this._call("blocks", { kind: f.kind, grep: f.grep, done: f.done, at: __anchor(f.within) }).blocks; }
  block(at) { return this._call("read", { as: "json", at: __anchor(at) }).blocks[0]; }
  section(at) { return this._call("read", { as: "json", at: __anchor(at), section: true }).blocks; }
  insert(md, where) { return this._call("insert", { md, ...__where(where) }).inserted; }
  append(md) { return this.insert(md, "end"); }
  prepend(md) { return this.insert(md, "start"); }
  replace(at, md, o = {}) { return this._call("replace", { at: __anchor(at), md, section: o.section }).inserted; }
  remove(at, o = {}) { return this._call("remove", { at: __anchor(at), section: o.section }).removed; }
  move(at, where, o = {}) { return this._call("move", { at: __anchor(at), ...__where(where), section: o.section }).moved; }
  setText(at, text) { this._call("set", { at: __anchor(at), text }); }
  setDone(at, done = true) { this._call("set", { at: __anchor(at), done }); }
  setKind(at, kind) { this._call("set", { at: __anchor(at), kind }); }
  rename(title) { this._call("rename", { title }); }
  moveTo(folder, o = {}) { this._call("mv", { folder: folder ?? (o.before || o.after || o.to ? undefined : "/"), before: o.before, after: o.after, to: o.to }); }
  trash() { this._call("trash"); }
  pin(on = true) { this._call(on ? "pin" : "unpin"); }
  duplicate(title) { this._call("duplicate", { title }); }
  links() { return this._call("links"); }
  history(version) { return this._call("history", { version: version == null ? undefined : String(version) }); }
  restore(version) { this._call("restore", { version: String(version) }); }
  saveVersion(label) { this._call("version_save", { label }); }
  labelVersion(version, label) { this._call("version_label", { version: String(version), label }); }
  deleteVersions(versions) { this._call("version_delete", { versions: [].concat(versions).map(String) }); }
  copyVersion(version, title) { this._call("version_copy", { version: String(version), title }); }
  info() { return this._call("info"); }
  props(p = {}) { return this._call("props", { icon: p.icon, cover: p.cover, cover_x: p.coverX, cover_y: p.coverY, width: p.width, reading: p.reading, refs: p.refs, outline: p.outline, info_row: Array.isArray(p.infoRow) ? p.infoRow.join(",") : p.infoRow }); }
  convert(to, o = {}) { return this._call("convert", { to, force: o.force }); }
  style(at, s = {}) { this._call("set", { at: __anchor(at), align: s.align, bg: s.bg, color: s.color, highlight: s.highlight }); }
  replaceText(find, withText, o = {}) { return this._call("replace_text", { find, with: withText ?? "", regex: o.regex }).replaced; }
  tidySpacing() { return this._call("tidy_spacing").spaces; }
}

globalThis.lib = {
  ls(folder, o = {}) { if (typeof folder === "object" && folder) { o = folder; folder = o.folder; } return __call("ls", { folder, recursive: o.recursive, kind: o.kind }); },
  find(query, o = {}) { return __call("find", { query, folder: o.folder ?? o.in, limit: o.limit }); },
  doc(path, o = {}) { return new Doc(__call("load", { doc: path, rev: o.rev })); },
  create(title, o = {}) { const r = __call("create", { title, folder: o.folder ?? o.in, md: o.md, markdown: o.markdown, kind: o.kind }); return r.key ? new Doc(r) : r; },
  mkdir(name, o = {}) { return __call("mkdir", { name, folder: o.folder ?? o.in }); },
  check() { return __call("check"); },
  trash() { return __call("trash_list").items; },
  untrash(name) { return __call("untrash", { name }); },
  purge(name, o = {}) { return __call("trash_purge", name === true || name === "all" ? { all: true, force: o.force } : { name, force: o.force }).purge; },
  // folders and documents alike, by path (a folder ends in "/")
  rename(path, title) { return __call("rename", { doc: path, title }); },
  move(path, folder, o = {}) { return __call("mv", { doc: path, folder, before: o.before, after: o.after, to: o.to }); },
  remove(path) { return __call("trash", { doc: path }); },
  pin(path, on = true) { return __call(on ? "pin" : "unpin", { doc: path }); },
  duplicate(path, title) { return __call("duplicate", { doc: path, title }); },
  info(path) { return __call("info", { doc: path }); },
  settings(s = {}) { return __call("settings", { folder: s.folder ?? s.in, trash_days: s.trashDays, history_limit: s.historyLimit }); },
  unusedAssets() { return __call("assets").unused; },
  call: __call,
};

globalThis.help = (name) => {
  const g = __guide();
  const api = g.slice(g.indexOf("## Script API"), g.indexOf("## ", g.indexOf("## Script API") + 3));
  if (!name) return __print(api.trim());
  const lines = api.split("\n").filter((l) => l.includes(name));
  __print(lines.length ? lines.join("\n") : `no API entry mentions ${name}; help() lists them all`);
};
