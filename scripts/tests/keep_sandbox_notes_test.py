"""The Flatpak's copy of notes held inside the sandbox (platforms/linux/flatpak).

Runs the real script and the real start script against throwaway home folders: no Flatpak, no app.
"""

import fcntl
import json
import os
import random
import subprocess
import sys
import tempfile
import time
import unittest

FLATPAK = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "..", "platforms", "linux", "flatpak")
SCRIPT = os.path.join(FLATPAK, "keep-sandbox-notes.py")


def put(path, text):
    os.makedirs(os.path.dirname(path), exist_ok=True)
    with open(path, "w", encoding="utf-8") as out:
        out.write(text)


def read(path):
    with open(path, encoding="utf-8") as file:
        return file.read()


def tree(folder):
    """Every file under `folder`, relative to it."""
    return sorted(
        os.path.relpath(os.path.join(at, name), folder)
        for at, _, names in os.walk(folder)
        for name in names
    )


class Sandbox:
    """One person's home as the Flatpak sees it."""

    def __init__(self):
        self.temp = tempfile.TemporaryDirectory()
        self.home = os.path.join(self.temp.name, "home")
        app = os.path.join(self.home, ".var", "app", "app.delu.pad")
        self.env = dict(
            os.environ,
            HOME=self.home,
            FLATPAK_ID="app.delu.pad",
            XDG_DATA_HOME=os.path.join(app, "data"),
            XDG_CONFIG_HOME=os.path.join(app, "config"),
            XDG_CACHE_HOME=os.path.join(app, "cache"),
        )
        self.docs = os.path.join(self.home, "Documents")
        self.real = os.path.join(self.docs, "Delupad")
        self.out = os.path.join(self.real, "Kept inside Flatpak")
        self.recovered = os.path.join(self.real, "Recovered from an earlier Flatpak")
        self.kept = os.path.join(app, "Documents", "Delupad")
        self.data = os.path.join(self.env["XDG_DATA_HOME"], "delu-pad")
        self.lists = os.path.join(self.env["XDG_CACHE_HOME"], "delu-pad", "list")
        self.aside = os.path.join(self.data, "earlier-flatpak-cache")
        os.makedirs(self.docs)

    def cache(self, name, notes, folder=None):
        """A parsed-note cache file: {path under Documents: (title, plain text)}."""
        docs = {
            os.path.join(self.docs, path): {"title": title, "body": body}
            for path, (title, body) in notes.items()
        }
        put(os.path.join(folder or self.lists, name), json.dumps({"docs": docs}))

    def start(self, **options):
        return subprocess.Popen(
            [sys.executable, SCRIPT], env=self.env, stdout=subprocess.PIPE, stderr=subprocess.PIPE, text=True, **options
        )

    def run(self, **options):
        child = self.start(**options)
        _, errors = child.communicate(timeout=60)
        return child.returncode, errors

    def close(self):
        self.temp.cleanup()


class Case(unittest.TestCase):
    def sandbox(self):
        box = Sandbox()
        self.addCleanup(box.close)
        return box


class TwoStarts(Case):
    def test_two_starts_at_once_copy_everything(self):
        for round_ in range(40):
            box = self.sandbox()
            for n in range(300):
                put(os.path.join(box.kept, "notes", f"{n}.md"), f"note {n}\n")
            for n in range(8):
                box.cache(f"{n}.json", {f"Delupad/notes/lost-{n}.md": (f"Lost {n}", f"words {n}")})
            first = box.start()
            time.sleep(random.random() / 20)
            second = box.start()
            first.communicate(timeout=60)
            second.communicate(timeout=60)
            box.run()
            with self.subTest(round=round_):
                self.assertEqual(len(tree(box.out)), 300)
                self.assertEqual(len(tree(box.aside)), 8)
                self.assertEqual(len(tree(box.recovered)), 8)

    def test_a_second_start_waits_briefly_then_leaves_the_copy_alone(self):
        box = self.sandbox()
        put(os.path.join(box.kept, "notes", "a.md"), "a\n")
        os.makedirs(box.data)
        with open(os.path.join(box.data, "flatpak-copy.lock"), "w") as held:
            fcntl.flock(held, fcntl.LOCK_EX)
            began = time.monotonic()
            code, errors = box.run()
        self.assertEqual(code, 0, errors)
        self.assertLess(time.monotonic() - began, 10)
        self.assertFalse(os.path.exists(box.out))
        box.run()
        self.assertEqual(tree(box.out), ["notes/a.md"])


if __name__ == "__main__":
    unittest.main()
