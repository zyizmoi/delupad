// Short tests of the real Mac app. Run them in a throwaway macOS virtual machine only (README.md).
//   node flows.mjs [flow|all] [runs] [check-to-break]     flow: newnote menu resize drag firstrun disk
//   outside clipboard trash
import { Session, sleep, changed, decode } from './lib.mjs';
import { execFileSync } from 'node:child_process';
import { readFileSync, readdirSync, writeFileSync, mkdirSync, rmSync, existsSync, appendFileSync } from 'node:fs';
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
// The open note: a text area named Note (52), with its title and each block inside as a screen reader gets
// them, as static text (48). A heading, the note's title among them, has a title; a paragraph has a value only.
const editor = "elementType == 52 AND title == 'Note'";
const titled = (title) => "elementType == 48 AND title == '" + title + "'";
const paragraph = (words) => "elementType == 48 AND value == '" + words + "'";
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

/** From the first screen of the introduction to a window with a note in it. */
async function walkIntro() {
  await s.click(await s.pred(button('Begin'), 30000));
  for (let step = 0; step < 12; step++) {
    await sleep(1200);
    const next = await s.all('-ios predicate string', "elementType == 9 AND title IN {'Skip', 'Start writing'}");
    if (!next.length) break;
    await s.click(next[0]);
  }
  await s.pred(button('More'), 15000);
}

/** The library every run starts from: a first run of the app with the introduction skipped. */
async function makeTemplate() {
  if (existsSync(TEMPLATE)) return;
  mkdirSync(TEMPLATE);
  home = TEMPLATE;
  await s.exec('macos: launchApp', { path: APP, environment: environment() });
  await walkIntro();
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
/** A row of the app's own menus, clicked where it is: `element.click` on one does nothing. */
async function row(title) {
  // In the window: the menu bar has menus too.
  const item = '**/XCUIElementTypeWindow/**/XCUIElementTypeMenu/XCUIElementTypeMenuItem[`title == "' + title + '"`]';
  const rect = await s.rect(await s.chain(item));
  await s.exec('macos: click', { x: rect.x + rect.width / 2, y: rect.y + rect.height / 2 });
}
/** Writes to a file as another program would: in its own process, past the app. */
const elsewhere = (path, text, how) =>
  execFileSync('/usr/bin/tee', how === 'append' ? ['-a', path] : [path], { input: text, stdio: ['pipe', 'ignore', 'inherit'] });
const pasteboard = () => execFileSync('/usr/bin/pbpaste', { encoding: 'utf8' });
const putOnPasteboard = (text) => execFileSync('/usr/bin/pbcopy', { input: text });

// A file as other tools write one. A rewrite of any of these lines would show.
const LETTER = '---\ntags: [post,  draft]\n---\n\nSetext Title\n============\n\n*   a star bullet\n*   another\n\n'
  + '1) one\n2) two\n\nSoft __bold__ and _lean_.  \nAfter a hard break.\n\n| a|b |\n|--|--|\n| 1|2 |\n\nLast line.\n';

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
    await check('reopen', async () => (await s.all('-ios predicate string', titled('Trial note'))).length > 0 || 'another note');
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
    // The accessibility tree places a paragraph, not a word: put the caret at one end of the line, select
    // the word there and see what lit up under the selection bar.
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

  /** A Mac that never had Delupad: the introduction, a first note, and no introduction after. */
  async firstrun() {
    if (broken === 'intro') execFileSync('/bin/cp', ['-R', TEMPLATE + '/.', home]);
    await s.exec('macos: launchApp', { path: APP, environment: environment() });
    await check('intro', async () => (await s.all('-ios predicate string', button('Begin'))).length > 0 || 'no Begin', 30000);
    await walkIntro();
    await newNote('First note', ...(broken === 'saved' ? TWO.slice(0, 1) : TWO));
    await check('saved', saved('First note.md', BOTH));
    if (broken !== 'quit') await quit();
    await check('quit', gone);
    if (broken === 'once') {
      rmSync(home, { recursive: true });
      mkdirSync(home);
    }
    await s.exec('macos: launchApp', { path: APP, environment: environment() });
    await check('once', async () => {
      const note = await s.all('-ios predicate string', titled('First note'));
      return note.length > 0 || 'the first note is not open';
    });
  },

  /** A Markdown file from disk, opened from the File menu: only the line typed on changes. */
  async disk() {
    const dir = home + '-disk';
    const file = dir + '/Letter.md';
    mkdirSync(dir);
    writeFileSync(file, LETTER);
    await s.menu('File', 'Open Markdown File…');
    await s.pred("identifier == 'open-panel'", 15000);
    await sleep(1500);
    await s.chord('g', 'command', 'shift');
    await sleep(1500);
    // Pasted, not typed: typed into the panel's field, a path once took longer than the three minutes a call gets.
    putOnPasteboard(file);
    await s.chord('v', 'command');
    await sleep(1500);
    await s.keys(['XCUIKeyboardKeyReturn']);
    await sleep(1500);
    await s.keys([broken === 'opened' ? 'XCUIKeyboardKeyEscape' : 'XCUIKeyboardKeyReturn']);
    await check('opened', async () => (await s.all('-ios predicate string', titled('Letter'))).length > 0 || 'not open', 15000);
    // The bottom bar names the folder the file is in, not the library's. Matched whole: a text operator on
    // `value` (ENDSWITH, CONTAINS) ends the app, because XCTest runs it inside the app and a heading's value
    // is its level, a number.
    const place = (broken === 'place' ? home : dir).replace(homedir(), '~') + '/Letter.md';
    const bar = "elementType == 48 AND value == '" + place + "'";
    await check('place', async () => (await s.all('-ios predicate string', bar)).length > 0 || 'the bar names another place');
    if (broken === 'bytes') {
      await s.chord('XCUIKeyboardKeyLeftArrow', 'command');
      await s.text('x');
    }
    await s.chord('XCUIKeyboardKeyDownArrow', 'command');
    await s.text(' Added.');
    const want = LETTER.replace('Last line.', 'Last line. Added.');
    const same = () => readFileSync(file, 'utf8') === want || readFileSync(file, 'utf8');
    await check('bytes', same);
    if (broken !== 'quit') await quit();
    await check('quit', gone);
    if (broken === 'bytes-after-quit') elsewhere(file, 'x', 'append');
    await check('bytes-after-quit', same, 1000);
  },

  /** Another program changes the open note: its lines and yours are both kept. */
  async outside() {
    const name = 'Outside note.md';
    await newNote('Outside note', 'First paragraph.');
    await check('typed', saved(name, 'First paragraph.\n'));
    // While the note is still: the app takes the change in, and typing goes on after it.
    if (broken !== 'shown') elsewhere(home + '/' + name, '\nFrom outside.\n', 'append');
    await check('shown', async () => (await s.all('-ios predicate string', paragraph('From outside.'))).length > 0 || 'not shown');
    await s.chord('XCUIKeyboardKeyDownArrow', 'command');
    await s.text(broken === 'seen' ? ' Min.' : ' Mine.');
    await check('seen', saved(name, 'First paragraph.\n\nFrom outside. Mine.\n'));
    // While you are typing, so that some of it is not saved yet: a key takes Appium about 0.2 s.
    const sentence = ' And more while it writes again.';
    let over = false;
    const typing = s.text(sentence).then(() => (over = true));
    await check('mid-typing', () => read(name)?.includes(' And') || read(name));
    if (broken !== 'merged') elsewhere(home + '/' + name, '\nAdded meanwhile.\n', 'append');
    if (broken === 'mid-typing') await typing;
    if (over) throw new Error('check mid-typing: the typing was over before the other program wrote');
    await typing;
    const both = 'First paragraph.\n\nFrom outside. Mine.' + sentence + '\n\nAdded meanwhile.\n';
    await check('merged', saved(name, both));
    if (broken === 'merged-stays') elsewhere(home + '/' + name, 'x', 'append');
    await sleep(3000);
    await check('merged-stays', saved(name, both), 1000);
  },

  /** Copy to and paste from the Mac's own pasteboard, through the Edit menu. */
  async clipboard() {
    putOnPasteboard('');
    await newNote('Clip note', 'alpha bravo.');
    await check('typed', saved('Clip note.md', 'alpha bravo.\n'));
    await s.chord('XCUIKeyboardKeyLeftArrow', 'command', 'shift');
    if (broken !== 'copied') await s.menu('Edit', 'Copy');
    await check('copied', () => pasteboard() === 'alpha bravo.' || pasteboard());
    putOnPasteboard('From another app.');
    await s.chord('XCUIKeyboardKeyRightArrow', 'command');
    await s.keys(['XCUIKeyboardKeyReturn']);
    if (broken !== 'pasted') await s.menu('Edit', 'Paste');
    await check('pasted', saved('Clip note.md', 'alpha bravo.\n\nFrom another app.\n'));
  },

  /** Delete a note from its menu, then bring it back from Trash. */
  async trash() {
    const name = 'Bin note.md';
    const bin = () => {
      const dir = home + '/.delu/library/trash';
      return existsSync(dir) ? readdirSync(dir).filter((f) => f.endsWith('.md')).map((f) => readFileSync(dir + '/' + f, 'utf8')) : [];
    };
    await newNote('Bin note', ...TWO);
    await check('typed', saved(name, BOTH));
    // The window's own More is the rightmost: the sidebar's rows have one too.
    const more = await s.all('-ios predicate string', button('More'));
    const rects = await Promise.all(more.map((e) => s.rect(e)));
    await s.click(more[rects.indexOf(rects.reduce((a, b) => (b.x > a.x ? b : a)))]);
    await sleep(500);
    if (broken !== 'deleted') await row('Delete');
    await check('deleted', () => (read(name) === null && bin().includes(BOTH)) || { note: read(name), trash: bin() });
    // The file moves before the window redraws; a key sent in between is lost.
    await s.pred("elementType == 3 AND title == 'Moved to Trash'");
    await s.chord('k', 'command');
    // 49 is a text field.
    const search = "elementType == 49 AND title BEGINSWITH 'Search or do anything'";
    await s.pred(search);
    await s.text('trash');
    await s.click(await s.pred(button('Trash deleted notes')));
    await s.click(await s.pred(button('More for Bin note')));
    await sleep(500);
    await row('Restore');
    await sleep(800);
    await s.keys([broken === 'restored' ? 'XCUIKeyboardKeyEscape' : 'XCUIKeyboardKeyReturn']);
    await check('restored', () => (read(name) === BOTH && bin().length === 0) || { note: read(name), trash: bin() });
  },
};
// The one flow that starts where there is no library yet.
FLOWS.firstrun.fresh = true;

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
// Only the template: how the prepared machine gets it, and Appium's runner built on the way.
if (which === 'template') {
  await s.end();
  process.exit(0);
}
let failed = 0;
const stamp = Date.now();
for (const flow of which === 'all' ? Object.keys(FLOWS) : [which]) {
  const times = [], misses = [];
  for (let n = 1; n <= Number(count); n++) {
    home = ROOT + '/runs/' + flow + '-' + stamp + '-' + n;
    const start = Date.now();
    let error = '';
    try {
      if (FLOWS[flow].fresh) mkdirSync(home);
      else {
        execFileSync('/bin/cp', ['-R', TEMPLATE, home]);
        await launch();
      }
      await FLOWS[flow]();
    } catch (e) {
      error = e.message.slice(0, 400);
      const picture = ROOT + '/fail/' + flow + '-' + stamp + '-' + n + '.png';
      await s.screenshot().then((png) => writeFileSync(picture, Buffer.from(png, 'base64')), () => {});
    }
    await s.exec('macos: terminateApp', { path: APP }).catch((e) => (error ||= 'terminate: ' + e.message));
    const seconds = (Date.now() - start) / 1000;
    appendFileSync(ROOT + '/results.jsonl', JSON.stringify({ flow, broken, n, ok: !error, s: seconds, error }) + '\n');
    times.push(seconds);
    if (error) misses.push('run ' + n + ': ' + error.replaceAll('\n', ' '));
  }
  // One line per flow; every run is in results.jsonl.
  const median = times.sort((a, b) => a - b)[Math.floor(times.length / 2)];
  console.log([misses.length ? 'FAIL' : 'ok  ', flow.padEnd(9), times.length - misses.length + '/' + times.length,
    Math.round(median) + ' s', ...misses].join('  '));
  failed += misses.length;
}
await s.end();
process.exitCode = failed ? 1 : 0;
