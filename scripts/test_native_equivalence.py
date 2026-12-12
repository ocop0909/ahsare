#!/usr/bin/env python3
"""Unit tests for scripts/native_equivalence.py (no toolchain needed)."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import native_equivalence as ne  # noqa: E402

O = ne.Outcome


class CompareTests(unittest.TestCase):
    def test_two_different_errors_do_not_match(self):
        status, detail = ne.compare(O(1, "x", "error: A\n"), O(2, "y", "error: B\n"), True)
        self.assertEqual(status, "mismatch")
        status, _ = ne.compare(O(1, "x", "error: A\n"), O(1, "x", "error: B\n"), False)
        self.assertEqual(status, "mismatch")

    def test_return_value_text_is_program_output(self):
        # stdout is taken from `run --no-return-value`, so this line is the program's own.
        status, _ = ne.compare(O(0, "Return value: ABC\n", ""), O(0, "", ""), True)
        self.assertEqual(status, "mismatch")

    def test_output_is_compared_byte_for_byte(self):
        status, _ = ne.compare(O(0, "a\n", ""), O(0, "a", ""), True)
        self.assertEqual(status, "mismatch")
        status, _ = ne.compare(O(0, "a\n", ""), O(0, "a\r\n", ""), True)
        self.assertEqual(status, "mismatch")

    def test_different_output_is_a_mismatch(self):
        status, _ = ne.compare(O(0, "x", ""), O(0, "y", ""), True)
        self.assertEqual(status, "mismatch")

    def test_identical_success_matches(self):
        self.assertEqual(ne.compare(O(0, "a\nb\n", ""), O(0, "a\nb\n", ""), True)[0], "matched")

    def test_success_programs_must_succeed_on_both_sides(self):
        status, _ = ne.compare(O(1, "", "error: X\n"), O(1, "", "error: X\n"), True)
        self.assertEqual(status, "mismatch")

    def test_identical_errors_match_when_an_error_is_expected(self):
        a = O(1, "a\n", "error: Division by zero\n  --> div.ahs\n")
        b = O(1, "a\n", "error: Division by zero\n")
        self.assertEqual(ne.compare(a, b, False)[0], "matched")

    def test_an_error_test_needs_an_error_line(self):
        self.assertEqual(ne.compare(O(1, "", ""), O(1, "", ""), False)[0], "mismatch")

    def test_signals_and_timeouts_never_match(self):
        status, detail = ne.compare(O(-11, "", ""), O(-11, "", ""), False)
        self.assertEqual((status, detail), ("mismatch", "run: signal 11"))
        status, detail = ne.compare(O(0, "", ""), O(None, "", ""), True)
        self.assertEqual((status, detail), ("mismatch", "build: timeout"))

    def test_negative_programs_are_named(self):
        names = [n for n, _ in ne.NEGATIVE]
        self.assertEqual(len(names), len(set(names)))
        self.assertIn("call-depth", names)
        self.assertIn("loop-limit", names)


if __name__ == "__main__":
    unittest.main()
