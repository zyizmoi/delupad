// Short tests of the real Android app on a phone (README.md).
//   node flows.mjs [flow|all] [runs] [check-to-break]     flow: newnote selection back drawer clipboard
//   rotate title resume link
import * as phone from './lib.mjs';
import { check, sleep, summary } from '../mac-ui/shared.mjs';
import { changed } from '../mac-ui/lib.mjs';
import { writeFileSync, mkdirSync, appendFileSync } from 'node:fs';
import { homedir } from 'node:os';

const [which = 'all', count = '1', broken = ''] = process.argv.slice(2);
const ROOT = process.env.ANDROID_UI_DIR ?? homedir() + '/delupad-android-ui';
const { library, other } = phone.settings;

if (!phone.settings.serial) {
  console.error('Set ANDROID_UI_SERIAL to the phone\'s serial (adb devices).');
  process.exit(2);
}

/** The notes this run of a flow made: removed when it passes, left to look at when it fails. */
let made = [];
/** The app's screen as it last left it: the picture for a failure that is only found afterwards. */
let lastScreen = null;

const ADJECTIVES = 'amber silver green copper little gentle bright winter summer purple golden simple distant hollow'.split(' ');
const NOUNS = 'river stone meadow harbor lantern garden window bridge forest valley pepper orange candle basket'.split(' ');
const pick = (words) => words[Math.floor(Math.random() * words.length)];
/** A title no note in the library has. Dictionary words, so the keyboard does not correct them. */
function newTitle() {
  for (;;) {
    const title = 'trial ' + pick(ADJECTIVES) + ' ' + pick(NOUNS);
    if (phone.readNote(title) === null && !made.includes(title)) return title;
  }
}

// ---- What the checks look at ----

// The keyboard starts a sentence with a capital, so words are compared without case.
const same = (a, b) => a.toLowerCase().trimEnd() === b.toLowerCase().trimEnd();
const saved = (title, want) => () => {
  const text = phone.readNote(title);
  return (text !== null && same(text, want)) || text;
};
/** The open note: an edit box named Note that holds the title and every line. */
const editor = async () => phone.named(await phone.tree(), 'Note', 'EditText');
const holds = (title, ...lines) => async () => {
  const text = (await editor())?.text;
  return (text !== undefined && same(text, [title, ...lines].join('\n'))) || text;
};
const shows = (name, type) => async () => !!(await phone.find(name, type)) || 'no ' + name;
const lacks = (name, type) => async () => !(await phone.find(name, type)) || name + ' is still there';
const onHomeScreen = () => phone.atHome() || phone.front();
/** A node of the open note whose name is `words`: a paragraph, or the title. */
const line = (words) => phone.still('line "' + words + '"', (nodes) =>
  nodes.find((n) => n.name.toLowerCase() === words.toLowerCase() && n.type !== 'EditText'));
/** The line lies wholly inside the edit box: what is scrolled out of it has no node. */
const inView = (words) => async () => {
  const nodes = await phone.tree();
  const box = phone.named(nodes, 'Note', 'EditText');
  const node = nodes.find((n) => n.name.toLowerCase() === words && n.type === 'TextView');
  const bar = phone.named(nodes, 'Add a block');
  const bottom = Math.min(box?.y2 ?? 0, bar?.y1 ?? Infinity);
  return (node && node.y1 >= box.y1 && node.y2 <= bottom) || { line: node ?? 'not in view', bottom };
};

// ---- Steps ----

/** Delupad from a cold start, on the flows' library's own screen. */
async function open() {
  phone.forceStop();
  phone.start();
  await phone.toLibrary();
}

/** A new, empty note in the flows' library with the keyboard up, to be titled `title`. */
async function blankNote(title) {
  const button = await phone.still('a New note button', (nodes) =>
    phone.named(nodes, 'New note in ' + library) ?? phone.named(nodes, 'New note'));
  phone.tap(button.x, button.y);
  await phone.wait('Enter a title', 'View');
  await phone.keyboard();
  // Never type into another library's note.
  await phone.wait(library, 'TextView');
  made.push(title);
}

/** A new note in the flows' library, typed on the phone's keyboard: the title, then each line. */
async function newNote(title, ...lines) {
  await blankNote(title);
  await phone.type([title, ...lines].join('\n'));
}

async function hideKeyboard() {
  phone.back();
  await phone.keyboard(false);
}
/** Waits out Android's clipboard preview, which covers the buttons at the bottom left. */
const previewGone = () => check('preview-gone', async () => !phone.previewShowing() || 'the clipboard preview stays', 20000);
/** To the home screen, which is when the phone's app writes what it holds. */
async function leave() {
  lastScreen = phone.capture();
  if (broken !== 'left') phone.home();
  await check('left', onHomeScreen);
}
async function resume(title) {
  phone.start();
  await phone.wait('Note', 'EditText');
  if (title) await line(title);
}
/** Puts the caret at the end of a line, as a person does who taps after its last word. */
async function tapAfter(words) {
  const node = await line(words);
  phone.tap(node.x2 - 20, node.y2 - (node.y2 - node.y1) / 4);
  await phone.keyboard();
}
/** The edit box's text ends with `words`. */
const ends = (words) => async () => {
  const text = (await editor())?.text ?? '';
  return text.toLowerCase().trimEnd().endsWith(words) || text;
};

// Each `broken === '<check>'` below sabotages the action just before that check, to prove it can fail.
const FLOWS = {
  /** A new note typed on the phone's keyboard: leave, end the app, open it again. */
  async newnote() {
    const title = newTitle();
    await newNote(title, 'maple stone', broken === 'typed' ? 'green rive' : 'green river');
    let typedAt = Date.now();
    await check('typed', holds(title, 'maple stone', 'green river'));
    // The file, with the app still in front: there within 2 seconds of the last key.
    const inFront = (name, want) => check(name, saved(title, want), typedAt + 2000 - Date.now());
    if (broken === 'new-file') {
      // A deleted letter would be read too early to show: take the file away once it is there.
      await sleep(3000);
      phone.removeNote(title);
    }
    await inFront('new-file', 'maple stone\n\ngreen river');
    // And a change to a note that already has a file.
    if (broken !== 'changed-file') await phone.type(' oak');
    typedAt = Date.now();
    await inFront('changed-file', 'maple stone\n\ngreen river oak');
    if (broken === 'saved') await phone.type('\b');
    await leave();
    const want = 'maple stone\n\ngreen river oak';
    await check('saved', saved(title, want));
    phone.forceStop();
    if (broken === 'reopen') phone.removeNote(title);
    phone.start();
    await check('reopen', holds(title, 'maple stone', 'green river oak'), 15000);
    if (broken === 'kept') {
      await tapAfter('green river oak');
      await phone.type('x');
      await leave();
    }
    await check('kept', saved(title, want), 1500);
  },

  /**
   * What rewrites the text or moves the caret while typing: Return in the title, a link closed,
   * a link picked from `@`, Return, and a list ended by Return. Each `input` command sends its keys
   * one after another with no pause.
   */
  async link() {
    const keys = (words) => `text '${words.replaceAll(' ', '%s')}'`;
    const titled = newTitle();
    await blankNote(titled);
    phone.input(keys(titled), 'keyevent ENTER A B C D E F');
    await leave();
    await check('title', saved(titled, 'abcdef'));

    await open();
    const title = newTitle();
    await newNote(title, 'maple stone');
    await check('typed', holds(title, 'maple stone'));
    phone.input(keys(' [[Ink]]abcdef [[Oak]]ghijkl'));
    phone.input('keyevent ENTER M N O P Q R');
    phone.input(keys(' @' + titled));
    // Return picks the note the list offers.
    phone.input('keyevent ENTER S T U');
    phone.input('keyevent ENTER', keys('- alpha'), 'keyevent ENTER B E T A ENTER ENTER');
    if (broken !== 'letters') phone.input(keys('gamma'));
    await leave();
    const want = `maple stone [[Ink]]abcdef [[Oak]]ghijkl\n\nmnopqr [[${titled}]]stu\n\n- alpha\n- beta\n\ngamma`;
    await check('letters', saved(title, want));
  },

  /** Hold a word, drag the selection's handle, Aa, Bold, then Undo. */
  async selection() {
    const title = newTitle();
    await newNote(title, broken === 'typed' ? 'maple ston' : 'maple stone');
    await check('typed', holds(title, 'maple stone'));
    // The bar offers Paste only with something on the clipboard.
    await phone.setClipboard('From another app.');
    await previewGone();
    const text = await line('maple stone');
    const before = phone.capture().toString('base64');
    const word = { x: text.x1 + 80, y: text.y };
    if (broken === 'bar') phone.tap(word.x, word.y);
    else phone.hold(word.x, word.y);
    await check('bar', async () => {
      const nodes = await phone.tree();
      const missing = ['Highlight', 'Note', 'Copy', 'Paste', 'Copy all', 'Format'].filter((n) => !phone.named(nodes, n));
      return missing.length === 0 || 'no ' + missing.join(', ');
    }, 4000);
    // The handles have no name. The end one is what appeared just under the line, once it holds still.
    const area = { x: 0, y: text.y2 + 5, width: 1080, height: broken === 'handle-shown' ? 0 : 55 };
    let handle = null;
    await check('handle-shown', async () => {
      const last = JSON.stringify(handle);
      handle = changed(before, phone.capture().toString('base64'), area, 1080);
      return (!!handle && JSON.stringify(handle) === last) || 'no handle under the word';
    }, 4000);
    const from = { x: Math.round(handle.x + handle.width / 2), y: Math.round(handle.y + handle.height / 2) };
    if (broken !== 'handle') phone.swipe(from.x, from.y, text.x2 - 100, from.y, 700);
    await phone.press('Format');
    // The bar over the keyboard has a Bold of its own: this is the one beside Cut.
    const bold = await phone.still('Bold beside Cut', (nodes) => {
      const cut = phone.named(nodes, 'Cut');
      return cut && nodes.find((n) => n.name === 'Bold' && n.y1 === cut.y1);
    });
    if (broken !== 'bold') phone.tap(bold.x, bold.y);
    await leave();
    await check('bold', async () => phone.readNote(title)?.includes('**') || phone.readNote(title));
    await check('handle', saved(title, '**maple stone**'), 1500);
    await resume(title);
    await tapAfter('maple stone');
    if (broken !== 'undo') await phone.press('Undo');
    await leave();
    await check('undo', saved(title, 'maple stone'));
  },

  /** The phone's Back gesture from a card, the drawer, Settings and a note. */
  async back() {
    const first = newTitle();
    await newNote(first, 'maple stone');
    await hideKeyboard();
    if (broken === 'keyboard') phone.back();
    await check('keyboard', holds(first, 'maple stone'), 4000);
    const goBack = (check) => broken !== check && phone.back();

    // Without the keyboard the comments open from the bar at the bottom.
    await phone.press('Delu');
    await phone.wait('Close');
    goBack('card');
    await check('card', lacks('Close'), 4000);

    await phone.press('Show sidebar');
    await phone.wait('Hide sidebar');
    goBack('drawer');
    await check('drawer', lacks('Hide sidebar'), 4000);

    await phone.press('Show sidebar');
    await phone.press('Settings');
    if (broken !== 'about') await phone.press('About');
    // The page of its own: the list's other rows are gone.
    await check('about', lacks('Appearance'), 4000);
    phone.back();
    await phone.wait('Appearance');
    goBack('settings');
    await check('settings', holds(first, 'maple stone'), 4000);

    const second = newTitle();
    await newNote(second, 'green river');
    await hideKeyboard();
    goBack('note');
    await check('note', holds(first, 'maple stone'), 4000);
    // And on, until the phone's home screen: never a screen that Back cannot leave.
    const names = async () => (await phone.tree()).map((n) => n.name).join();
    for (let step = 0; step < 6 && broken !== 'out' && !phone.atHome(); step++) {
      const seen = await names();
      phone.back();
      await check('out', async () => phone.atHome() || (await names()) !== seen || 'Back did nothing', 4000);
    }
    await check('out', onHomeScreen, 4000);
  },

  /** Open the drawer, open a note from it, switch to another library and back. */
  async drawer() {
    const first = newTitle();
    await newNote(first, 'maple stone');
    await hideKeyboard();
    const second = newTitle();
    await newNote(second, 'green river');
    await hideKeyboard();
    const pickRow = (nodes, title) => nodes.find((n) => n.type === 'Button' && n.name.toLowerCase().startsWith(title + ' '));
    const row = async (title) => pickRow(await phone.tree(), title);
    if (broken !== 'drawer') await phone.press('Show sidebar');
    await check('drawer', async () => !!(await row(first)) && !!(await row(second)) || 'the two notes are not listed', 4000);
    const target = await phone.still('the row of ' + first, (nodes) => pickRow(nodes, first));
    if (broken !== 'opened') phone.tap(target.x, target.y);
    await check('opened', holds(first, 'maple stone'), 4000);
    await phone.press('Show sidebar');
    await phone.press(library);
    if (broken === 'switched') phone.back();
    else await phone.press(other, 'MenuItem');
    await check('switched', shows(other), 6000);
    if (broken !== 'returned') await phone.chooseLibrary(library);
    await check('returned', shows(library), 6000);
  },

  /** Paste what another app put on the clipboard, then Copy all and paste that into a second note. */
  async clipboard() {
    const title = newTitle();
    await newNote(title, 'maple stone');
    await phone.type('\n');
    const text = await line('maple stone');
    await phone.setClipboard('From another app.');
    await previewGone();
    // The empty line under the words.
    phone.hold(300, text.y2 + 70);
    await phone.wait('Paste');
    if (broken !== 'pasted') {
      await phone.press('Paste');
      await line('from another app.');
    }
    await leave();
    const want = 'maple stone\n\nfrom another app.';
    await check('pasted', saved(title, want));
    await resume(title);
    const first = await line('maple stone');
    phone.hold(first.x1 + 80, first.y);
    await phone.wait('Copy all');
    if (broken !== 'copied') await phone.press('Copy all');
    await previewGone();
    // What was copied is read by pasting it: the clipboard cannot be read from outside without harm.
    const second = newTitle();
    if (await phone.find('Hide keyboard')) await hideKeyboard();
    await newNote(second);
    await phone.type('\n');
    const top = await phone.still('the empty body', (nodes) => nodes.find((n) => n.name.toLowerCase() === second && n.type === 'View'));
    phone.hold(300, top.y2 + 130);
    await phone.press('Paste');
    await leave();
    await check('copied', saved(second, want));
    await phone.setClipboard('');
  },

  /** Turn the phone on its side and back while typing: the line being typed stays in view. */
  async rotate() {
    const title = newTitle();
    // More lines than fit above the keyboard either way up.
    await newNote(title, ...'one two three four five six seven eight nine ten'.split(' '));
    const before = phone.rotation();
    const sideways = async () => {
      const root = (await phone.tree()).find((n) => n.name === 'Delupad');
      return !!root && root.x2 > root.y2;
    };
    /** For a break: drags the note down until the line being typed is out of view. */
    const scrollAway = async (words, x, from, to) => {
      for (let n = 0; n < 6 && (await inView(words)()) === true; n++) phone.swipe(x, from, x, to);
    };
    try {
      if (broken !== 'turned') phone.setRotation(['0', '1']);
      await check('turned', async () => (await sideways()) || 'still upright');
      await phone.keyboard();
      if (broken === 'caret') await scrollAway('ten', 1200, 90, 230);
      await check('caret', inView('ten'), 4000);
      if (broken !== 'typed') await phone.type(' eleven');
      await check('typed', ends('ten eleven'));
      if (broken === 'caret-typing') await scrollAway('ten eleven', 1200, 90, 230);
      await check('caret-typing', inView('ten eleven'), 4000);
      // Turned upright by hand: a phone lying flat keeps its last way up when auto-rotate comes back.
      if (broken !== 'upright') phone.setRotation(['0', '0']);
      await check('upright', async () => !(await sideways()) || 'still sideways', 4000);
      await phone.keyboard();
      if (broken === 'caret-back') await scrollAway('ten eleven', 540, 400, 1200);
      await check('caret-back', inView('ten eleven'), 4000);
    } finally {
      // Upright first, then back to what was set before.
      phone.setRotation(['0', '0']);
      phone.setRotation(before);
    }
    if (broken !== 'saved') await phone.type(' twelve');
    await leave();
    await check('saved', async () => {
      const text = phone.readNote(title) ?? '';
      return text.toLowerCase().trimEnd().endsWith('ten eleven twelve') || text;
    });
  },

  /** The title has the bar over the keyboard too; a new title renames the file. */
  async title() {
    const title = newTitle();
    await newNote(title, 'maple stone');
    await hideKeyboard();
    // Looked at before the other checks and judged after them, so one fault does not hide the rest.
    const bar = async () => {
      for (const end = Date.now() + 3000; Date.now() < end; await sleep(150)) {
        if (await phone.find('Hide keyboard')) return true;
      }
      return false;
    };
    const early = broken === 'bar' && !!(await phone.find('Hide keyboard'));
    await tapAfter(title);
    const barShown = broken === 'bar' ? early : await bar();
    const renamed = title + ' lamp';
    made.push(renamed);
    if (broken !== 'renamed') await phone.type(' lamp');
    await phone.type('\n');
    await leave();
    await check('renamed', async () =>
      (phone.readNote(renamed) !== null && phone.readNote(title) === null) || 'the file kept its name');
    // One note, under its new name.
    made = [renamed];
    if (broken === 'content') {
      await resume(renamed);
      await tapAfter('maple stone');
      await phone.type('x');
      await leave();
    }
    await check('content', saved(renamed, 'maple stone'), 1500);
    if (!barShown) throw new Error('check bar: no bar over the keyboard while the title is typed');
  },

  /** Leave in the middle of a word, come back, finish it. */
  async resume() {
    const title = newTitle();
    await newNote(title, 'honey');
    await phone.type(' bad');
    if (broken !== 'left-mid-word') await leave();
    await check('left-mid-word', async () => {
      const where = onHomeScreen();
      return where === true ? saved(title, 'honey bad')() : where;
    });
    await resume(title);
    if (broken === 'shown') {
      await tapAfter('honey bad');
      await phone.type('\b');
    }
    await check('shown', holds(title, 'honey bad'));
    if (broken === 'word') {
      const node = await line('honey bad');
      phone.tap(node.x1 + 2, node.y);
      await phone.keyboard();
    } else await tapAfter('honey bad');
    await phone.type('ger');
    await leave();
    await check('word', saved(title, 'honey badger'));
  },
};

/**
 * The app may still hold a note it has not written: it writes once it is off screen, or else at its next
 * start, which would be after the removal. So it is started once more and each note waited for.
 */
async function removeMade() {
  phone.forceStop();
  phone.start();
  await check('written', async () => made.every((title) => phone.readNote(title) !== null) || made, 8000)
    .catch((e) => {
      if (e instanceof phone.Stop) throw e;
      console.error('left in ' + library + ': ' + e.message);
    });
  phone.forceStop();
  made.forEach(phone.removeNote);
}

mkdirSync(ROOT + '/fail', { recursive: true });
let failed = 0;
const stamp = Date.now();
try {
  phone.mayOpen();
  await phone.connect();
  for (const flow of which === 'all' ? Object.keys(FLOWS) : [which]) {
    const times = [], misses = [];
    for (let n = 1; n <= Number(count); n++) {
      made = [];
      lastScreen = null;
      const start = Date.now();
      let error = '';
      try {
        await open();
        await FLOWS[flow]();
      } catch (e) {
        if (e instanceof phone.Stop) throw e;
        error = e.message.slice(0, 400);
        const name = ROOT + '/fail/' + flow + '-' + stamp + '-' + n;
        try {
          const front = phone.inFront();
          const screen = front ? phone.capture() : lastScreen;
          if (screen) writeFileSync(name + '.png', phone.picture(screen));
          if (front) writeFileSync(name + '.json', JSON.stringify(await phone.tree(), null, 1));
        } catch {
          // The miss is what matters; it is reported below.
        }
      }
      // A failed run's notes stay to be looked at.
      if (!error) await removeMade();
      phone.forceStop();
      const seconds = (Date.now() - start) / 1000;
      appendFileSync(ROOT + '/results.jsonl', JSON.stringify({ flow, broken, n, ok: !error, s: seconds, error }) + '\n');
      times.push(seconds);
      if (error) misses.push('run ' + n + ': ' + error.replaceAll('\n', ' '));
    }
    console.log(summary(flow, times, misses));
    failed += misses.length;
  }
  process.exitCode = failed ? 1 : 0;
} catch (e) {
  if (!(e instanceof phone.Stop)) throw e;
  console.log('STOP  ' + e.message);
  process.exitCode = 3;
} finally {
  await phone.disconnect();
}
