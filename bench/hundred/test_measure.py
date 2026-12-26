"""Accounting and replay must fail closed even for selected edits."""

import unittest
from copy import deepcopy

from measure import records, score


class Evidence(unittest.TestCase):
    def setUp(self):
        controls = records("control")
        self.r, self.replay = next(
            (r, v)
            for r, v in zip(records("assist"), records("audit"), strict=True)
            if "selected" in r["lean"]
            and r["lean"]["suite"]["code"] == 0
            and r["lean"]["path"] == r["target"]
        )
        self.control = controls[self.r["index"]]

    def metrics(self):
        return score("assist", self.r, self.control, self.replay)

    def test_bad_path(self):
        self.r["target"] = self.replay["target"] = "unrelated.py"
        self.assertEqual(self.metrics()["passed"], 0)

    def test_audit_alias(self):
        self.replay["assist"]["candidate"] = "wrong"
        with self.assertRaises(AssertionError):
            self.metrics()

    def test_changed_behavior(self):
        copy = deepcopy(self.replay["assist"])
        copy.update(
            sameAST=True,
            neighbors={"before": 1, "after": 1, "calls": 1, "digests": ["a", "b", "a"]},
        )
        self.replay["assist"] = copy
        self.assertEqual(self.metrics()["reviewed"], 0)

    def test_missing_cases(self):
        self.control["suite"]["counts"]["passed"] += 1
        self.assertEqual(self.metrics()["passed"], 0)

    def test_failed_call(self):
        row, replay = next(
            (r, v)
            for r, v in zip(records("assist"), records("audit"), strict=True)
            if r["lean"].get("model") and "selected" not in r["lean"]
        )
        result = score("assist", row, records("control")[row["index"]], replay)
        self.assertEqual(result["passed"], 0)
        self.assertEqual(
            result["tokens"], sum(row["lean"]["model"][k] for k in ("input", "output"))
        )


if __name__ == "__main__":
    unittest.main()
