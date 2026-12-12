#!/usr/bin/env python3
"""Unit tests for scripts/token_bench.py (no tokenizer download or toolchain needed)."""

import math
import sys
import tempfile
import unittest
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))

import token_bench as tb  # noqa: E402

PY_ONLY = (tb.LANG_BY_KEY["python"],)
PY_AND_C = (tb.LANG_BY_KEY["python"], tb.LANG_BY_KEY["c"])


def make_task(root: Path, name: str, files: dict) -> Path:
    task_dir = root / name
    task_dir.mkdir(parents=True)
    for filename, content in files.items():
        (task_dir / filename).write_text(content, encoding="utf-8")
    return task_dir


class NormalizeOutputTests(unittest.TestCase):
    def test_line_endings_and_trailing_space_are_ignored(self):
        self.assertEqual(tb.normalize_output("a  \r\nb\r\n\n"), "a\nb\n")
        self.assertEqual(tb.normalize_output("a\nb"), "a\nb\n")

    def test_inner_differences_are_kept(self):
        self.assertNotEqual(tb.normalize_output("a b\n"), tb.normalize_output("a  b\n"))
        self.assertNotEqual(tb.normalize_output("a\n\nb\n"), tb.normalize_output("a\nb\n"))


class CommentDetectionTests(unittest.TestCase):
    def test_full_line_comments_are_found_per_language(self):
        self.assertEqual(tb.comment_lines(tb.LANG_BY_KEY["python"], "x = 1\n  # note\n"), [2])
        self.assertEqual(tb.comment_lines(tb.LANG_BY_KEY["ahsare"], "# note\nlet x = 1\n"), [1])
        self.assertEqual(tb.comment_lines(tb.LANG_BY_KEY["javascript"], "let a;\n// x\n/* y */\n"), [2, 3])
        self.assertEqual(tb.comment_lines(tb.LANG_BY_KEY["rust"], "fn main() {}\n    // x\n"), [2])

    def test_c_preprocessor_lines_are_not_comments(self):
        source = "#include <stdio.h>\n// x\nint main(void) { return 0; }\n"
        self.assertEqual(tb.comment_lines(tb.LANG_BY_KEY["c"], source), [2])

    def test_hash_inside_code_is_not_a_comment(self):
        self.assertEqual(tb.comment_lines(tb.LANG_BY_KEY["python"], 'print("#1")\n'), [])


class DiscoverTasksTests(unittest.TestCase):
    def setUp(self):
        self.tmp = tempfile.TemporaryDirectory()
        self.root = Path(self.tmp.name)

    def tearDown(self):
        self.tmp.cleanup()

    def test_valid_task_with_source_and_missing_reason(self):
        make_task(
            self.root,
            "01-a",
            {"task.md": "Print 1.\n", "expected.txt": "1\n", "main.py": "print(1)\n", "c.missing": "No.\n"},
        )
        [task] = tb.discover_tasks(self.root, PY_AND_C)
        self.assertEqual(task.name, "01-a")
        self.assertEqual(task.spec, "Print 1.")
        self.assertEqual(set(task.sources), {"python"})
        self.assertEqual(task.missing, {"c": "No."})

    def test_tasks_are_sorted_by_name(self):
        for name in ("02-b", "01-a"):
            make_task(self.root, name, {"task.md": "x\n", "expected.txt": "1\n", "main.py": "print(1)\n"})
        self.assertEqual([t.name for t in tb.discover_tasks(self.root, PY_ONLY)], ["01-a", "02-b"])

    def assert_invalid(self, files, message):
        make_task(self.root, "01-a", files)
        with self.assertRaises(tb.BenchError) as ctx:
            tb.discover_tasks(self.root, PY_ONLY)
        self.assertIn(message, str(ctx.exception))

    def test_solution_and_missing_reason_together_are_rejected(self):
        self.assert_invalid(
            {"task.md": "x\n", "expected.txt": "1\n", "main.py": "print(1)\n", "python.missing": "r\n"},
            "both",
        )

    def test_language_without_solution_or_reason_is_rejected(self):
        self.assert_invalid({"task.md": "x\n", "expected.txt": "1\n"}, "no main.py")

    def test_empty_missing_reason_is_rejected(self):
        self.assert_invalid({"task.md": "x\n", "expected.txt": "1\n", "python.missing": " \n"}, "empty")

    def test_missing_expected_output_is_rejected(self):
        self.assert_invalid({"task.md": "x\n", "main.py": "print(1)\n"}, "expected.txt")

    def test_empty_spec_is_rejected(self):
        self.assert_invalid({"task.md": "\n", "expected.txt": "1\n", "main.py": "print(1)\n"}, "task.md is empty")

    def test_comments_are_rejected(self):
        self.assert_invalid(
            {"task.md": "x\n", "expected.txt": "1\n", "main.py": "# hint\nprint(1)\n"}, "comments"
        )

    def test_stray_files_are_rejected(self):
        self.assert_invalid(
            {"task.md": "x\n", "expected.txt": "1\n", "main.py": "print(1)\n", "notes.txt": "x\n"},
            "unexpected files",
        )

    def test_empty_directory_is_rejected(self):
        with self.assertRaises(tb.BenchError):
            tb.discover_tasks(self.root, PY_ONLY)


class VerifyOutputsTests(unittest.TestCase):
    def test_matching_and_mismatching_python_solutions(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_task(root, "01-ok", {"task.md": "x\n", "expected.txt": "hi\n", "main.py": "print('hi')\n"})
            tools = tb.Toolchain(ahsare="unused")
            tasks = tb.discover_tasks(root, PY_ONLY)
            tb.verify_outputs(tasks, tools)

            make_task(root, "02-bad", {"task.md": "x\n", "expected.txt": "hi\n", "main.py": "print('ho')\n"})
            make_task(root, "03-crash", {"task.md": "x\n", "expected.txt": "hi\n", "main.py": "raise SystemExit(3)\n"})
            tasks = tb.discover_tasks(root, PY_ONLY)
            with self.assertRaises(tb.BenchError) as ctx:
                tb.verify_outputs(tasks, tools)
            message = str(ctx.exception)
            self.assertIn("02-bad/main.py: wrong output", message)
            self.assertIn("+ho", message)
            self.assertIn("03-crash/main.py: exit code 3", message)
            self.assertNotIn("01-ok", message)

    def test_missing_tool_is_reported(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_task(root, "01-a", {"task.md": "x\n", "expected.txt": "1\n", "main.py": "print(1)\n"})
            tools = tb.Toolchain(ahsare="unused", python=str(root / "no-such-python"))
            with self.assertRaises(tb.BenchError) as ctx:
                tb.verify_outputs(tb.discover_tasks(root, PY_ONLY), tools)
            self.assertIn("tool not found", str(ctx.exception))


class SummaryTests(unittest.TestCase):
    def build(self):
        langs = (tb.LANG_BY_KEY["ahsare"], tb.LANG_BY_KEY["python"], tb.LANG_BY_KEY["c"])
        tasks = [
            tb.Task("01-a", Path("."), "a", "1\n", {"ahsare": Path("a"), "python": Path("p"), "c": Path("c")}),
            tb.Task("02-b", Path("."), "b", "1\n", {"ahsare": Path("a"), "python": Path("p"), "c": Path("c")}),
            tb.Task("03-c", Path("."), "c", "1\n", {"python": Path("p"), "c": Path("c")}, {"ahsare": "no"}),
        ]

        def st(n):
            return tb.SourceStats(tokens={"e1": n, "e2": n + 1}, chars=n * 3, lines=n // 10 + 1)

        stats = {
            "01-a": {"ahsare": st(10), "python": st(20), "c": st(40)},
            "02-b": {"ahsare": st(30), "python": st(15), "c": st(60)},
            "03-c": {"python": st(5), "c": st(50)},
        }
        return langs, tasks, stats

    def test_totals_use_only_tasks_every_language_solves(self):
        langs, tasks, stats = self.build()
        summary = tb.summarize(tasks, stats, langs, ("e1", "e2"))
        self.assertEqual(summary["common"], ["01-a", "02-b"])
        self.assertEqual(summary["coverage"], {"ahsare": 2, "python": 3, "c": 3})
        self.assertEqual(summary["totals"]["python"]["tokens"], {"e1": 35, "e2": 37})
        self.assertEqual(summary["totals"]["ahsare"]["chars"], 120)

    def test_pairwise_ratios_and_shorter_counts(self):
        langs, tasks, stats = self.build()
        summary = tb.summarize(tasks, stats, langs, ("e1", "e2"))
        vs_python = summary["pairwise"]["python"]
        self.assertEqual(vs_python["tasks"], 2)
        self.assertEqual(vs_python["ahsare"]["e1"], 40)
        self.assertEqual(vs_python["other"]["e1"], 35)
        self.assertAlmostEqual(vs_python["geomean_ratio"]["e1"], math.sqrt(0.5 * 2.0))
        self.assertEqual(vs_python["shorter"]["e1"], 1)
        self.assertEqual(summary["pairwise"]["c"]["shorter"]["e1"], 2)
        self.assertNotIn("ahsare", summary["pairwise"])

    def test_report_is_deterministic_and_lists_gaps(self):
        langs, tasks, stats = self.build()
        summary = tb.summarize(tasks, stats, langs, ("e1", "e2"))
        first = tb.render_report(tasks, stats, summary, langs, ("e1", "e2"))
        second = tb.render_report(tasks, stats, summary, langs, ("e1", "e2"))
        self.assertEqual(first, second)
        self.assertIn("| Ahsare | 2 / 3 |", first)
        self.assertIn("| Ahsare | 40 | 1.14x |", first)
        self.assertIn("| 03-c | - | **5** | 50 |", first)
        self.assertIn("- **03-c** - Ahsare: no", first)
        self.assertTrue(first.endswith("\n"))

    def test_geometric_mean_rejects_bad_input(self):
        self.assertAlmostEqual(tb.geometric_mean([2.0, 8.0]), 4.0)
        with self.assertRaises(ValueError):
            tb.geometric_mean([])
        with self.assertRaises(ValueError):
            tb.geometric_mean([1.0, 0.0])


class MeasureTests(unittest.TestCase):
    def test_counts_tokens_chars_and_non_blank_lines(self):
        with tempfile.TemporaryDirectory() as tmp:
            root = Path(tmp)
            make_task(root, "01-a", {"task.md": "x\n", "expected.txt": "1\n", "main.py": "a = 1\n\nprint(a)\n"})
            tasks = tb.discover_tasks(root, PY_ONLY)
            stats = tb.measure(tasks, {"words": lambda text: len(text.split())})
            entry = stats["01-a"]["python"]
            self.assertEqual(entry.tokens, {"words": 4})
            self.assertEqual(entry.chars, len("a = 1\n\nprint(a)\n"))
            self.assertEqual(entry.lines, 2)


if __name__ == "__main__":
    unittest.main(verbosity=2)


class SpacedNumbersTests(unittest.TestCase):
    def test_restores_the_space_before_numbers_in_code_only(self):
        self.assertEqual(tb.spaced_numbers("[5,2,-9]"), "[5, 2, -9]")
        self.assertEqual(tb.spaced_numbers('"a,1" + x'), '"a,1" + x')
        self.assertEqual(tb.spaced_numbers("'a,1'"), "'a,1'")
        self.assertEqual(tb.spaced_numbers("f(1,2) # x,3\n"), "f(1, 2) # x,3\n")
        self.assertEqual(tb.spaced_numbers('"{f(1,2)} ,3"'), '"{f(1, 2)} ,3"')
        self.assertEqual(tb.spaced_numbers("f(a,b)"), "f(a,b)")
        self.assertEqual(tb.spaced_numbers('"x\\",1"'), '"x\\",1"')
