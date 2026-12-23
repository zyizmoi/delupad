// Short tests of the real Mac app. Run them in a throwaway macOS virtual machine only (README.md).
//   node flows.mjs [newnote|menu|resize|drag|all] [runs] [check-to-break]
import { Session, sleep, changed, decode } from './lib.mjs';
import { execFileSync } from 'node:child_process';
import { readFileSync, writeFileSync, mkdirSync, existsSync, appendFileSync } from 'node:fs';
import { homedir } from 'node:os';

const [which = 'all', count = '1', broken = ''] = process.argv.slice(2);
const APP = process.env.DELUPAD_APP;
const ROOT = process.env.DELUPAD_UI_DIR ?? homedir() + '/delupad-ui';
const TEMPLATE = ROOT + '/template';

// The flows open the app, type into it and resize it: never on a machine somebody works on.
if (execFileSync('/usr/sbin/sysctl', ['-n', 'kern.hv_vmm_present'], { encoding: 'utf8' }).trim() !== '1') {
  console.error('Run these flows in a throwaway macOS virtual machine, not on your own Mac.');
  process.exit(2);
}
if (!APP || !existsSync(APP + '/Contents/MacOS/delu-pad')) {
  console.error('Set DELUPAD_APP to a debug build of Delupad.app.');
  process.exit(2);
}

const button = (title) => "elementType == 9 AND title == '" + title + "'";
// The note's text is one group, named by the note's title and this.
const editor = "elementType == 3 AND title CONTAINS 'read notes aloud'";
const environment = () => ({ DELU_HOME: home, DELU_IN_MEMORY_SECRETS: '1' });
/** The processes of the bundle under test, and no other copy of the app. */
function appPids() {
  try {
    return execFileSync('/usr/bin/pgrep', ['-f', APP + '/Contents/MacOS/delu-pad'], { encoding: 'utf8' }).trim().split('\n');
  } catch {
    return [];
  }
}
let s; // the Appium session
let home; // this run's copy of the library

const read = (name) => (existsSync(home + '/' + name) ? readFileSync(home + '/' + name, 'utf8') : null);

/** Polls until `probe` returns true. The failure names the check and what was seen instead. */
async function check(name, probe, ms = 6000) {
  const end = Date.now() + ms;
  for (;;) {
    const seen = await probe();
    if (seen === true) return;
    if (Date.now() > end) throw new Error('check ' + name + ': saw ' + JSON.stringify(seen));
    await sleep(150);
  }
}
const saved = (name, want) => () => read(name) === want || read(name);

async function launch() {
  // Without a library of its own the app must not start at all.
  if (!home) throw new Error('no library for this run');
  await s.exec('macos: launchApp', { path: APP, environment: environment() });
  await s.pred(button('More'), 15000);
}
const quit = () => s.menu('Delupad Dev', 'Quit Delupad');
const gone = () => appPids().length === 0 || 'still running';

/** The library every run starts from: a first run of the app with the introduction skipped. */
async function makeTemplate() {
  if (existsSync(TEMPLATE)) return;
  mkdirSync(TEMPLATE);
  home = TEMPLATE;
  await s.exec('macos: launchApp', { path: APP, environment: environment() });
  await s.click(await s.pred(button('Begin'), 30000));
  for (let step = 0; step < 12; step++) {
    await sleep(1200);
    const next = await s.all('-ios predicate string', "elementType == 9 AND title IN {'Skip', 'Start writing'}");
    if (!next.length) break;
    await s.click(next[0]);
  }
  await s.pred(button('More'), 15000);
  await quit();
  await check('template-quit', gone);
}

async function newNote(title, ...paragraphs) {
  await s.menu('File', 'New note');
  await s.pred(editor);
  await sleep(500);
  const text = [title, ...paragraphs].join('\n');
  await s.text(broken === 'typed' ? text.slice(0, -1) : text);
}
async function typeIntoNote(text) {
  await s.click(await s.pred(editor));
  await s.text(text);
  await sleep(2500);
}
const TWO = ['First paragraph.', 'Second one.'];
const BOTH = TWO.join('\n\n') + '\n';

// Each `broken === '<check>'` below sabotages the action just before that check, to prove it can fail.
const FLOWS = {
  /** Write a note, quit, open again. */
  async newnote() {
    await newNote('Trial note', ...(broken === 'saved' ? TWO.slice(0, 1) : TWO));
    await check('saved', saved('Trial note.md', BOTH));
    if (broken === 'reopen') {
      await s.menu('Go', 'Back');
      await sleep(1500);
    }
    if (broken !== 'quit') await quit();
    await check('quit', gone);
    await launch();
    await check('reopen', async () => {
      const name = await s.attr(await s.pred(editor), 'title');
      return name.startsWith('Trial note.') || name;
    });
    if (broken === 'kept') await typeIntoNote(' x');
    await check('kept', saved('Trial note.md', BOTH), 1000);
  },

  /** Undo and Redo from the menu bar. */
  async menu() {
    await newNote('Menu note', ...TWO);
    await check('typed', saved('Menu note.md', BOTH));
    if (broken !== 'undo') await s.menu('Edit', 'Undo');
    await check('undo', saved('Menu note.md', TWO[0] + '\n'));
    if (broken !== 'redo') await s.menu('Edit', 'Redo');
    await check('redo', saved('Menu note.md', BOTH));
  },

  /** Narrow, back, full screen and back. The note must not change. */
  async resize() {
    await newNote('Size note', ...TWO);
    await check('typed', saved('Size note.md', BOTH));
    const window = await s.pred('elementType == 4');
    const start = await s.rect(window);
    const same = (a, b) => ['x', 'y', 'width', 'height'].every((key) => Math.abs(a[key] - b[key]) <= 2);
    const size = (name, fits) => check(name, async () => {
      const rect = await s.rect(window);
      return fits(rect) || rect;
    });
    const corner = (rect) => ({ x: rect.x + rect.width - 2, y: rect.y + rect.height - 2 });
    const dragCorner = async (to) => {
      const from = corner(await s.rect(window));
      await s.exec('macos: clickAndDrag', { startX: from.x, startY: from.y, endX: to.x, endY: to.y, duration: 0.5 });
    };
    if (broken !== 'narrow') await dragCorner({ x: start.x + 420, y: corner(start).y });
    await size('narrow', (rect) => rect.width < 600);
    if (broken === 'narrow-layout') await dragCorner(corner(start));
    await check('narrow-layout', async () =>
      (await s.all('-ios predicate string', button('Comments'))).length > 0 || 'no Comments button', 3000);
    if (broken !== 'wide') await dragCorner(corner(start));
    await size('wide', (rect) => same(rect, start));
    if (broken !== 'full') await s.menu('View', 'Enter Full Screen');
    const screen = await screenSize();
    await size('full', (rect) => same(rect, { x: 0, y: 0, ...screen }));
    await sleep(1000);
    if (broken !== 'windowed') await s.chord('f', 'control', 'command');
    await size('windowed', (rect) => same(rect, start));
    if (broken === 'untouched') await typeIntoNote(' x');
    await check('untouched', saved('Size note.md', BOTH), 1000);
  },

  /** Hold a selected word and drag it to the end of its line. */
  async drag() {
    await newNote('Drag note', 'alpha bravo charlie delta');
    await check('typed', saved('Drag note.md', 'alpha bravo charlie delta\n'));
    await sleep(500);
    const note = await s.rect(await s.pred(editor));
    const left = 'XCUIKeyboardKeyLeftArrow', right = 'XCUIKeyboardKeyRightArrow';
    // The words are not in the accessibility tree: put the caret at one end of the line, select the
    // word there and see what lit up under the selection bar.
    const where = async (end, towards) => {
      await s.chord(end, 'command');
      await sleep(600);
      const before = await s.screenshot();
      await s.chord(towards, broken === 'word-found' ? 'command' : 'option', 'shift');
      await sleep(600);
      const bar = await s.rect(await s.pred(button('Copy')));
      const top = bar.y + bar.height + 6;
      const area = { x: note.x, y: top, width: note.width, height: note.y + note.height - top };
      const box = changed(before, await s.screenshot(), area, (await screenSize()).width);
      if (!box || box.width < 10 || box.width > 120) throw new Error('check word-found: ' + JSON.stringify(box));
      return box;
    };
    const last = await where(right, left);
    const first = await where(left, right);
    if (broken !== 'moved') {
      await s.exec('macos: clickAndDragAndHold', {
        startX: first.x + first.width / 2, startY: first.y + first.height / 2,
        endX: last.x + last.width + 3, endY: last.y + last.height / 2,
        duration: 0.5, holdDuration: 0.3,
      });
    }
    await check('moved', saved('Drag note.md', 'bravo charlie delta alpha\n'));
  },
};

/** The screen's size in points: the menu bar is as wide as it, and a screenshot gives the shape. */
async function screenSize() {
  const width = (await s.rect(await s.chain('**/XCUIElementTypeMenuBar'))).width;
  const picture = decode(await s.screenshot());
  return { width, height: (picture.height * width) / picture.width };
}

mkdirSync(ROOT + '/runs', { recursive: true });
mkdirSync(ROOT + '/fail', { recursive: true });
s = await Session.start();
await makeTemplate();
let failed = 0;
const stamp = Date.now();
for (const flow of which === 'all' ? Object.keys(FLOWS) : [which]) {
  for (let n = 1; n <= Number(count); n++) {
    home = ROOT + '/runs/' + flow + '-' + stamp + '-' + n;
    const start = Date.now();
    let error = '';
    try {
      execFileSync('/bin/cp', ['-R', TEMPLATE, home]);
      await launch();
      await FLOWS[flow]();
    } catch (e) {
      error = e.message.slice(0, 400);
      const picture = ROOT + '/fail/' + flow + '-' + stamp + '-' + n + '.png';
      await s.screenshot().then((png) => writeFileSync(picture, Buffer.from(png, 'base64')), () => {});
    }
    await s.exec('macos: terminateApp', { path: APP }).catch((e) => (error ||= 'terminate: ' + e.message));
    const line = JSON.stringify({ flow, broken, n, ok: !error, s: (Date.now() - start) / 1000, error });
    console.log(line);
    appendFileSync(ROOT + '/results.jsonl', line + '\n');
    if (error) failed++;
  }
}
await s.end();
process.exitCode = failed ? 1 : 0;
