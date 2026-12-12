#!/usr/bin/env python3
"""The idle probe's settle wait (`idle_probe.wait_for_quiescence`), on a fake clock.

    python3 tools/perf/test_idle_probe.py

The probe must not measure a window until CPU has stayed under the threshold for the
consecutive run, must honour the minimum wait, and must fail past the cap. The fake
usage charges one scripted CPU% per elapsed second, so no real sleeps are involved.
"""
import importlib.util
import os
import unittest

HERE = os.path.dirname(os.path.abspath(__file__))
_spec = importlib.util.spec_from_file_location("idle_probe", os.path.join(HERE, "idle_probe.py"))
idle_probe = importlib.util.module_from_spec(_spec)
_spec.loader.exec_module(idle_probe)


class Clock:
    def __init__(self):
        self.t = 0.0

    def monotonic(self):
        return self.t

    def sleep(self, seconds):
        self.t += seconds


class FakeUsage:
    """`pcts[i]` is the CPU% charged over the i-th elapsed second (the last repeats)."""

    def __init__(self, clock, pcts):
        self.clock = clock
        self.pcts = list(pcts)
        self.cpu = 0.0
        self.prev_t = None
        self.i = 0

    def read(self, pid):
        now = self.clock.t
        if self.prev_t is not None:
            pct = self.pcts[min(self.i, len(self.pcts) - 1)] if self.pcts else 0.0
            self.i += 1
            self.cpu += pct / 100 * (now - self.prev_t)
        self.prev_t = now
        return now, self.cpu, 0.0, 0


def settle(pcts, **kw):
    clock = Clock()
    got = idle_probe.wait_for_quiescence(
        FakeUsage(clock, pcts), 1, "test window",
        sleep=clock.sleep, monotonic=clock.monotonic, **kw)
    return got, clock


class Quiescence(unittest.TestCase):
    def test_settled_app_settles_after_the_consecutive_run(self):
        got, _ = settle([0.1], threshold_pct=0.5, consecutive=5, timeout=60)
        self.assertEqual(got, 5.0)

    def test_busy_start_delays_settle_until_the_run(self):
        got, _ = settle([50, 50, 0.1], threshold_pct=0.5, consecutive=3, timeout=60)
        self.assertEqual(got, 5.0)

    def test_a_spike_inside_the_run_resets_it(self):
        got, _ = settle([0.1, 0.1, 50, 0.1], threshold_pct=0.5, consecutive=3, timeout=60)
        self.assertEqual(got, 6.0)

    def test_minimum_is_honoured_even_when_already_settled(self):
        got, _ = settle([0.1], threshold_pct=0.5, consecutive=2, timeout=60, minimum=10)
        self.assertEqual(got, 10.0)

    def test_spike_inside_the_minimum_still_resets_the_run(self):
        got, _ = settle([0.1, 0.1, 0.1, 50, 0.1], threshold_pct=0.5, consecutive=2,
                        timeout=60, minimum=5)
        self.assertEqual(got, 6.0)

    def test_just_above_the_threshold_does_not_count_but_just_below_does(self):
        clock = Clock()
        with self.assertRaises(RuntimeError):
            idle_probe.wait_for_quiescence(
                FakeUsage(clock, [0.51]), 1, "test window", threshold_pct=0.5,
                consecutive=1, timeout=3, sleep=clock.sleep, monotonic=clock.monotonic)
        got, _ = settle([0.49], threshold_pct=0.5, consecutive=1, timeout=3)
        self.assertEqual(got, 1.0)

    def test_never_settled_fails_past_the_cap_with_recent_samples(self):
        clock = Clock()
        with self.assertRaises(RuntimeError) as cm:
            idle_probe.wait_for_quiescence(
                FakeUsage(clock, [90]), 1, "stress hidden", threshold_pct=0.5,
                consecutive=5, timeout=5, sleep=clock.sleep, monotonic=clock.monotonic)
        self.assertIn("stress hidden did not settle within 5s", str(cm.exception))
        self.assertIn("90.0", str(cm.exception))
        self.assertGreater(clock.t, 5)


class StopApp(unittest.TestCase):
    """`stop_app` ends the child it is given, killing it when terminate is ignored."""

    def test_a_child_that_ignores_terminate_is_killed(self):
        import subprocess, sys
        code = "import signal, time; signal.signal(signal.SIGTERM, signal.SIG_IGN); print('ready', flush=True); time.sleep(60)"
        p = subprocess.Popen([sys.executable, "-c", code], stdout=subprocess.PIPE, text=True)
        self.assertEqual(p.stdout.readline().strip(), "ready")
        idle_probe.stop_app(p, grace=0.5)
        self.assertIsNotNone(p.poll())
        p.stdout.close()

    def test_a_finished_child_is_left_alone(self):
        import subprocess, sys
        p = subprocess.Popen([sys.executable, "-c", "pass"])
        p.wait()
        idle_probe.stop_app(p)
        self.assertEqual(p.returncode, 0)


if __name__ == "__main__":
    unittest.main()
