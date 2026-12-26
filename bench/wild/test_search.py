import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from guarded_edit import Guard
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

    def test_budget(self):
        code = b"x = 1\n" * 200
        self.assertLess(
            len(view(code, range(1, 201, 4), True)),
            len(view(code, range(1, 201, 4), False)),
        )


if __name__ == "__main__":
    unittest.main()
