import { expect, type Page } from '@playwright/test';
import { saved } from './app';

// The library as the browser stored it: the app's files in its private file system (OPFS,
// apps/delu-pad/src/web/persist.js). Only ever read.

/** Every file of the library by its path inside it (`Essays/A.md`), as bytes. */
export async function readLibrary(page: Page, name = 'delu-demo'): Promise<Map<string, Buffer>> {
  const files = await page.evaluate(async (name) => {
    const out: [string, string][] = [];
    const walk = async (dir: FileSystemDirectoryHandle, at: string) => {
      for await (const [entry, handle] of (dir as any).entries()) {
        if (handle.kind === 'directory') await walk(handle, `${at}${entry}/`);
        else {
          const bytes = new Uint8Array(await (await handle.getFile()).arrayBuffer());
          let binary = '';
          for (const b of bytes) binary += String.fromCharCode(b);
          out.push([at + entry, btoa(binary)]);
        }
      }
    };
    const root = await navigator.storage.getDirectory();
    const vault = await root.getDirectoryHandle(`delu-vault-${name}`);
    await walk(await vault.getDirectoryHandle('tree'), '');
    return out;
  }, name);
  return new Map(files.map(([path, b64]) => [path.replace(/^Umbrella Notes\//, ''), Buffer.from(b64, 'base64')]));
}

/** A person's files: everything but the app's own folders. */
const isNote = (path: string) => !path.split('/').some((part) => part === '.delu' || part === '.web');

/**
 * CONSTITUTION Article 7: the app changes no note the user did not. A flow takes its baseline
 * (`open` does), names the files it means to change, and after it every other file must be the
 * same bytes, with none added and none gone.
 */
export class Library {
  private before?: Map<string, Buffer>;
  private readonly expected = new Set<string>();

  constructor(private readonly page: () => Page) {}

  /** Takes the baseline, once the first save is written. */
  async mark() {
    await saved(this.page());
    this.before = await readLibrary(this.page());
    expect([...this.before.keys()].filter(isNote).length, 'the library has notes').toBeGreaterThan(10);
  }

  /** Files the flow itself creates, changes, moves or removes: their paths in the library. */
  touched(...paths: string[]) {
    for (const path of paths) this.expected.add(path);
  }

  /** The stored files now, once nothing is left to write. */
  async now() {
    await saved(this.page());
    return readLibrary(this.page());
  }

  /** One stored file's text, or undefined when there is no such file. */
  async file(path: string) {
    return (await this.now()).get(path)?.toString('utf8');
  }

  /** One file's text as it was when the baseline was taken. */
  was(path: string) {
    return this.before?.get(path)?.toString('utf8');
  }

  /** The paths of the notes that differ from the baseline: added, gone or changed. */
  async changes() {
    if (!this.before) throw new Error('this flow took no baseline: call open() or library.mark()');
    const after = await this.now();
    const paths = new Set([...this.before.keys(), ...after.keys()].filter(isNote));
    return [...paths].filter((p) => !(after.get(p) && this.before!.get(p)?.equals(after.get(p)!))).sort();
  }

  /** Fails if a file the flow did not name is not as it was. */
  async checkUntouched() {
    const changed = (await this.changes()).filter((path) => !this.expected.has(path));
    expect(changed, 'notes the flow did not touch are the same bytes (Article 7)').toEqual([]);
  }
}
