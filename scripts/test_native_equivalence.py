#!/usr/bin/env python3
"""Unit tests for scripts/native_equivalence.py (no toolchain needed)."""

import sys
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import native_equivalence as ne  # noqa: E402

O = ne.Outcome


def child(stdout=b"", stderr=b"", code=0):
    """Runs a real Python subprocess writing exactly these bytes, through ne.run."""
    script = (
        "import sys;"
        f"sys.stdout.buffer.write({stdout!r});"
        f"sys.stderr.buffer.write({stderr!r});"
        f"sys.exit({code})"
    )
    return ne.run([sys.executable, "-c", script])


class CompareTests(unittest.TestCase):
    def test_two_different_errors_do_not_match(self):
        status, detail = ne.compare(O(1, b"x", b"error: A\n"), O(2, b"y", b"error: B\n"), True)
        self.assertEqual(status, "mismatch")
        status, _ = ne.compare(O(1, b"x", b"error: A\n"), O(1, b"x", b"error: B\n"), False)
        self.assertEqual(status, "mismatch")

    def test_return_value_text_is_program_output(self):
        # stdout is taken from `run --no-return-value`, so this line is the program's own.
        status, _ = ne.compare(O(0, b"Return value: ABC\n", b""), O(0, b"", b""), True)
        self.assertEqual(status, "mismatch")

    def test_output_is_compared_byte_for_byte(self):
        status, _ = ne.compare(O(0, b"a\n", b""), O(0, b"a", b""), True)
        self.assertEqual(status, "mismatch")
        status, _ = ne.compare(O(0, b"a\n", b""), O(0, b"a\r\n", b""), True)
        self.assertEqual(status, "mismatch")

    def test_different_output_is_a_mismatch(self):
        status, _ = ne.compare(O(0, b"x", b""), O(0, b"y", b""), True)
        self.assertEqual(status, "mismatch")

    def test_identical_success_matches(self):
        self.assertEqual(
            ne.compare(O(0, b"a\nb\n", b""), O(0, b"a\nb\n", b""), True)[0], "matched"
        )

    def test_success_programs_must_succeed_on_both_sides(self):
        status, _ = ne.compare(O(1, b"", b"error: X\n"), O(1, b"", b"error: X\n"), True)
        self.assertEqual(status, "mismatch")

    def test_identical_errors_match_when_an_error_is_expected(self):
        a = O(1, b"a\n", b"error: Division by zero\n  --> div.ahs\n")
        b = O(1, b"a\n", b"error: Division by zero\n")
        self.assertEqual(ne.compare(a, b, False)[0], "matched")
        expected = (b"a\n", "error: Division by zero")
        self.assertEqual(ne.compare(a, b, False, expected)[0], "matched")

    def test_the_same_wrong_error_on_both_sides_fails(self):
        a = O(1, b"", b"error: Cannot apply `+` to String and Int\n")
        status, detail = ne.compare(a, a, False, (b"", "error: Integer overflow"))
        self.assertEqual(status, "mismatch")
        self.assertIn("Integer overflow", detail)
        # The right error after the wrong output fails too.
        b = O(1, b"half\n", b"error: Integer overflow\n")
        self.assertEqual(ne.compare(b, b, False, (b"", "error: Integer overflow"))[0], "mismatch")

    def test_an_error_test_needs_an_error_line(self):
        self.assertEqual(ne.compare(O(1, b"", b""), O(1, b"", b""), False)[0], "mismatch")

    def test_signals_and_timeouts_never_match(self):
        status, detail = ne.compare(O(-11, b"", b""), O(-11, b"", b""), False)
        self.assertEqual((status, detail), ("mismatch", "run: signal 11"))
        status, detail = ne.compare(O(0, b"", b""), O(None, b"", b""), True)
        self.assertEqual((status, detail), ("mismatch", "build: timeout"))

    def test_negative_programs_name_their_expected_failure(self):
        names = [n for n, _, _, _ in ne.NEGATIVE]
        self.assertEqual(len(names), len(set(names)))
        self.assertIn("call-depth", names)
        self.assertIn("loop-limit", names)
        for name, _, stdout, error in ne.NEGATIVE:
            self.assertIsInstance(stdout, bytes, name)
            self.assertTrue(error.startswith("error: "), name)


class RealProcessTests(unittest.TestCase):
    """The reading layer itself: real subprocesses, real bytes."""

    def test_crlf_and_lf_from_real_processes_differ(self):
        self.assertEqual(ne.compare(child(b"a\r\n"), child(b"a\n"), True)[0], "mismatch")

    def test_a_missing_final_newline_differs(self):
        self.assertEqual(ne.compare(child(b"a\n"), child(b"a"), True)[0], "mismatch")

    def test_a_return_value_line_differs_from_nothing(self):
        self.assertEqual(ne.compare(child(b"Return value: X\n"), child(b""), True)[0], "mismatch")

    def test_identical_real_output_matches(self):
        out = b"\xc3\xa7\r\nb\n"
        self.assertEqual(ne.compare(child(out), child(out), True)[0], "matched")

    def test_real_error_lines_are_read_from_stderr(self):
        a = child(b"a\n", b"error: Division by zero\n  --> x.ahs\n", 1)
        self.assertEqual(a.error_line, "error: Division by zero")
        b = child(b"a\n", b"error: Division by zero\r\n", 1)
        self.assertEqual(ne.compare(a, b, False)[0], "mismatch")


if __name__ == "__main__":
    unittest.main()
