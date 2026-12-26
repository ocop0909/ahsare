import tempfile
import unittest
from pathlib import Path
from unittest.mock import patch

from assist import assist, compact, flips_boolean
from guarded_edit import Guard
from observe import simple
from preserve import compare, preserve
from recipes import recipes


class Rescue(unittest.TestCase):
    def test_reusable_repairs(self):
        before = b"""
def save(items, index, info):
    if items.get(index):
        items[index]=info
    if isinstance(info, Item):
        info=Item.convert()
    return cb(index, index if cond else info)

def decorate(f=None, *, scale=None):
    if f:
        return decorate()(f)
    return render(scale or ())
"""
        guard = Guard(before, range(1, 20))
        found = {
            name: data
            for name, _, data in recipes(guard, {i: i for i in guard.visible})
        }
        self.assertIn(b"if index in items:", found["exists"])
        self.assertIn(b"info=info.convert()", found["bound"])
        self.assertIn(b"return cb(index, info)", found["distinct"])
        self.assertIn(b"return decorate(scale=scale)(f)", found["keyword"])
        self.assertIn(b"return render(scale)", found["direct"])

    def test_skip_unrelated_slot(self):
        g = Guard(b"if store.get(i):\n    store[j]=1\n", [1, 2])
        self.assertEqual(list(recipes(g, {1: 0, 2: 1})), [])

    def test_compare(self):
        r = compare(
            {"a": 1, "b": 1, "c": 3, "d": 4},
            {"a": 1, "b": 2, "c": 3, "d": 4},
            {"a": 2, "b": 3, "c": 3},
        )
        self.assertEqual((r["stable"], r["shared"], r["changed"]), (3, 2, 1))
        with self.assertRaises(ValueError):
            simple(object())
        self.assertNotEqual(simple((1,)), simple([1]))

    def test_no_flip(self):
        g = Guard(b"def f(x):\n    return False\n", [2])
        self.assertTrue(
            flips_boolean(g, {"edits": [{"line": 2, "replacement": "return True"}]})
        )

    def test_restore(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            f = root / "f.py"
            f.write_bytes(b"new")
            with (
                patch("preserve.check", side_effect=RuntimeError),
                self.assertRaises(RuntimeError),
            ):
                preserve(root, {"test": "tests/test.py"}, "f.py", b"old", b"new")
            self.assertEqual(f.read_bytes(), b"new")

    def test_size(self):
        rows = compact(("x" * 175 + "\n").encode() * 20, dict.fromkeys(range(1, 21), 0))
        self.assertTrue(rows)
        self.assertLessEqual(len("".join(f"{i}|{s}\n" for i, s in rows.items())), 510)

    def test_other_file(self):
        with tempfile.TemporaryDirectory() as d:
            root = Path(d)
            (root / "wrong.py").write_text("def f(x):\n    return x\n")
            (root / "right.py").write_text("def g(x):\n    return isinstance(x, int)\n")
            (root / "test_x.py").write_text("def test_f():\n    assert not g(True)\n")
            trace = {"failed": ["test_x.py::test_f"], "error": "AssertionError"}

            def assess(path, data, kind, answer, arm):
                arm["trials"].append({})
                return b"not isinstance(x, bool)" in data

            rows = [
                (10, ("wrong.py", 2, "    return x")),
                (9, ("right.py", 2, "    return isinstance(x, int)")),
            ]
            with patch("assist.locate", return_value=rows):
                r = assist(root, "test_x.py", trace, assess)
            self.assertEqual(r["top"][0], "wrong.py")
            self.assertEqual(r["lean"]["path"], "right.py")


if __name__ == "__main__":
    unittest.main()
