import json
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from guarded_edit import Guard
from improved import editable, locate
from recovery import proposals
from search import solve, view


class Search(unittest.TestCase):
    def test_select_and_repair(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for path in ["a.py", "z.py"]:
                (root / path).write_text("def f(x):\n    return x < 5\n")
            (root / "test_f.py").write_text("def test_f():\n    assert f(5)\n")

            def assess(path, data, kind, answer, result):
                result["trials"].append(kind)
                if b"<=" in data:
                    result["selected"] = True
                return result.get("selected")

            trace = {
                "hits": [["a.py", 2, 1, 10, 1], ["z.py", 2, 1, 0, 2]],
                "stack": [],
                "error": "",
                "failed": ["test_f.py::test_f"],
            }
            with patch("search.infer", return_value=('{"edits":[]}', {})) as mock:
                r = solve(root, "test_f.py", trace, assess)
            self.assertEqual(mock.call_count, 1)
            self.assertEqual(r["top"], ["z.py", "a.py"])
            self.assertTrue(r["lean"]["selected"])
            self.assertIn("rejected", r["wide"])

    def test_recovery(self):
        g = Guard(
            b"def f(x):\n    try:\n        if x:\n            return int(x)\n    except TypeError:\n        return 0\n",
            range(1, 7),
        )
        items = {k: d for k, _, d in proposals(g, {3: 0, 4: 1}, "OverflowError: input")}
        self.assertIn(b"if x is not None:", items["present"])
        self.assertIn(b"except (TypeError, OverflowError):", items["catch"])

    def test_test_helpers_are_never_targets(self):
        for path in (
            "src/test_helpers.py",
            "a/testing/data.py",
            "x/foo_test.py",
            "tests/y.py",
            "src/conftest.py",
            "../outside.py",
        ):
            self.assertFalse(editable(path))
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            for name in ("test_helpers.py", "core.py", "other.py"):
                (root / name).write_text("def f():\n    return 0\n")
            trace = {
                "hits": [
                    ["test_helpers.py", 2, 4, 0, 9],
                    ["core.py", 2, 1, 1, 1],
                    ["other.py", 2, 1, 0, 2],
                ],
                "stack": [["test_helpers.py", 2]],
            }
            hits = locate(root, "tests/test_core.py", trace, "f()")
            self.assertEqual([r[0] for _, r in hits], ["core.py", "other.py"])
            self.assertEqual(
                locate(
                    root, "tests/test_core.py", {"hits": [], "stack": []}, "return f()"
                )[0][1][0],
                "core.py",
            )

    def test_command_with_saved_evidence(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "test_calc.py").write_text(
                "def test_calc():\n    assert add(2, 1) == 3\n"
            )
            path = root / "calc.py"
            origin = "def add(x,y):\n    return x-y\n"
            path.write_text(origin)
            trace = root / "trace.json"
            trace.write_text(
                json.dumps(
                    {
                        "code": 1,
                        "counts": {"failed": 1},
                        "failed": ["test_calc.py::test_calc"],
                        "hits": [["calc.py", 2, 1, 0, 1]],
                        "stack": [],
                    }
                )
            )
            script = Path(__file__).resolve().parents[2] / "scripts/locate_fault.py"
            out = subprocess.check_output(
                [sys.executable, script, root, "test_calc.py", "--trace", trace],
                cwd=root,
            )
            self.assertEqual(json.loads(out)["file"], "calc.py")
            self.assertEqual(path.read_text(), origin)

    def test_budget(self):
        code = b"x = 1\n" * 200
        self.assertLess(
            len(view(code, range(1, 201, 4), True)),
            len(view(code, range(1, 201, 4), False)),
        )


if __name__ == "__main__":
    unittest.main()
