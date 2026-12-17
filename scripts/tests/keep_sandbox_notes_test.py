"""The Flatpak's copy of notes held inside the sandbox (platforms/linux/flatpak).

Runs the real script and the real start script against throwaway home folders: no Flatpak, no app.
"""

import fcntl
import json
import os
import random
import shutil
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


class NeverComesBack(Case):
    def copied(self):
        box = self.sandbox()
        put(os.path.join(box.kept, "notes", "a.md"), "a\n")
        box.run()
        self.assertEqual(tree(box.out), ["notes/a.md"])
        return box

    def test_a_deleted_copy_stays_deleted(self):
        box = self.copied()
        shutil.rmtree(box.out)
        box.run()
        self.assertFalse(os.path.exists(box.out))

    def test_a_renamed_or_moved_copy_is_not_made_again(self):
        for name in ("My old ones", os.path.join("..", "Elsewhere")):
            box = self.copied()
            os.rename(box.out, os.path.join(box.real, name))
            box.run()
            self.assertFalse(os.path.exists(box.out))

    def test_a_copy_that_was_published_and_not_marked_is_marked_then(self):
        box = self.copied()
        os.remove(os.path.join(box.data, "kept-inside-flatpak-copied"))
        box.run()
        shutil.rmtree(box.out)
        box.run()
        self.assertFalse(os.path.exists(box.out))

    def test_nothing_to_copy_yet_leaves_the_copy_for_later(self):
        box = self.sandbox()
        box.run()
        put(os.path.join(box.kept, "notes", "later.md"), "later\n")
        box.run()
        self.assertEqual(tree(box.out), ["notes/later.md"])


class StartScript(Case):
    def starts(self, box, times):
        """Runs delu-pad-start.sh `times` times; returns how often it ran Python."""
        root = os.path.join(box.temp.name, "app")
        calls = os.path.join(box.temp.name, "calls")
        put(os.path.join(root, "bin", "delu-pad-bin"), "#!/bin/sh\necho app\n")
        put(os.path.join(root, "stubs", "python3"), f'#!/bin/sh\necho python >>"{calls}"\nexec "{sys.executable}" "$@"\n')
        os.chmod(os.path.join(root, "bin", "delu-pad-bin"), 0o755)
        os.chmod(os.path.join(root, "stubs", "python3"), 0o755)
        os.makedirs(os.path.join(root, "share", "delu-pad"), exist_ok=True)
        shutil.copy(SCRIPT, os.path.join(root, "share", "delu-pad"))
        start = os.path.join(root, "bin", "delu-pad")
        script = read(os.path.join(FLATPAK, "delu-pad-start.sh"))
        for folder in ("/app/bin/", "/app/share/"):
            script = script.replace(folder, root + folder[len("/app") :])
        put(start, script)
        env = dict(box.env, PATH=os.path.join(root, "stubs") + os.pathsep + box.env["PATH"])
        for _ in range(times):
            done = subprocess.run(["sh", start], env=env, capture_output=True, text=True, timeout=60)
            self.assertEqual(done.stdout, "app\n", done.stderr)
        return len(read(calls).splitlines())

    def test_python_runs_once_with_sandbox_notes_to_copy(self):
        box = self.sandbox()
        put(os.path.join(box.kept, "notes", "a.md"), "a\n")
        self.assertEqual(self.starts(box, 3), 1)

    def test_python_runs_once_without_them(self):
        self.assertEqual(self.starts(self.sandbox(), 3), 1)

    def test_python_runs_again_for_notes_that_turn_up_later(self):
        box = self.sandbox()
        self.assertEqual(self.starts(box, 1), 1)
        put(os.path.join(box.kept, "notes", "later.md"), "later\n")
        self.assertEqual(self.starts(box, 2), 2)
        self.assertEqual(tree(box.out), ["notes/later.md"])


if __name__ == "__main__":
    unittest.main()
