// What the Android flows need: the phone over adb, Appium's UiAutomator2 driver for the names a screen
// reader gets, and a guard in front of every tap and key. No npm packages.
import { execFileSync } from 'node:child_process';
import { deflateSync } from 'node:zlib';
import { sleep, webdriver } from '../mac-ui/shared.mjs';
import { decode } from '../mac-ui/lib.mjs';

const env = process.env;
const library = env.ANDROID_UI_LIBRARY ?? 'QA library';
export const settings = {
  /** The phone, as `adb devices` names it. */
  serial: env.ANDROID_UI_SERIAL,
  app: env.ANDROID_UI_APP ?? 'app.delu.pad.nightly',
  /** The library the flows write their notes in, and its folder on the phone. */
  library,
  folder: env.ANDROID_UI_FOLDER ?? '/sdcard/Documents/' + library,
  /** A second library to switch to and back. Nothing is written in it. */
  other: env.ANDROID_UI_OTHER_LIBRARY ?? 'Demo',
  server: env.ANDROID_UI_SERVER ?? 'http://127.0.0.1:4723',
};
const { serial, app, folder, server } = settings;

/** Something else is on the phone: the run ends here and nothing more is touched. */
export class Stop extends Error {}

const call = webdriver(server);
const quote = (text) => "'" + String(text).replaceAll("'", "'\\''") + "'";
const run = (args, options) => {
  try {
    return execFileSync('adb', ['-s', serial, ...args], { maxBuffer: 1 << 26, stdio: 'pipe', ...options });
  } catch (e) {
    if (/device .*(not found|offline|unauthorized)/.test(String(e.stderr))) throw new Stop('the phone is gone from adb');
    throw e;
  }
};
const adb = (command) => run(['shell', command], { encoding: 'utf8' });

// ---- The guard ----

// In the phone's shell, so that nothing can come to the front between the look and the tap. `g` passes only
// with the app's window in focus and neither the notification shade nor a banner over it. Given a point, the
// frontmost window that takes touches there, as the input system lists them, must be the app's or the
// keyboard's: a system window that takes no focus, such as the clipboard preview, can cover a button.
const UNDER = 'awk -v x="$1" -v y="$2" \'BEGIN {ma=1; md=1} '
  // The windows are listed as on an upright phone: turn the point back through the display's transform.
  + '!w && /logicalSize=/ {L=1; next} L==1 && /transform/ {L = /IDENTITY/ ? 0 : 2; next} '
  + 'L==2 {ma=$1; mb=$2; tx=$3; L=3; next} L==3 {mc=$1; md=$2; ty=$3; L=0; next} '
  + '/^ +Windows:$/ && !seen {w=1; seen=1; match($0, /^ */); d=RLENGTH; '
  + 'px = ma*(x-tx) + mc*(y-ty); py = mb*(x-tx) + md*(y-ty); next} '
  + 'w && /[^ ]/ { match($0, /^ */); if (RLENGTH <= d) exit } '
  + 'w && /^ +[0-9]+: name=/ { c=$0; sub(/.*inputConfig=/, "", c); sub(/, alpha=.*/, "", c); '
  + 'if (c ~ /NOT_VISIBLE|NO_INPUT_CHANNEL|NOT_TOUCHABLE|SPY/) next; '
  + 'r=$0; sub(/.*touchableRegion=/, "", r); sub(/, ownerPid=.*/, "", r); n=split(r, q, "|"); '
  + 'for (i=1; i<=n; i++) { gsub(/[^0-9-]+/, " ", q[i]); split(q[i], p, " "); '
  + 'if (px>=p[1]+0 && px<p[3]+0 && py>=p[2]+0 && py<p[4]+0) { sub(/.*: name=/, ""); sub(/, id=.*/, ""); print; exit } } }\'';
const GUARD = 'g() { d=$(dumpsys window); case "$(echo "$d" | grep mCurrentFocus)" in *" ' + app + '/"*) ;; '
  + '*) return 1;; esac; echo "$d" | awk \'/Window #[0-9]+ Window.* NotificationShade}:/{f=1;next} '
  + '/Window #[0-9]+ Window/{f=0} f && /isVisible=true/{bad=1} END{exit bad}\' || return 1; '
  + '[ -z "$1" ] && return 0; u=$(dumpsys input | ' + UNDER + '); '
  + 'case "$u" in *" ' + app + '/"*|*InputMethod*) ;; *) echo "UNDER $u"; return 1;; esac; }; ';

export const front = () => adb('dumpsys window | grep mCurrentFocus | grep -v null || true').trim();
export const inFront = () => front().includes(' ' + app + '/');

/** `input` commands (tap, swipe, keyevent), each sent only if the guard passes right before it. */
export function input(...commands) {
  // The point a tap or a swipe starts at; a key event has none.
  const at = (c) => /^(?:tap|swipe) (\d+) (\d+)/.exec(c)?.slice(1).join(' ') ?? '';
  const script = GUARD + commands.map((c) => 'g ' + at(c) + ' || { echo REFUSED; exit 0; }; input ' + c).join('; ');
  const said = adb(script);
  if (said.includes('REFUSED')) {
    const under = /UNDER (.*)/.exec(said)?.[1];
    throw new Stop('the app is not alone in front: ' + (under === undefined ? front() : 'under the finger: ' + under));
  }
}

// ---- The app ----

const resolve = (args) => adb('cmd package resolve-activity --brief ' + args + ' | tail -n 1').trim();
let activity, launcher;
/** Ends the run unless the phone is awake, unlocked and showing its home screen or the app. */
export function mayOpen() {
  launcher ??= resolve('-a android.intent.action.MAIN -c android.intent.category.HOME').split('/')[0];
  const seen = front();
  if (!seen.includes(' ' + launcher + '/') && !seen.includes(' ' + app + '/')) throw new Stop('something else is in front: ' + seen);
}
export function start() {
  mayOpen();
  activity ??= resolve(app);
  adb('am start -W -n ' + activity);
}
export function forceStop() {
  mayOpen();
  adb('am force-stop ' + app);
}
export const atHome = () => front().includes(' ' + launcher + '/');

/** Android's preview of what was just copied, over the bottom left of the screen for a few seconds. */
export const previewShowing = () => adb('dumpsys window windows').includes(' ClipboardOverlay}');

// ---- Notes, as files ----

/** The file of the note titled `title`, whatever case the keyboard gave it. */
const path = (title) => {
  const name = adb('ls ' + quote(folder)).split('\n').find((f) => f.toLowerCase() === title.toLowerCase() + '.md');
  return name ? folder + '/' + name : null;
};
export const readNote = (title) => {
  const file = path(title);
  if (file === null) return null;
  try {
    return adb('cat ' + quote(file) + ' 2>/dev/null');
  } catch (e) {
    if (e instanceof Stop) throw e;
    // On the phone's shared storage a file being saved over can be missing for a moment: look again.
    return null;
  }
};
/** Only ever for a note this run made. */
export const removeNote = (title) => {
  const file = path(title);
  if (file) adb('rm ' + quote(file));
};

// ---- What is on screen ----

let session;
export async function connect() {
  // Once its three helpers are on the phone, the driver has nothing to set up: skipping that keeps it from
  // installing, granting permissions or adding battery exceptions again.
  const ready = ['io.appium.settings', 'io.appium.uiautomator2.server', 'io.appium.uiautomator2.server.test']
    .every((id) => adb('pm list packages ' + id).split('\n').includes('package:' + id));
  const caps = {
    platformName: 'Android', 'appium:automationName': 'UiAutomator2', 'appium:udid': serial,
    'appium:appPackage': app, 'appium:noReset': true, 'appium:suppressKillServer': true, 'appium:skipUnlock': true,
    'appium:autoLaunch': false, 'appium:skipLogcatCapture': true, 'appium:newCommandTimeout': 600,
    'appium:skipDeviceInitialization': ready, 'appium:skipServerInstallation': ready,
    // Empty: never grant its helper the mock location.
    'appium:mockLocationApp': '',
    // The keyboard is a window of its own.
    'appium:settings[enableMultiWindows]': true,
  };
  const value = await call('POST', '/session', { capabilities: { alwaysMatch: caps, firstMatch: [{}] } }, 600000);
  session = '/session/' + value.sessionId;
}
export const disconnect = () => session && call('DELETE', session).catch(() => {});
/**
 * Puts text on the clipboard from the driver's own app, another one than the app under test. There is no
 * reading it back here: the driver's `getClipboard` switches the phone to its own keyboard to do that.
 */
export const setClipboard = (text) => call('POST', session + '/execute/sync', {
  script: 'mobile: setClipboard',
  args: [{ content: Buffer.from(text).toString('base64'), contentType: 'plaintext' }],
});

const ENTITIES = { amp: '&', lt: '<', gt: '>', quot: '"', apos: "'" };
const unescape = (text) => text.replace(/&(#x?[0-9a-fA-F]+|\w+);/g, (whole, name) => {
  if (name[0] !== '#') return ENTITIES[name] ?? whole;
  return String.fromCodePoint(name[1] === 'x' ? parseInt(name.slice(2), 16) : Number(name.slice(1)));
});

/** Every node on screen, as the driver's page source gives it. */
async function source() {
  const xml = await call('GET', session + '/source');
  return [...xml.matchAll(/<[\w.$]+ ([^>]*?)\/?>/g)].flatMap(([, inside]) => {
    const a = Object.fromEntries([...inside.matchAll(/([\w-]+)="([^"]*)"/g)].map(([, k, v]) => [k, unescape(v)]));
    if (!a.bounds) return [];
    const [x1, y1, x2, y2] = a.bounds.match(/-?\d+/g).map(Number);
    return [{ package: a.package, id: a['resource-id']?.split('/').pop(), type: a.class?.split('.').pop(),
      name: a['content-desc'] ?? '', text: a.text ?? '', checked: a.checked === 'true',
      x1, y1, x2, y2, x: Math.round((x1 + x2) / 2), y: Math.round((y1 + y2) / 2) }];
  });
}

/** The app's own nodes: the names a screen reader gets. */
export const tree = async () => (await source()).filter((n) => n.package === app);
/** A node of the app by its name; `type` is Button, TextView, EditText, View or MenuItem. */
export const named = (nodes, name, type = 'Button') => nodes.find((n) => n.name === name && n.type === type);
export const find = async (name, type) => named(await tree(), name, type);

/** Waits for a node with this name. */
export async function wait(name, type = 'Button', ms = 8000) {
  const end = Date.now() + ms;
  for (;;) {
    const node = await find(name, type);
    if (node) return node;
    if (Date.now() > end) throw new Error('not on screen: ' + type + ' "' + name + '"');
    await sleep(150);
  }
}

/**
 * Waits for the node `pick` chooses to be in the same place twice running: a tap on a drawer or menu that
 * is still sliding in lands on something else.
 */
export async function still(what, pick, ms = 8000) {
  const end = Date.now() + ms;
  let last;
  for (;;) {
    const node = pick(await tree());
    if (node && node.x1 === last?.x1 && node.y1 === last?.y1) return node;
    last = node;
    if (Date.now() > end) throw new Error('not on screen: ' + what);
    await sleep(100);
  }
}

// ---- Fingers ----

export const tap = (x, y) => input(`tap ${Math.round(x)} ${Math.round(y)}`);
export const press = async (name, type = 'Button') => {
  const node = await still(type + ' "' + name + '"', (nodes) => named(nodes, name, type));
  tap(node.x, node.y);
};
export const hold = (x, y) => input(`swipe ${x} ${y} ${x} ${y} 800`);
export const swipe = (x1, y1, x2, y2, ms = 300) => input(`swipe ${x1} ${y1} ${x2} ${y2} ${ms}`);
export const home = () => input('keyevent HOME');
/** The phone's Back gesture: a swipe in from the left edge. */
export const back = () => swipe(2, 1200, 600, 1200, 150);

// ---- Where a flow starts ----

/** The drawer, from whatever screen the app is on. Nothing is tapped unless its button is on screen. */
async function drawer() {
  const end = Date.now() + 15000;
  for (;;) {
    const nodes = await tree();
    if (named(nodes, 'Search or do anything')) return;
    if (named(nodes, 'Show sidebar')) break;
    if (Date.now() > end) throw new Error('no way to the library from this screen: nothing was tapped');
    await sleep(150);
  }
  await press('Show sidebar');
  await wait('Search or do anything');
}

/** Chooses library `name` with the button at the top of the drawer. */
export async function chooseLibrary(name) {
  await drawer();
  const current = await still('a library button', (nodes) =>
    named(nodes, settings.library) ?? named(nodes, settings.other));
  if (current.name === name) return;
  tap(current.x, current.y);
  await press(name, 'MenuItem');
  await wait(name);
}

/** The library's own row in the drawer: its name, then how many files it holds. */
const libraryRow = (nodes) => nodes.find((n) => n.type === 'Button'
  && n.name.startsWith(settings.library + ' ') && /^[\d,]+$/.test(n.name.slice(settings.library.length + 1)));

/**
 * The library's own screen, from wherever the app opens (it opens the last note), by what a person taps.
 * Ends with the drawer open over it: a New note tapped there is written at the library's top level.
 */
export async function toLibrary() {
  await chooseLibrary(settings.library);
  // The drawer can open scrolled down to the note that was open.
  for (let n = 0; !libraryRow(await tree()); n++) {
    if (n === 8) throw new Error('the drawer shows no row of ' + settings.library);
    swipe(400, 800, 400, 1800);
    await sleep(300);
  }
  const row = await still('the row of ' + settings.library, libraryRow);
  tap(row.x, row.y);
  const end = Date.now() + 8000;
  for (;;) {
    const nodes = await tree();
    if (!named(nodes, 'Search or do anything') && !named(nodes, 'Note', 'EditText')) break;
    if (Date.now() > end) throw new Error('the page of ' + settings.library + ' did not open');
    await sleep(150);
  }
  await drawer();
}

// ---- The phone's own keyboard ----

const KEYBOARD = 'com.google.android.inputmethod.latin';
/** Gboard's keys by what they type, found by Gboard's own ids; null while no keyboard is up. */
async function keys() {
  const map = {};
  for (const n of await source()) {
    if (n.package !== KEYBOARD) continue;
    if (/^[BCD]\d\d$/.test(n.id ?? '') && n.name.length === 1) map[n.name.toLowerCase()] = n;
    if (n.id === 'key_pos_space') map[' '] = n;
    if (n.id === 'key_pos_ime_action') map['\n'] = n;
    if (n.id === 'key_pos_del') map['\b'] = n;
  }
  return map.a ? map : null;
}
/** Waits until the keyboard is up and has stopped sliding, or is gone. */
export async function keyboard(up = true, ms = 8000) {
  const end = Date.now() + ms;
  let last;
  for (;;) {
    const map = await keys();
    if (!up && !map) return null;
    if (up && map && map.a.y === last) return map;
    last = map?.a.y;
    if (Date.now() > end) throw new Error(up ? 'no Gboard keys on screen' : 'the keyboard is still up');
    await sleep(100);
  }
}
/** Taps `text` on the keyboard: small letters, spaces, '\n' for Enter and '\b' for Delete. */
export async function type(text) {
  const map = await keyboard();
  input(...[...text].map((c) => {
    if (!map[c]) throw new Error('no key for ' + JSON.stringify(c));
    return `tap ${map[c].x} ${map[c].y}`;
  }));
}

// ---- The phone's settings the rotation flow changes ----

const ROTATION = ['accelerometer_rotation', 'user_rotation'];
export const rotation = () => ROTATION.map((k) => adb('settings get system ' + k).trim());
/** `[auto-rotate, which way up]`, the second taking hold only while the first is '0'. */
export const setRotation = ([auto, turn]) =>
  adb(`settings put system user_rotation ${turn}; settings put system accelerometer_rotation ${auto}`);

// ---- Pictures ----

export function capture() {
  if (!inFront()) throw new Error('no picture: the app is not in front');
  return run(['exec-out', 'screencap', '-p']);
}

/** A screenshot as a PNG without the status bar, which shows other apps' icons. */
export function picture(screen, statusBar = 136) {
  const { width, height, bpp, data } = decode(screen.toString('base64'));
  const rows = height - statusBar, raw = Buffer.alloc((width * 3 + 1) * rows);
  for (let y = 0; y < rows; y++) {
    for (let x = 0; x < width; x++) {
      const at = ((y + statusBar) * width + x) * bpp;
      data.copy(raw, y * (width * 3 + 1) + 1 + x * 3, at, at + 3);
    }
  }
  const table = Array.from({ length: 256 }, (_, n) => {
    for (let k = 0; k < 8; k++) n = n & 1 ? 0xedb88320 ^ (n >>> 1) : n >>> 1;
    return n >>> 0;
  });
  const chunk = (kind, body) => {
    const out = Buffer.alloc(body.length + 12);
    out.writeUInt32BE(body.length, 0);
    out.write(kind, 4, 'ascii');
    body.copy(out, 8);
    let c = 0xffffffff;
    for (const byte of out.subarray(4, body.length + 8)) c = table[(c ^ byte) & 255] ^ (c >>> 8);
    out.writeUInt32BE((c ^ 0xffffffff) >>> 0, body.length + 8);
    return out;
  };
  const header = Buffer.alloc(13);
  header.writeUInt32BE(width, 0);
  header.writeUInt32BE(rows, 4);
  header.set([8, 2], 8);
  return Buffer.concat([Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]), chunk('IHDR', header),
    chunk('IDAT', deflateSync(raw)), chunk('IEND', Buffer.alloc(0))]);
}
