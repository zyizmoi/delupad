"""The Flatpak's copy of notes held inside the sandbox (platforms/linux/flatpak).

Runs the real script and the real start script against throwaway home folders: no Flatpak, no app.
"""

import fcntl
import importlib.util
import json
import os
import random
import resource
import shutil
import subprocess
import sys
import tempfile
import time
import unittest
from unittest import mock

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


def small_files_only():
    """Makes every write past 2000 bytes fail part-way, as a full disk does."""
    resource.setrlimit(resource.RLIMIT_FSIZE, (2000, 2000))


class Documents(Case):
    """Nothing in Documents is written over, and a failure leaves nothing half-made there."""

    def lost(self, box, notes):
        """Notes an earlier bundle kept only in its cache, already copied aside."""
        box.cache("0.json", notes, folder=box.aside)

    def test_a_note_on_disk_at_its_path_is_not_written_again(self):
        box = self.sandbox()
        put(os.path.join(box.real, "notes", "a.md"), "# A\n\nsome **bold** words, a [link](b.md)\n")
        self.lost(box, {"Delupad/notes/a.md": ("A", "some bold words, a link")})
        box.run()
        self.assertFalse(os.path.exists(box.recovered))

    def test_the_apps_own_xml_notes_on_disk_are_not_written_again(self):
        box = self.sandbox()
        # As Delupad saves it; the cache holds the blocks' plain text.
        put(
            os.path.join(box.real, "notes", "Ham & eggs.xml"),
            "<title>Ham &amp; eggs</title>\n<p>Salt &amp; pepper &lt;b&gt; un<b>believ</b>able "
            '<a href="https://example.com/x">a link</a></p>\n<ul>\n  <li>one</li>\n</ul>\n',
        )
        body = "Salt & pepper <b> unbelievable a link\none"
        self.lost(box, {"Delupad/notes/Ham & eggs.xml": ("Ham & eggs", body)})
        box.run()
        self.assertFalse(os.path.exists(box.recovered))

    def test_another_note_under_the_same_name_is_still_recovered(self):
        box = self.sandbox()
        put(os.path.join(box.real, "notes", "Untitled.md"), "written on the desktop\n")
        self.lost(box, {"Delupad/notes/Untitled.md": ("Untitled", "words only the sandbox had")})
        box.run()
        self.assertIn("words only the sandbox had", read(os.path.join(box.recovered, "Untitled.md")))

    def test_a_failed_write_leaves_no_partial_file_and_no_numbers(self):
        box = self.sandbox()
        self.lost(box, {"Delupad/notes/big.md": ("Big", "word " * 1000)})
        for _ in range(3):
            code, errors = box.run(preexec_fn=small_files_only)
            self.assertNotEqual(code, 0, errors)
            self.assertEqual(os.listdir(box.recovered), [])
        box.run()
        self.assertEqual(os.listdir(box.recovered), ["Big.md"])
        self.assertEqual(read(os.path.join(box.recovered, "Big.md")), "Big\n\n" + "word " * 1000 + "\n")

    def test_a_failed_copy_leaves_nothing_behind_in_documents(self):
        for failure in ("unreadable", "too big"):
            with self.subTest(failure):
                box = self.sandbox()
                put(os.path.join(box.kept, "notes", "a.md"), "a\n")
                put(os.path.join(box.kept, "notes", "b.md"), "b " * 2000)
                options = {}
                if failure == "unreadable":
                    os.chmod(os.path.join(box.kept, "notes", "b.md"), 0)
                else:
                    options = {"preexec_fn": small_files_only}
                for _ in range(2):
                    box.run(**options)
                    self.assertEqual(os.listdir(box.real), [])
                os.chmod(os.path.join(box.kept, "notes", "b.md"), 0o644)
                box.run()
                self.assertEqual(tree(box.out), ["notes/a.md", "notes/b.md"])

    def test_a_file_already_there_keeps_its_name_and_text(self):
        box = self.sandbox()
        put(os.path.join(box.recovered, "A.md"), "mine\n")
        # A start stopped between linking and tidying leaves the temporary name on a finished note.
        os.link(os.path.join(box.recovered, "A.md"), os.path.join(box.recovered, ".delu-pad-writing"))
        self.lost(box, {"Delupad/notes/a.md": ("A", "other words")})
        box.run()
        self.assertEqual(tree(box.recovered), ["A 2.md", "A.md"])
        self.assertEqual(read(os.path.join(box.recovered, "A.md")), "mine\n")

    def test_it_writes_where_hard_links_are_not_supported(self):
        spec = importlib.util.spec_from_file_location("keep_sandbox_notes", SCRIPT)
        script = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(script)
        box = self.sandbox()
        os.makedirs(box.recovered)
        with mock.patch.object(script.os, "link", side_effect=PermissionError):
            for text in ("one\n", "two\n", "two\n"):
                script.write_new(box.recovered, "T", text)
        self.assertEqual(tree(box.recovered), ["T 2.md", "T.md"])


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
