#!/usr/bin/env python3
"""bundle.py --check-no-delu: a shipped bundle must carry no Delu sidecars or relations log.

Run by CI's script-tests step (python3 -m unittest discover -s scripts/tests -p '*_test.py').
"""

import os
import shutil
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
WEB = os.path.abspath(os.path.join(HERE, "..", "..", "platforms", "web"))
sys.path.insert(0, WEB)

import bundle  # noqa: E402


def pack_library(files):
    """Pack {relative path: text} into a temp .qmdb and return its path."""
    base = tempfile.mkdtemp(prefix="web-bundle-test-")
    root = os.path.join(base, "lib")
    os.makedirs(root)
    for rel, text in files.items():
        path = os.path.join(root, rel)
        os.makedirs(os.path.dirname(path), exist_ok=True)
        with open(path, "w", encoding="utf-8") as f:
            f.write(text)
    out = os.path.join(base, "bundle.qmdb")
    bundle.pack(root, out)
    return out


class CheckNoDeluTest(unittest.TestCase):
    def tearDown(self):
        for path in getattr(self, "bundles", []):
            sibling = path[:-len(".qmdb")] + ".seed.json"
            if os.path.exists(sibling):
                os.remove(sibling)
            shutil.rmtree(os.path.dirname(path), ignore_errors=True)

    def packed(self, files):
        if not hasattr(self, "bundles"):
            self.bundles = []
        path = pack_library(files)
        self.bundles.append(path)
        return path

    def test_a_clean_bundle_passes(self):
        path = self.packed({
            "Note.md": "# Note\n\nWords.\n",
            ".delu/library/meta/demoseed.json": '{"v": 1, "items": []}',
            ".delu/folder-order": "{}\n",
        })
        self.assertEqual(bundle.delu_sidecars(bundle.read_entries(path)), [])
        bundle.check_no_delu([path])  # must not exit

    def test_annotation_sidecars_fail(self):
        path = self.packed({
            "Note.md": "# Note\n\nWords.\n",
            ".delu/annotations/abc.jsonl": '{"type": "created"}\n',
        })
        with self.assertRaises(SystemExit) as cm:
            bundle.check_no_delu([path])
        self.assertEqual(cm.exception.code, 1)

    def test_relations_log_fails(self):
        path = self.packed({
            "Note.md": "# Note\n\nWords.\n",
            ".delu/graph/relations.jsonl": '{"type": "proposed"}\n',
        })
        with self.assertRaises(SystemExit) as cm:
            bundle.check_no_delu([path])
        self.assertEqual(cm.exception.code, 1)

    def test_manifest_lists_sidecars_so_refresh_can_drop_them(self):
        import json

        path = self.packed({
            "Note.md": "# Note\n\nWords.\n",
            ".delu/annotations/abc.jsonl": '{"type": "created"}\n',
            ".delu/graph/relations.jsonl": '{"type": "proposed"}\n',
            ".delu/folder-order": "{}\n",
        })
        sibling = path[:-len(".qmdb")] + ".seed.json"
        with open(sibling) as f:
            files = json.load(f)["files"]
        self.assertIn(".delu/annotations/abc.jsonl", files)
        self.assertIn(".delu/graph/relations.jsonl", files)
        self.assertNotIn(".delu/folder-order", files)


if __name__ == "__main__":
    unittest.main()
