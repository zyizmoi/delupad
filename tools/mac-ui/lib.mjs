// What the flows need and nothing more: a WebDriver client for appium-mac2-driver and a way to see
// where the screen changed. No npm packages.
import { inflateSync } from 'node:zlib';

const SERVER = 'http://127.0.0.1:4723';
const ELEMENT = 'element-6066-11e4-a52e-4f735466cecf';
export const sleep = (ms) => new Promise((done) => setTimeout(done, ms));

async function call(method, path, body, ms = 180000) {
  // A hung call must name itself: the abort alone does not say which one it was.
  const what = method + ' ' + path + (body?.script ? ' ' + body.script + ' ' + JSON.stringify(body.args).slice(0, 80) : '');
  const res = await fetch(SERVER + path, {
    method,
    headers: { 'content-type': 'application/json' },
    body: body === undefined ? undefined : JSON.stringify(body),
    signal: AbortSignal.timeout(ms),
  }).catch((e) => {
    throw new Error(what + ': ' + e.message);
  });
  const json = await res.json().catch(() => ({}));
  if (!res.ok) throw new Error(what + ': ' + String(json.value?.message ?? res.status).slice(0, 300));
  return json.value;
}

export class Session {
  constructor(id) {
    this.id = id;
  }
  static async start() {
    // The first session builds the driver's XCTest runner, which takes minutes.
    const caps = { platformName: 'mac', 'appium:automationName': 'mac2', 'appium:skipAppKill': true,
      'appium:serverStartupTimeout': 1500000 };
    const value = await call('POST', '/session', { capabilities: { alwaysMatch: caps, firstMatch: [{}] } }, 1800000);
    return new Session(value.sessionId);
  }
  path(rest) {
    return '/session/' + this.id + rest;
  }
  end() {
    return call('DELETE', this.path('')).catch(() => {});
  }
  exec(script, args = {}) {
    return call('POST', this.path('/execute/sync'), { script, args: [args] });
  }
  screenshot() {
    return call('GET', this.path('/screenshot'));
  }
  async all(using, value) {
    const found = await call('POST', this.path('/elements'), { using, value });
    return found.map((e) => e[ELEMENT]);
  }
  async find(using, value, ms = 5000) {
    const end = Date.now() + ms;
    for (;;) {
      const found = await this.all(using, value);
      if (found.length) return found[0];
      if (Date.now() > end) throw new Error('not found: ' + value);
      await sleep(100);
    }
  }
  pred(value, ms) {
    return this.find('-ios predicate string', value, ms);
  }
  chain(value, ms) {
    return this.find('-ios class chain', value, ms);
  }
  attr(element, name) {
    return call('GET', this.path('/element/' + element + '/attribute/' + name));
  }
  rect(element) {
    return call('GET', this.path('/element/' + element + '/rect'));
  }
  click(element) {
    return call('POST', this.path('/element/' + element + '/click'), {});
  }
  keys(keys) {
    return this.exec('macos: keys', { keys });
  }
  text(text) {
    return this.keys([...text].map((c) => (c === '\n' ? 'XCUIKeyboardKeyReturn' : c)));
  }
  chord(key, ...held) {
    const flag = { shift: 1 << 1, control: 1 << 2, option: 1 << 3, command: 1 << 4 };
    return this.keys([{ key, modifierFlags: held.reduce((all, name) => all | flag[name], 0) }]);
  }
  /** A menu bar item by its titles: menu('File', 'New note'). */
  async menu(title, item) {
    const bar = '**/XCUIElementTypeMenuBarItem[`title == "' + title + '"`]';
    await this.click(await this.chain(bar));
    await this.click(await this.chain(bar + '/**/XCUIElementTypeMenuItem[`title == "' + item + '"`]'));
  }
}

/** A base64 PNG screenshot as pixels (8-bit RGB or RGBA, which is what XCTest writes). */
export function decode(base64) {
  const png = Buffer.from(base64, 'base64');
  let width = 0, height = 0, bpp = 4;
  const chunks = [];
  for (let at = 8; at < png.length; ) {
    const length = png.readUInt32BE(at), type = png.toString('ascii', at + 4, at + 8);
    const body = png.subarray(at + 8, at + 8 + length);
    if (type === 'IHDR') {
      width = body.readUInt32BE(0);
      height = body.readUInt32BE(4);
      if (body[8] !== 8 || (body[9] !== 2 && body[9] !== 6) || body[12] !== 0) throw new Error('unexpected PNG kind');
      bpp = body[9] === 6 ? 4 : 3;
    }
    if (type === 'IDAT') chunks.push(body);
    at += length + 12;
  }
  const raw = inflateSync(Buffer.concat(chunks)), stride = width * bpp, data = Buffer.alloc(stride * height);
  for (let y = 0; y < height; y++) {
    const filter = raw[y * (stride + 1)];
    for (let x = 0; x < stride; x++) {
      const a = x >= bpp ? data[y * stride + x - bpp] : 0;
      const b = y ? data[(y - 1) * stride + x] : 0;
      const c = x >= bpp && y ? data[(y - 1) * stride + x - bpp] : 0;
      let v = raw[y * (stride + 1) + 1 + x];
      if (filter === 1) v += a;
      else if (filter === 2) v += b;
      else if (filter === 3) v += (a + b) >> 1;
      else if (filter === 4) {
        const p = a + b - c, pa = Math.abs(p - a), pb = Math.abs(p - b), pc = Math.abs(p - c);
        v += pa <= pb && pa <= pc ? a : pb <= pc ? b : c;
      }
      data[y * stride + x] = v & 255;
    }
  }
  return { width, height, bpp, data };
}

/**
 * The box, in screen points, of what differs strongly between two screenshots inside `area`: a
 * selection's highlight, not the faint shadow of the bar above it. Null when nothing does.
 */
export function changed(before, after, area, screenWidth) {
  const a = decode(before), b = decode(after);
  const scale = a.width / screenWidth;
  let x0 = Infinity, y0 = Infinity, x1 = -1, y1 = -1;
  for (let y = Math.round(area.y * scale); y < Math.round((area.y + area.height) * scale); y++) {
    for (let x = Math.round(area.x * scale); x < Math.round((area.x + area.width) * scale); x++) {
      const i = (y * a.width + x) * a.bpp;
      const difference = Math.abs(a.data[i] - b.data[i]) + Math.abs(a.data[i + 1] - b.data[i + 1])
        + Math.abs(a.data[i + 2] - b.data[i + 2]);
      if (difference <= 60) continue;
      x0 = Math.min(x0, x);
      x1 = Math.max(x1, x);
      y0 = Math.min(y0, y);
      y1 = Math.max(y1, y);
    }
  }
  if (x1 < 0) return null;
  return { x: x0 / scale, y: y0 / scale, width: (x1 - x0 + 1) / scale, height: (y1 - y0 + 1) / scale };
}
