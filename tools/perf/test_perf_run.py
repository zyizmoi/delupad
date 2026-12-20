#!/usr/bin/env python3
"""The devtools bench line parser (perf_run.BENCH), on a captured line.

    python3 tools/perf/test_perf_run.py

`apps/delu-pad/src/devtools.rs` prints the step and frame statistics with a
`p99` (since 478db4c4), so the parser must accept it; the frame half also has
lines from builds that did not print a step `p99`. A line that does not parse
here is dropped from bench.json and the DAG reports the metric missing.
"""
import importlib.util
import json
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("perf_run", os.path.join(HERE, "perf_run.py"))
perf_run = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(perf_run)

# Captured from the devtools build at d29434ff (bench.json, typing_scroll).
CAPTURED = (
    'bench "key backspace" x100: frame mean 0.23 drops 0 over 8.3 0: '
    'step [p50 3.79 p95 4.67 p99 19.97 max 20.89] frame [p50 0.22 p95 0.26 p99 0.29 max 0.38] '
    'editor render [p50 0.00 p95 0.00 p99 0.00 max 0.00] '
    'root render [p50 0.03 p95 0.04 p99 0.04 max 0.04] ms '
    'renders {Editor: 1.02, MarginView: 1, Palette: 0.04, StatusBar: 0.04, TextField: 0.02, '
    'TopBar: 0.04, TouchLayer: 1, TouchSidebar: 0.04, Workspace: 2.04} '
    'reused {Editor: 1.02, MarginView: 1.04, Palette: 2, StatusBar: 2, TopBar: 2, TouchLayer: 1.04, '
    'TouchSidebar: 2} draws 2.04'
)


class BenchLine(unittest.TestCase):
    def test_a_captured_step_with_p99_parses(self):
        m = perf_run.BENCH.search(CAPTURED)
        self.assertIsNotNone(m, "the devtools line with a step p99 was dropped")
        row = {k: (v if k == "label" else float(v)) for k, v in m.groupdict().items()}
        self.assertEqual(row["label"], "key backspace")
        self.assertEqual(row["n"], 100.0)
        self.assertEqual(row["sp50"], 3.79)
        self.assertEqual(row["sp95"], 4.67)
        self.assertEqual(row["smax"], 20.89)
        self.assertEqual(row["fp50"], 0.22)
        self.assertEqual(row["fp95"], 0.26)
        self.assertEqual(row["fp99"], 0.29)
        self.assertEqual(row["fmax"], 0.38)

    def test_a_line_without_step_p99_or_frame_mean_still_parses(self):
        line = 'bench "type x" x100: step [p50 1.0 p95 2.0 max 3.0] frame [p50 4.0 p95 5.0 max 6.0]'
        m = perf_run.BENCH.search(line)
        self.assertIsNotNone(m)
        self.assertEqual(float(m["sp95"]), 2.0)
        self.assertEqual(float(m["fp95"]), 5.0)
        self.assertIsNone(m["fp99"])

    def test_other_lines_are_not_bench_rows(self):
        self.assertIsNone(perf_run.BENCH.search("devtools: idle 5000ms draws 0 renders {} reused {}"))


class SettleMetric(unittest.TestCase):
    def test_settle_seconds_is_the_max_of_the_visible_and_hidden_waits(self):
        idle_j = {"scenes": {
            "large": {"visible": {"cpu": 0.1, "footprint_mib": 80.0, "settle_seconds": 31.0,
                                  "wakeups_per_s": 2.0},
                      "hidden": {"cpu": 0.05, "settle_seconds": 5.0, "wakeups_per_s": 2.4}},
            "stress": {"visible": {"cpu": 0.2, "footprint_mib": 300.0, "settle_seconds": 92.0,
                                   "wakeups_per_s": 2.1},
                       "hidden": {"cpu": 0.02, "settle_seconds": 120.0, "wakeups_per_s": 2.2}},
        }}
        m = perf_run.metrics(idle_j, None)
        self.assertEqual(m["idle.settle_seconds.2k"], 31.0)
        self.assertEqual(m["idle.settle_seconds.15k"], 120.0)

    def test_a_run_without_settle_rows_has_no_settle_metric(self):
        idle_j = {"scenes": {"large": {"visible": {"cpu": 0.1, "footprint_mib": 80.0}}}}
        m = perf_run.metrics(idle_j, None)
        self.assertNotIn("idle.settle_seconds.2k", m)
        self.assertNotIn("idle.settle_seconds.15k", m)


class MissingMetrics(unittest.TestCase):
    """report's missing rule: a binding budget counts only for a source this run included."""

    @classmethod
    def setUpClass(cls):
        budgets_path = os.path.join(HERE, "..", "..", ".config", "budgets.json")
        with open(budgets_path) as fh:
            cls.budgets = json.load(fh)

    def idle_metrics(self):
        """The metrics of a complete idle.json (the 2k and 15k scenes the probe writes)."""
        idle_j = {"scenes": {
            "large": {"visible": {"cpu": 0.1, "footprint_mib": 80.0, "settle_seconds": 31.0,
                                  "wakeups_per_s": 2.0},
                      "hidden": {"cpu": 0.05, "settle_seconds": 5.0, "wakeups_per_s": 2.4}},
            "stress": {"visible": {"cpu": 0.2, "footprint_mib": 300.0, "settle_seconds": 92.0,
                                   "wakeups_per_s": 2.1},
                       "hidden": {"cpu": 0.02, "settle_seconds": 120.0, "wakeups_per_s": 2.2},
                       "added_seconds": 1.0, "renamed_seconds": 1.1},
        }}
        return perf_run.metrics(idle_j, None)

    def test_every_produced_metric_names_a_result_file(self):
        self.assertTrue(set(perf_run.PRODUCED.values())
                        <= {"idle.json", "bench.json", "graph.json", "web.json"})

    def test_ci_idle_only_run_is_not_missing_bench_metrics(self):
        # the local CI perf-report: idle only, --required names only idle metrics,
        # and there is no bench.json in the run.
        required = ["idle.cpu_pct.2k", "idle.cpu_pct.15k",
                    "idle.settle_seconds.2k", "idle.settle_seconds.15k"]
        missing = perf_run.missing_metrics(self.idle_metrics(), self.budgets, required, {"idle.json"})
        self.assertEqual(missing, [])

    def test_full_perf_run_without_bench_json_still_fails(self):
        # the local perf run report: no --required, so DEFAULT_REQUIRED asks for bench
        # latency. A lost bench.json must not pass, and neither must the other
        # binding bench budgets it carried (note_scroll is not in DEFAULT_REQUIRED).
        missing = perf_run.missing_metrics(self.idle_metrics(), self.budgets,
                                           perf_run.DEFAULT_REQUIRED, {"idle.json"})
        self.assertIn("latency.typing_p95_ms", missing)
        self.assertIn("latency.note_scroll_p95_ms", missing)

    def test_idle_run_missing_a_binding_idle_metric_still_fails(self):
        # idle.json is present, so its stated/measured budgets are binding even
        # when --required does not name them (footprint is not in CI's list).
        m = self.idle_metrics()
        del m["idle.footprint_mib.2k"]
        required = ["idle.cpu_pct.2k", "idle.cpu_pct.15k",
                    "idle.settle_seconds.2k", "idle.settle_seconds.15k"]
        missing = perf_run.missing_metrics(m, self.budgets, required, {"idle.json"})
        self.assertEqual(missing, ["idle.footprint_mib.2k"])


class Verdicts(unittest.TestCase):
    def test_max_and_min_both_gate(self):
        self.assertEqual(perf_run.verdict(9, {"max": 8}), "OVER")
        self.assertEqual(perf_run.verdict(0.8, {"min": 0.85}), "UNDER")
        self.assertEqual(perf_run.verdict(0.9, {"min": 0.85, "max": 1}), "ok")
        self.assertEqual(perf_run.verdict(1, {"status": "stated"}), "no budget")
        self.assertEqual(perf_run.verdict(1, None), "no budget")

    def test_every_produced_metric_is_known(self):
        m = perf_run.metrics(None, None)
        self.assertEqual(m, {})
        self.assertIn("latency.open_note_ms", perf_run.PRODUCED)

if __name__ == "__main__":
    unittest.main()
