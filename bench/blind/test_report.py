"""Accounting and evidence checks. Uses only the Python standard library."""

import unittest
from copy import deepcopy

from report import DATA, cohort, comparisons, index, inputs, load


class Trial(unittest.TestCase):
    def setUp(self):
        self.rows = cohort(DATA, inputs())

    def test_duplicates(self):
        with self.assertRaises(AssertionError):
            index([{"id": "a"}, {"id": "a"}], ["a", "b"])

    def test_false_positive_remains_visible(self):
        comparisons(DATA, self.rows)
        task = next(t for t in self.rows if t["id"].startswith("0989e06"))
        self.assertEqual(task["rules"]["suitePass"], 1)
        self.assertFalse(task["differential"]["matches"])
        self.assertEqual(task["rules"]["exact"], 0)

    def test_bad_hash_is_rejected(self):
        from report import decision

        hit = deepcopy(
            next(t for t in load(DATA / "exception.jsonl") if t.get("exact"))
        )
        hit["attempts"][-1]["candidate"] = "0" * 64
        with self.assertRaises(AssertionError):
            decision(hit, "rules", hit["reference"])

    def test_fallback_charges_all_attempts(self):
        pairs = [t for t in self.rows if "rules" in t]
        self.assertTrue(any(not t["valid"] for t in pairs))
        for t in pairs:
            count = t["model"]["tokens"] if not t["rules"]["selected"] else 0
            self.assertEqual(t["replay"]["tokens"], count)
            if not t["valid"]:
                self.assertEqual(t["replay"]["suitePass"], 0)


if __name__ == "__main__":
    unittest.main()
