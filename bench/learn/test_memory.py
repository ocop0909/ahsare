import json
import tempfile
import unittest
from pathlib import Path

from edit_protocol import Invalid
from guarded_edit import Guard
from memory import bank, learn, load, proposals, validate

SOURCE = "a" * 40


def correction(original, changed):
    return learn(
        ("if " + original + ":\n    pass\n").encode(),
        ("if " + changed + ":\n    pass\n").encode(),
    )[0]


class Memory(unittest.TestCase):
    def test_learn(self):
        r = correction("client", "client is not None")
        s = correction("müşteri", "müşteri is not None")
        self.assertEqual(r, s)
        entries = bank([(r, SOURCE), (s, "b" * 40), (r, SOURCE)])
        self.assertEqual(len(entries["entries"]), 1)
        self.assertNotIn("client", json.dumps(entries))
        self.assertEqual(len(entries["entries"][0]["sources"]), 2)
        g = Guard(b"if order:\n    pass\n", [1])
        [(_, _, data)] = list(proposals(g, [1], entries))
        self.assertEqual(data, b"if order is not None:\n    pass\n")

    def test_collision(self):
        a = correction("count", "count > 0")
        b = correction("client", "client is not None")
        g = Guard(b"if other:\n    pass\n", [1])
        self.assertEqual(
            list(proposals(g, [1], bank([(a, SOURCE), (b, "c" * 40)]))), []
        )

    def test_aliases(self):
        r = correction("a == a", "a is a")
        g = Guard(b"if x == y:\n    pass\n", [1])
        self.assertEqual(list(proposals(g, [1], bank([(r, SOURCE)]))), [])

    def test_reject(self):
        for x in ["f(secret)", "'private'", "None # note", "missing", "amount + 8000"]:
            with self.assertRaises(Invalid):
                correction("amount", x)
        with self.assertRaises(Invalid):
            validate([["$A"], ["$B"], [""]])

    def test_tamper(self):
        with tempfile.TemporaryDirectory() as d:
            f = Path(d) / "store.json"
            record = bank([(correction("x", "x is not None"), SOURCE)])
            f.write_text(json.dumps(record))
            self.assertEqual(load(f), record)
            f.write_text(f.read_text().replace("None", "True"))
            with self.assertRaises(Invalid):
                load(f)


if __name__ == "__main__":
    unittest.main()
