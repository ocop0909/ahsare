import unittest

from score import load, records, score, summarize, training


class Scores(unittest.TestCase):
    def setUp(self):
        self.allowed, _ = training(load("cases.json"))
        self.rows = records("compare")
        self.control = records("ready")

    def test_leakage(self):
        with self.assertRaises(AssertionError):
            training(load("../hundred/cases.json"))

    def test_missing_case(self):
        self.assertEqual(summarize()["n"], len(load("selected.json")))
        with self.assertRaises(AssertionError):
            score(
                self.rows[0],
                self.control[self.rows[-1]["index"]],
                "memory",
                self.allowed,
            )

    def test_enforce_no_model(self):
        row = self.rows[0]
        row["memory"]["lean"]["model"] = {"input": 1}
        with self.assertRaises(AssertionError):
            score(row, self.control[row["index"]], "memory", self.allowed)

    def test_invalid_learned_rule(self):
        row = next(r for r in self.rows if r["memory"]["lean"].get("trials"))
        row["memory"]["lean"]["trials"][0]["kind"] = "learn/unknown"
        with self.assertRaises(AssertionError):
            score(row, self.control[row["index"]], "memory", self.allowed)

    def test_path(self):
        row = next((r for r in self.rows if "selected" in r["memory"]["lean"]), None)
        if row:
            row["target"] = "unrelated"
            self.assertEqual(
                score(row, self.control[row["index"]], "memory", self.allowed)[
                    "passed"
                ],
                0,
            )


if __name__ == "__main__":
    unittest.main()
