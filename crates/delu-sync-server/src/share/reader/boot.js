// Fetches the locked note, has the lock code open it and puts it in a frame that runs no script.
// The key is the part of the address after "#"; it is never sent anywhere.
import init, { Reading, whole_link } from './reader.js';

const say = document.getElementById('say');
const frame = document.getElementById('note');
const GONE = 'This link is no longer shared';
const CUT = 'This link is incomplete';
const FAILED = 'Could not load the note. Reload to try again.';
const BUSY = 'Too many reads just now. Try again in a minute.';
// Pieces fetched at once.
const AT_ONCE = 4;

class Told extends Error {}

// The bytes at `url`, or null if there is nothing there.
async function get(url) {
  const answer = await fetch(url, { cache: 'no-store' });
  if (answer.status === 404) return null;
  if (answer.status === 429) throw new Told(BUSY);
  if (!answer.ok) throw new Told(FAILED);
  return new Uint8Array(await answer.arrayBuffer());
}

// One version of the note, or null if it was swapped for another while being read.
async function attempt(id) {
  const manifest = await get(`../v1/shares/${id}`);
  if (!manifest) throw new Told(GONE);
  let note;
  try {
    note = new Reading(id, location.hash, manifest);
  } catch {
    // The key does not open it.
    throw new Told(GONE);
  }
  const needed = note.needed();
  let swapped = false;
  const fetchNext = async () => {
    for (let piece = needed.pop(); piece && !swapped; piece = needed.pop()) {
      const bytes = await get(`../v1/shares/${id}/pieces/${piece}`);
      if (bytes) note.add(piece, bytes);
      else swapped = true;
    }
  };
  await Promise.all(Array.from({ length: AT_ONCE }, fetchNext));
  return swapped ? null : note.page();
}

async function show() {
  await init();
  if (!whole_link(location.hash)) throw new Told(CUT);
  const id = location.pathname.split('/').pop();
  const page = (await attempt(id)) ?? (await attempt(id));
  if (page === null) throw new Told(FAILED);
  frame.srcdoc = page;
  frame.hidden = false;
  say.hidden = true;
}

addEventListener('hashchange', () => location.reload());
show().catch((error) => {
  say.textContent = error instanceof Told ? error.message : FAILED;
});
