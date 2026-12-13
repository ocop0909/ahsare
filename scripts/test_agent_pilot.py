#!/usr/bin/env python3
"""Unit tests for scripts/agent_pilot.py (no agent, toolchain or Ahsare binary needed)."""

import io
import json
import sys
import tempfile
import unittest
from contextlib import redirect_stdout
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import agent_pilot as ap  # noqa: E402


def session(task, arm, tokens, success=True, claimed=True, tools=3):
    return {"task": task, "arm": arm, "tokens": tokens, "success": success,
            "claimed_pass": claimed, "tool_uses": tools}


class PairedDifferenceTests(unittest.TestCase):
    def test_mean_and_interval_of_per_task_differences(self):
        sessions = []
        # Task means: A = 100, 200, 300; B = 110, 230, 310 -> differences 10, 30, 10.
        for task, a, b in [("t1", 100, 110), ("t2", 200, 230), ("t3", 300, 310)]:
            sessions += [session(task, "A", a - 5), session(task, "A", a + 5),
                         session(task, "B", b), session(task, "B", b)]
        mean, low, high, n = ap.paired_difference(sessions, "B", "A")
        self.assertEqual(n, 3)
        self.assertAlmostEqual(mean, 50 / 3)
        # Sample sd of (10, 30, 10) is 11.547; se = 6.667; t(2) = 4.303.
        self.assertAlmostEqual(high - mean, 4.303 * 11.547005 / 3 ** 0.5, places=3)
        self.assertAlmostEqual(mean - low, high - mean)

    def test_tasks_missing_an_arm_are_left_out(self):
        sessions = [session("t1", "A", 10), session("t1", "B", 20),
                    session("t2", "A", 10), session("t2", "B", 40),
                    session("t3", "A", 10)]
        mean, _, _, n = ap.paired_difference(sessions, "B", "A")
        self.assertEqual((mean, n), (20, 2))

    def test_one_task_has_no_interval(self):
        sessions = [session("t1", "A", 10), session("t1", "B", 20)]
        self.assertEqual(ap.paired_difference(sessions, "B", "A"), (10, None, None, 1))

    def test_t_quantile_falls_back_to_the_normal_value(self):
        self.assertEqual(ap.t_975(5), 2.571)
        self.assertEqual(ap.t_975(1000), 1.96)


class ReportTests(unittest.TestCase):
    def render(self, sessions):
        with tempfile.TemporaryDirectory() as tmp:
            path = Path(tmp) / "results.json"
            path.write_text(json.dumps({"sessions": sessions}), encoding="utf-8")
            out = io.StringIO()
            with redirect_stdout(out):
                ap.report(path)
            return out.getvalue()

    def test_false_success_and_undefined_cost(self):
        sessions = []
        for arm in ap.ARMS:
            ok = arm != "D"
            sessions += [session("t1", arm, 100, success=ok), session("t2", arm, 300, success=ok)]
        text = self.render(sessions)
        self.assertIn("| D | 2 | 0 | 2 | 400 | undefined | 300 | 6 |", text)
        self.assertIn("| A | 2 | 2 | 0 | 400 | 200 | 300 | 6 |", text)

    def test_paired_rows_are_printed(self):
        sessions = []
        for task, extra in [("t1", 10), ("t2", 30), ("t3", 10)]:
            for arm, base in zip(ap.ARMS, (100, 120, 105, 105)):
                sessions.append(session(task, arm, base + (extra if arm == "B" else 0)))
        text = self.render(sessions)
        self.assertIn("| C − B | 3 | -31.7 |", text)
        self.assertIn("| D − C | 3 | 0.0 | 0.0 … 0.0 |", text)


if __name__ == "__main__":
    unittest.main()
