"""Negative and positive checks of the offline trial ledger."""

import unittest

from report import records, summarize


class Accounting(unittest.TestCase):
    def setUp(self):
        self.rows = records()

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
