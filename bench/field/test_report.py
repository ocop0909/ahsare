"""Small checks for accounting errors that could turn failure into apparent savings."""

import unittest
from pathlib import Path
from tempfile import TemporaryDirectory

from compact import anchor
from constraint import grammar
from report import load, paired


class Metrics(unittest.TestCase):
    def test_undefined_cost_when_no_repairs(self):
        score = paired([{"a": (False, 50), "b": (False, 1)}], "a", "b")
        self.assertIsNone(score["savingPerSuccess"])
        self.assertIsNone(score["savingPerSuccess95"])
        self.assertEqual(score["undefinedDraws"], 10000)

    def test_failed_calls_still_cost_tokens(self):
        rows = [
            {"a": (True, 20), "b": (True, 10)},
            {"a": (False, 10), "b": (False, 50)},
        ]
        score = paired(rows, "a", "b")
        self.assertEqual(score["savingPerSuccess"], -1)
        self.assertEqual(score["deltaTokens"], 30)
        self.assertIsNone(score["savingPerSuccess95"])

    def test_context_is_minimal_and_unambiguous(self):
        lines = [b"a", b" x", b"y", b"b", b"x", b"y"]
        self.assertEqual(anchor(lines, 0, 1), b"")
        self.assertEqual(anchor(lines, 2, 3), b"= a\n=  x\n")
        with self.assertRaises(ValueError):
            anchor([b"x", b"x"], 0, 1)
        with self.assertRaises(ValueError):
            anchor([b"...", b"x", b"other", b"x"], 1, 2)

    def test_duplicate_rows_rejected(self):
        with TemporaryDirectory() as folder:
            root = Path(folder)
            (root / "data.jsonl").write_text('{"id":"a"}\n' * 2)
            with self.assertRaises(AssertionError):
                load(root, "data", 2)

    def test_grammar_only_allows_unique_visible_choices(self):
        before = '  örnek("a")\nelse:\n  else:\n...\nprivate\n'.encode()
        view = '== example.py:1-4\n  örnek("a")\nelse:\n  else:\n...\n'
        self.assertEqual(
            grammar(before, view).splitlines()[1], r'old ::= "örnek(\"a\")"'
        )
        with self.assertRaises(ValueError):
            grammar(before, "else:\n...\n")


if __name__ == "__main__":
    unittest.main()
