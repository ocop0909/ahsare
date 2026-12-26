import unittest

from final_report import audit
from report import records, summarize


class Evidence(unittest.TestCase):
    def setUp(self):
        self.rows = records("trials")
        self.controls = records("checked")

    def test_a_passing_suite_can_fail_review(self):
        row = {"index": 1, "id": "x", "lean": {"trials": [{"candidate": "abc"}]}}
        replay = {
            "index": 1,
            "id": "x",
            "verified": [{"candidate": "abc", "sameAST": False}],
            "witness": {
                "digest": ["a", "b", "a"],
                "calls": 3,
                "beforeDifferences": 1,
                "afterDifferences": 1,
            },
        }
        self.assertFalse(audit(row, {"passed": 1}, replay))
        replay["witness"].update(digest=["a", "b", "b"], afterDifferences=0)
        self.assertTrue(audit(row, {"passed": 1}, replay))
        self.assertFalse(audit(row, {"passed": 0}, replay))

    def test_bad_control(self):
        self.controls[self.rows[0]["index"]]["before"]["code"] = 0
        with self.assertRaises(AssertionError):
            summarize(self.rows, self.controls)

    def test_missing_duplicate(self):
        for rows in [self.rows[:-1], self.rows + [self.rows[0]], self.rows[::-1]]:
            with self.assertRaises(AssertionError):
                summarize(rows, self.controls)

    def test_every_request(self):
        summary = summarize(self.rows, self.controls)
        for k, stats in summary["totals"].items():
            calls = [r[k]["model"] for r in self.rows if "model" in r[k]]
            self.assertEqual(len(calls), stats["requests"])
            self.assertEqual(
                sum(m["input"] + m["output"] for m in calls), stats["tokens"]
            )

    def test_reject_omitted_cost(self):
        r = next(r for r in self.rows if "model" in r["wide"])
        r["wide"]["model"]["input"] = 0
        with self.assertRaises(AssertionError):
            summarize(self.rows, self.controls)

    def test_wrong_file_not_credit(self):
        for r in self.rows:
            r["target"] = "unrelated.py"
        summary = summarize(self.rows, self.controls)
        self.assertEqual(summary["first"], 0)
        self.assertTrue(all(not s["passed"] for s in summary["totals"].values()))

    def test_reject_changed_suite(self):
        for r in self.rows:
            for k in ("wide", "lean"):
                if "suite" in r[k]:
                    r[k]["suite"]["counts"]["failed"] = 1
        self.assertTrue(
            all(
                not s["passed"]
                for s in summarize(self.rows, self.controls)["totals"].values()
            )
        )


if __name__ == "__main__":
    unittest.main()
