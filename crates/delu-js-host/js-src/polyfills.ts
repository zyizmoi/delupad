// Delu JS host polyfills for QuickJS: the web APIs the AI SDK expects, minus fetch transport
// (provided by the Rust host as __hostFetch) and timers (__hostSleep) and randomness (__hostRandom).
import { ReadableStream, WritableStream, TransformStream, ByteLengthQueuingStrategy, CountQueuingStrategy } from "web-streams-polyfill";
import "core-js/stable/url";
import "core-js/stable/url-search-params";
import "core-js/stable/structured-clone";

const g: any = globalThis;
declare const __hostFetch: (method: string, url: string, headersJson: string, body: string | null) => Promise<string>;
declare const __hostSleep: (ms: number) => Promise<void>;
declare const __hostRandom: (n: number) => ArrayBuffer;
declare const __hostLog: (level: string, msg: string) => void;

// ---- microtask / perf / console ----
g.queueMicrotask ??= (cb: () => void) => { Promise.resolve().then(cb); };
const t0 = Date.now();
g.performance ??= { now: () => Date.now() - t0, timeOrigin: t0 };
g.self ??= g;
g.console = Object.fromEntries(["log", "info", "warn", "error", "debug"].map((l) => [l, (...a: unknown[]) => __hostLog(l, a.map((x) => (typeof x === "string" ? x : safeJson(x))).join(" "))]));
function safeJson(x: unknown) { try { return JSON.stringify(x); } catch { return String(x); } }

// ---- streams ----
g.ReadableStream = ReadableStream; g.WritableStream = WritableStream; g.TransformStream = TransformStream;
g.ByteLengthQueuingStrategy = ByteLengthQueuingStrategy; g.CountQueuingStrategy = CountQueuingStrategy;

// ---- text encoding (UTF-8 only) ----
class TextEncoderPoly {
  readonly encoding = "utf-8";
  encode(s = ""): Uint8Array {
    const out: number[] = [];
    for (const ch of String(s)) {
      let c = ch.codePointAt(0)!;
      if (c >= 0xd800 && c <= 0xdfff) c = 0xfffd;
      if (c < 0x80) out.push(c);
      else if (c < 0x800) out.push(0xc0 | (c >> 6), 0x80 | (c & 63));
      else if (c < 0x10000) out.push(0xe0 | (c >> 12), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
      else out.push(0xf0 | (c >> 18), 0x80 | ((c >> 12) & 63), 0x80 | ((c >> 6) & 63), 0x80 | (c & 63));
    }
    return Uint8Array.from(out);
  }
}
class TextDecoderPoly {
  readonly encoding = "utf-8";
  private pending: number[] = [];
  constructor(_label = "utf-8", private opts: { fatal?: boolean; ignoreBOM?: boolean } = {}) {}
  decode(input?: ArrayBuffer | ArrayBufferView, o: { stream?: boolean } = {}): string {
    const bytes = input === undefined ? new Uint8Array(0) : input instanceof ArrayBuffer ? new Uint8Array(input) : new Uint8Array(input.buffer, input.byteOffset, input.byteLength);
    const b = this.pending.length ? Uint8Array.from([...this.pending, ...bytes]) : bytes;
    this.pending = [];
    let out = ""; let i = 0;
    while (i < b.length) {
      const c = b[i]; let need = 0; let cp = 0;
      if (c < 0x80) { out += String.fromCharCode(c); i++; continue; }
      else if (c >= 0xc2 && c < 0xe0) { need = 1; cp = c & 31; }
      else if (c >= 0xe0 && c < 0xf0) { need = 2; cp = c & 15; }
      else if (c >= 0xf0 && c < 0xf5) { need = 3; cp = c & 7; }
      else { out += "\ufffd"; i++; continue; }
      if (i + need >= b.length) {
        if (o.stream) { this.pending = Array.from(b.subarray(i)); break; }
        out += "\ufffd"; break;
      }
      let ok = true;
      for (let k = 1; k <= need; k++) { const n = b[i + k]; if ((n & 0xc0) !== 0x80) { ok = false; break; } cp = (cp << 6) | (n & 63); }
      if (!ok) { out += "\ufffd"; i++; continue; }
      out += String.fromCodePoint(cp); i += need + 1;
    }
    if (!o.stream && this.pending.length) { out += "\ufffd"; this.pending = []; }
    return !this.opts.ignoreBOM && out.charCodeAt(0) === 0xfeff ? out.slice(1) : out;
  }
}
g.TextEncoder = TextEncoderPoly; g.TextDecoder = TextDecoderPoly;
g.TextDecoderStream = class { readable: any; writable: any; constructor(l?: string, o?: any) { const d = new TextDecoderPoly(l, o); const t = new TransformStream({ transform(c: any, ctl: any) { const s = d.decode(c, { stream: true }); if (s) ctl.enqueue(s); }, flush(ctl: any) { const s = d.decode(); if (s) ctl.enqueue(s); } }); this.readable = t.readable; this.writable = t.writable; } };
g.TextEncoderStream = class { readable: any; writable: any; constructor() { const e = new TextEncoderPoly(); const t = new TransformStream({ transform(c: any, ctl: any) { ctl.enqueue(e.encode(c)); } }); this.readable = t.readable; this.writable = t.writable; } };

// ---- base64 ----
const B64 = "ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
g.btoa ??= (s: string) => { let o = ""; for (let i = 0; i < s.length; i += 3) { const a = s.charCodeAt(i), b = s.charCodeAt(i + 1), c = s.charCodeAt(i + 2); o += B64[a >> 2] + B64[((a & 3) << 4) | ((b || 0) >> 4)] + (i + 1 < s.length ? B64[((b & 15) << 2) | ((c || 0) >> 6)] : "=") + (i + 2 < s.length ? B64[c & 63] : "="); } return o; };
g.atob ??= (s: string) => { s = s.replace(/[=\s]/g, ""); let o = ""; let bits = 0, n = 0; for (const ch of s) { bits = (bits << 6) | B64.indexOf(ch); n += 6; if (n >= 8) { n -= 8; o += String.fromCharCode((bits >> n) & 255); } } return o; };

// ---- events / abort ----
class EventPoly { type: string; defaultPrevented = false; target: any = null; constructor(type: string, _i?: any) { this.type = type; } preventDefault() { this.defaultPrevented = true; } }
class EventTargetPoly {
  private l = new Map<string, Set<any>>();
  addEventListener(t: string, f: any, o?: any) {
    if (!f) return; let s = this.l.get(t); if (!s) this.l.set(t, (s = new Set()));
    if (o?.once) { const w = (e: any) => { s!.delete(w); (f.call ? f : f.handleEvent).call(this, e); }; s.add(w); } else s.add(f);
  }
  removeEventListener(t: string, f: any) { this.l.get(t)?.delete(f); }
  dispatchEvent(e: any) { e.target = this; for (const f of [...(this.l.get(e.type) ?? [])]) (f.call ? f.call(this, e) : f.handleEvent(e)); const h = (this as any)["on" + e.type]; if (typeof h === "function") h.call(this, e); return !e.defaultPrevented; }
}
class DOMExceptionPoly extends Error { code = 0; constructor(m = "", public name = "Error") { super(m); Object.defineProperty(this, "name", { value: name }); this.code = name === "AbortError" ? 20 : name === "TimeoutError" ? 23 : 0; } }
class AbortSignalPoly extends EventTargetPoly {
  aborted = false; reason: any = undefined; onabort: any = null;
  throwIfAborted() { if (this.aborted) throw this.reason; }
  static abort(r?: any) { const s = new AbortSignalPoly(); s._abort(r); return s; }
  static timeout(ms: number) { const s = new AbortSignalPoly(); __hostSleep(ms).then(() => s._abort(new DOMExceptionPoly("The operation timed out.", "TimeoutError"))); return s; }
  static any(sigs: AbortSignalPoly[]) { const s = new AbortSignalPoly(); for (const x of sigs) { if (x.aborted) { s._abort(x.reason); break; } x.addEventListener("abort", () => s._abort(x.reason)); } return s; }
  _abort(r?: any) { if (this.aborted) return; this.aborted = true; this.reason = r ?? new DOMExceptionPoly("This operation was aborted", "AbortError"); this.dispatchEvent(new EventPoly("abort")); }
}
class AbortControllerPoly { signal = new AbortSignalPoly(); abort(r?: any) { this.signal._abort(r); } }
Object.assign(g, { Event: EventPoly, EventTarget: EventTargetPoly, DOMException: DOMExceptionPoly, AbortSignal: AbortSignalPoly, AbortController: AbortControllerPoly });

// ---- timers (backed by host sleep) ----
let tid = 1; const live = new Map<number, { cancelled: boolean }>();
function timer(cb: (...a: any[]) => void, ms: number, args: any[], repeat: boolean) {
  const id = tid++; const st = { cancelled: false }; live.set(id, st);
  const arm = () => __hostSleep(Math.max(0, Number(ms) || 0)).then(() => { if (st.cancelled) return; if (repeat) { cb(...args); if (!st.cancelled) arm(); } else { live.delete(id); cb(...args); } });
  arm(); return id;
}
g.setTimeout = (cb: any, ms = 0, ...a: any[]) => timer(cb, ms, a, false);
g.setInterval = (cb: any, ms = 0, ...a: any[]) => timer(cb, ms, a, true);
g.clearTimeout = g.clearInterval = (id: number) => { const s = live.get(id); if (s) { s.cancelled = true; live.delete(id); } };

// ---- crypto ----
g.crypto ??= {};
g.crypto.getRandomValues = (a: ArrayBufferView) => { const r = new Uint8Array(__hostRandom(a.byteLength)); new Uint8Array(a.buffer, a.byteOffset, a.byteLength).set(r); return a; };
g.crypto.randomUUID = () => { const b = new Uint8Array(__hostRandom(16)); b[6] = (b[6] & 15) | 0x40; b[8] = (b[8] & 63) | 0x80; const h = [...b].map((x) => x.toString(16).padStart(2, "0")); return `${h.slice(0, 4).join("")}-${h.slice(4, 6).join("")}-${h.slice(6, 8).join("")}-${h.slice(8, 10).join("")}-${h.slice(10).join("")}`; };

// ---- fetch: Headers, Request-lite, Response, fetch ----
class HeadersPoly {
  private m = new Map<string, string>();
  constructor(init?: any) { if (!init) return; if (init instanceof HeadersPoly) init.forEach((v, k) => this.append(k, v)); else if (Array.isArray(init)) init.forEach(([k, v]) => this.append(k, v)); else for (const k of Object.keys(init)) this.append(k, init[k]); }
  append(k: string, v: string) { k = k.toLowerCase(); const o = this.m.get(k); this.m.set(k, o === undefined ? String(v) : o + ", " + v); }
  set(k: string, v: string) { this.m.set(k.toLowerCase(), String(v)); }
  get(k: string) { return this.m.get(k.toLowerCase()) ?? null; }
  has(k: string) { return this.m.has(k.toLowerCase()); }
  delete(k: string) { this.m.delete(k.toLowerCase()); }
  forEach(f: (v: string, k: string, h: any) => void) { this.m.forEach((v, k) => f(v, k, this)); }
  entries() { return this.m.entries(); } keys() { return this.m.keys(); } values() { return this.m.values(); }
  [Symbol.iterator]() { return this.m.entries(); }
}
async function toBytes(body: any): Promise<Uint8Array | null> {
  if (body == null) return null;
  if (typeof body === "string") return new TextEncoderPoly().encode(body);
  if (body instanceof Uint8Array) return body;
  if (body instanceof ArrayBuffer) return new Uint8Array(body);
  if (ArrayBuffer.isView(body)) return new Uint8Array(body.buffer, body.byteOffset, body.byteLength);
  if (body instanceof URLSearchParams) return new TextEncoderPoly().encode(body.toString());
  if (body instanceof ReadableStream) { const parts: Uint8Array[] = []; const r = body.getReader(); for (;;) { const { done, value } = await r.read(); if (done) break; parts.push(value as Uint8Array); } return concat(parts); }
  throw new TypeError("unsupported body type");
}
function concat(parts: Uint8Array[]) { let n = 0; for (const p of parts) n += p.length; const o = new Uint8Array(n); let k = 0; for (const p of parts) { o.set(p, k); k += p.length; } return o; }
class ResponsePoly {
  status: number; statusText: string; headers: HeadersPoly; ok: boolean; url = ""; redirected = false; type = "basic"; bodyUsed = false; body: any;
  constructor(body?: any, init: { status?: number; statusText?: string; headers?: any } = {}) {
    this.status = init.status ?? 200; this.statusText = init.statusText ?? ""; this.ok = this.status >= 200 && this.status < 300; this.headers = new HeadersPoly(init.headers);
    if (body == null) this.body = null;
    else if (body instanceof ReadableStream) this.body = body;
    else { const p = toBytes(body); this.body = new ReadableStream({ async start(c: any) { const b = await p; if (b && b.length) c.enqueue(b); c.close(); } }); }
  }
  private async bytes() { if (this.bodyUsed) throw new TypeError("body already used"); this.bodyUsed = true; return this.body ? (await toBytes(this.body))! : new Uint8Array(0); }
  async arrayBuffer() { const b = await this.bytes(); return b.buffer.slice(b.byteOffset, b.byteOffset + b.byteLength); }
  async text() { return new TextDecoderPoly().decode(await this.bytes()); }
  async json() { return JSON.parse(await this.text()); }
  clone() { if (!this.body) return new ResponsePoly(null, this); const [a, b] = this.body.tee(); this.body = a; return new ResponsePoly(b, this); }
}
class RequestPoly {
  url: string; method: string; headers: HeadersPoly; signal: any; body: any;
  constructor(input: any, init: any = {}) {
    const base = input instanceof RequestPoly ? input : null;
    this.url = String(base ? base.url : input instanceof URL ? input.href : input); this.method = (init.method ?? base?.method ?? "GET").toUpperCase();
    this.headers = new HeadersPoly(init.headers ?? base?.headers); this.signal = init.signal ?? base?.signal ?? null; this.body = init.body ?? base?.body ?? null;
  }
}
function binStr(b: Uint8Array) { let s = ""; for (let i = 0; i < b.length; i += 8192) s += String.fromCharCode.apply(null, b.subarray(i, i + 8192) as any); return s; }
g.Headers = HeadersPoly; g.Response = ResponsePoly; g.Request = RequestPoly;
g.fetch = async (input: any, init: any = {}) => {
  const req = new RequestPoly(input, init);
  const sig = req.signal; if (sig?.aborted) throw sig.reason;
  const body = await toBytes(req.body);
  const hs: [string, string][] = []; req.headers.forEach((v, k) => hs.push([k, v]));
  const call = __hostFetch(req.method, req.url, JSON.stringify(hs), body ? binStr(body) : null);
  const res: any = JSON.parse(await (sig ? Promise.race([call, new Promise((_, rej) => sig.addEventListener("abort", () => rej(sig.reason)))]) : call));
  if (!res[0]) throw new TypeError("fetch failed");
  const bytes = new Uint8Array(res[2].length); for (let i = 0; i < bytes.length; i++) bytes[i] = res[2].charCodeAt(i);
  const out = new ResponsePoly(bytes, { status: res[0], headers: JSON.parse(res[1]) });
  out.url = req.url; return out;
};
