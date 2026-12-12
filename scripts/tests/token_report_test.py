"""Unit tests for scripts/token-report.py regressions() (repo review I02-11)."""
import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
spec = importlib.util.spec_from_file_location("token_report", os.path.join(HERE, "..", "token-report.py"))
token_report = importlib.util.module_from_spec(spec)
spec.loader.exec_module(token_report)


def summary(cost):
    return {
        "tokens_per_run": {"median": 100, "p95": 120},
        "cost_micro_usd_per_run": cost,
        "cache_hit_rate": None,
        "has_cache_data": False,
    }


class Regressions(unittest.TestCase):
    def test_same_numbers_pass(self):
        cost = {"median": 10, "p95": 12}
        self.assertEqual(token_report.regressions(summary(cost), summary(cost), 0.05), [])

    def test_unpriced_run_against_a_priced_baseline_is_reported(self):
        found = token_report.regressions(summary(None), summary({"median": 10, "p95": 12}), 0.05)
        self.assertEqual(len(found), 1)
        self.assertIn("no", found[0])

    def test_unpriced_baseline_and_run_pass(self):
        self.assertEqual(token_report.regressions(summary(None), summary(None), 0.05), [])


if __name__ == "__main__":
    unittest.main()
