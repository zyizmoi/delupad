"""Unit tests for scripts/size-gate.py (repo review I02-02): python3 -m unittest discover -s scripts/tests -p '*_test.py'"""
import importlib.util
import json
import os
import subprocess
import sys
import tempfile
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
SCRIPT = os.path.join(HERE, "..", "size-gate.py")
spec = importlib.util.spec_from_file_location("size_gate", SCRIPT)
size_gate = importlib.util.module_from_spec(spec)
spec.loader.exec_module(size_gate)


class Verdicts(unittest.TestCase):
    def test_under_and_over(self):
        budgets = {"a": {"max": 10, "status": "measured"}}
        _, failed, errors = size_gate.verdicts({"a": 5}, budgets)
        self.assertFalse(failed)
        self.assertEqual(errors, [])
        _, failed, _ = size_gate.verdicts({"a": 11}, budgets)
        self.assertTrue(failed)

    def test_missing_key_is_an_error(self):
        _, failed, errors = size_gate.verdicts({"renamed": 5}, {"a": {"max": 10, "status": "stated"}})
        self.assertFalse(failed)
        self.assertEqual(len(errors), 1)

    def test_null_max_errors_unless_proposed(self):
        for status in ("stated", "measured"):
            _, _, errors = size_gate.verdicts({"a": 5}, {"a": {"max": None, "status": status}})
            self.assertEqual(len(errors), 1, status)
        rows, failed, errors = size_gate.verdicts({"a": 5}, {"a": {"max": None, "status": "proposed"}})
        self.assertEqual(errors, [])
        self.assertFalse(failed)
        self.assertEqual(rows[0][3], "no budget yet")

    def test_cli_exits_2_for_a_missing_budget(self):
        with tempfile.TemporaryDirectory() as d:
            budgets = os.path.join(d, "budgets.json")
            with open(budgets, "w") as fh:
                json.dump({"macos.dmg": {"max": 10, "status": "stated"}}, fh)
            binary = os.path.join(d, "bin")
            with open(binary, "wb") as fh:
                fh.write(b"x" * 4)
            r = subprocess.run([sys.executable, SCRIPT, "binary", binary, "--budgets", budgets], capture_output=True)
            self.assertEqual(r.returncode, 2, r.stderr)


if __name__ == "__main__":
    unittest.main()
