#!/usr/bin/env python3
"""Tests for scripts/bench_pytorch.py (no torch or tiktoken needed)."""

import re
import subprocess
import sys
import unittest
from pathlib import Path

SCRIPTS = Path(__file__).resolve().parent
sys.path.insert(0, str(SCRIPTS))

import bench_pytorch as bp  # noqa: E402


class OneProjectionComparisonTests(unittest.TestCase):
    def test_ahsare_side_has_exactly_one_projection(self):
        weights = re.findall(r"\bw\d+\s*:\s*t158", bp.AHSARE_ONE_PROJECTION)
        self.assertEqual(weights, ["w1:t158"])
        self.assertNotIn("w2", bp.AHSARE_ONE_PROJECTION)

    def test_triton_side_has_exactly_one_projection(self):
        self.assertIn("w1_ptr", bp.TRITON_ONE_PROJECTION_REF)
        self.assertNotIn("w2", bp.TRITON_ONE_PROJECTION_REF)
        self.assertEqual(bp.TRITON_ONE_PROJECTION_REF.count("tl.load(w1_ptr"), 1)

    def test_both_sides_do_rmsnorm_and_silu(self):
        self.assertIn("rms(x)", bp.AHSARE_ONE_PROJECTION)
        self.assertIn("silu", bp.AHSARE_ONE_PROJECTION)
        self.assertIn("rsqrt", bp.TRITON_ONE_PROJECTION_REF)
        self.assertIn("sigmoid", bp.TRITON_ONE_PROJECTION_REF)

    def test_description_states_scope(self):
        self.assertIn("one ternary projection", bp.COMPARISON_DESCRIPTION)
        self.assertIn("no second projection", bp.COMPARISON_DESCRIPTION)

    def test_cli_prints_what_is_compared(self):
        res = subprocess.run(
            [sys.executable, "-I", str(SCRIPTS / "bench_pytorch.py"), "--iters", "1"],
            capture_output=True,
            text=True,
            timeout=120,
        )
        self.assertEqual(res.returncode, 0, res.stderr)
        self.assertIn("Token comparison scope: RMSNorm -> one ternary projection", res.stdout)

    def test_help_works(self):
        res = subprocess.run(
            [sys.executable, "-I", str(SCRIPTS / "bench_pytorch.py"), "--help"],
            capture_output=True,
            text=True,
            timeout=60,
        )
        self.assertEqual(res.returncode, 0)
        self.assertIn("--iters", res.stdout)


if __name__ == "__main__":
    unittest.main()
