"""Negative and positive checks of the offline trial ledger."""

import json
import unittest

from report import DATA, records, summarize


class Accounting(unittest.TestCase):
    def setUp(self):
        self.rows = records()

    def test_keep_exploration_separate(self):
        cases = {r["id"]: r for r in self.rows if r["arm"] == "guarded"}
        followup = [
            json.loads(line)
            for line in (DATA / "patterns.jsonl").read_text().splitlines()
        ]
        self.assertEqual(sorted(r["id"] for r in followup), sorted(cases))
        for row in followup:
            ref = cases[row["id"]]
            self.assertEqual(row["base"], ref["base"])
            self.assertEqual(row["original"], ref["original"])
            self.assertNotIn("calls", row)
            attempts = row["attempts"]
            self.assertLessEqual(len(attempts), 24)
            seen = {ref["original"]}
            for i, t in enumerate(attempts):
                self.assertNotIn(t["candidate"], seen)
                seen.add(t["candidate"])
                self.assertTrue(t["payload"])
                if t["public"]["code"] == 0:
                    self.assertEqual(i, len(attempts) - 1)
            selected = bool(attempts and attempts[-1]["public"]["code"] == 0)
            self.assertEqual(selected, "extra" in row)
            self.assertEqual(selected, "suite" in row)
            self.assertEqual(
                row["passed"],
                selected
                and row["extra"]["code"] == 0
                and row["suite"] == ref["control"]["suite"],
            )

    def test_require_exact_pairs(self):
        for rows in [self.rows[:-1], self.rows + [self.rows[1]]]:
            with self.assertRaises(AssertionError):
                summarize(rows)

    def test_charge_failed_attempts(self):
        summary = summarize(self.rows)
        for arm, cost in summary["totals"].items():
            calls = [t for r in self.rows if r["arm"] == arm for t in r["calls"]]
            self.assertEqual(cost["requests"], len(calls))
            self.assertEqual(
                cost["tokens"], sum(t["input"] + t["output"] for t in calls)
            )

    def test_without_control(self):
        for r in self.rows:
            r["control"]["extra"]["code"] = 0
        with self.assertRaises(AssertionError):
            summarize(self.rows)

    def test_wrong_report(self):
        next(r for r in self.rows if r["arm"] == "guarded")["context"] = "changed"
        with self.assertRaises(AssertionError):
            summarize(self.rows)

    def test_changed_suite_fails(self):
        selected = next(
            r
            for r in self.rows
            if r.get("suite") == r["control"]["suite"] and r["extra"]["code"] == 0
        )
        selected["suite"]["counts"]["failed"] = 1
        self.assertEqual(
            summarize(self.rows)["cases"][selected["id"]][selected["arm"]]["passed"], 0
        )

    def test_reject_bad_reply(self):
        selected = next(r for r in self.rows if "suite" in r and r["calls"])
        selected["calls"][-1]["replyText"] += " "
        with self.assertRaises(AssertionError):
            summarize(self.rows)


if __name__ == "__main__":
    unittest.main()
