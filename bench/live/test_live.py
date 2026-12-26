"""Accounting tests. No network, model or external Python project is required."""

import unittest
from copy import deepcopy

from report import DATA, paired, records, report


class LiveResults(unittest.TestCase):
    def setUp(self):
        self.rows = records(DATA / "paired.jsonl")
        self.proofs = records(DATA / "replay.jsonl")

    def test_strict_pairs(self):
        for bad in [self.rows[:-1], self.rows + [self.rows[0]]]:
            with self.assertRaises(AssertionError):
                paired(bad, self.proofs, DATA)

    def test_every_token_counts(self):
        totals = report()["total"]
        for arm, cost in totals.items():
            rows = [r for r in self.rows if r["arm"] == arm]
            self.assertEqual(
                cost["tokens"],
                sum(t["input"] + t["output"] for row in rows for t in row["attempts"]),
            )
            self.assertEqual(
                cost["attempts"], sum(len(row["attempts"]) for row in rows)
            )

    def test_failing_boundary_excludes_false_positive(self):
        record = next(
            r for r in self.rows if r["issue"] == 602 and r["arm"] == "ahsare"
        )
        self.assertEqual(record["suite"]["code"], 0)
        self.assertNotEqual(record["extra"]["code"], 0)
        self.assertEqual(report()["cases"][602]["ahsare"]["passed"], 0)

    def test_replay_must_match_candidate(self):
        altered = deepcopy(self.proofs)
        altered[0]["candidate"] = "0" * 64
        with self.assertRaises(AssertionError):
            paired(self.rows, altered, DATA)


if __name__ == "__main__":
    unittest.main()
