import hashlib
import json
import os
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

from edit_protocol import reply, request
from guarded_edit import Guard, Invalid

SOURCE = b"def inc(x):\n    return x - 1\n"


def answer(body, n=2):
    return json.dumps({"edits": [{"line": n, "replacement": body}]})


class GuardTests(unittest.TestCase):
    def setUp(self):
        self.guard = Guard(SOURCE, [2])

    def test_alignment(self):
        for spaces in ["", "  ", "        ", "\t"]:
            g = Guard(SOURCE, [2])
            self.assertEqual(
                g.apply(answer(spaces + "return x + 1")), SOURCE.replace(b"-", b"+")
            )

    def test_relative_crlf(self):
        g = Guard(SOURCE.replace(b"\n", b"\r\n"), [2])
        self.assertEqual(
            g.apply(answer("if x:\n    return x\nreturn 1")),
            b"def inc(x):\r\n    if x:\r\n        return x\r\n    return 1\r\n",
        )

    def test_outside(self):
        for n in [0, -1, True, 1, 3, "2", []]:
            with self.assertRaises(Invalid):
                self.guard.apply(answer("return 2", n))

    def test_syntax(self):
        for body in [
            "return )",
            "break",
            "if x:\nreturn 4",
            "    return x\nprint(12)",
            "\x00",
            "return x - 1 # same",
        ]:
            with self.assertRaises(Invalid):
                self.guard.apply(answer(body))

    def test_duplicate(self):
        self.guard.apply(answer("return x"))
        for raw in [
            answer("return x"),
            answer("   return x"),
            '{"edits":[],"edits":[]}',
            '{"edits":[{"line":2,"replacement":"a"},{"line":2,"replacement":"b"}]}',
        ]:
            with self.assertRaisesRegex(Invalid, "repeated|duplicate"):
                self.guard.apply(raw)

    def test_literal(self):
        with self.assertRaises(Invalid):
            Guard(b"x = '''a\nb'''\n", [2]).apply(answer("c'''"))

    def test_interpolated_literal(self):
        g = Guard(b'x = f"""first {1}\nsecond"""\n', [1, 2])
        self.assertFalse(any(g.eligible(n) for n in (1, 2)))

    def test_overlapping_fragment(self):
        g = Guard(b"x = 111\n", [1])
        with self.assertRaisesRegex(Invalid, "nonunique"):
            reply(g, '{"line":1,"find":"11","new":"22"}', True)

    def test_variants(self):
        g = Guard(b"def f(x):\n    return x < 12\n", [2])
        self.assertIn("    return x <= 12", [s for _, s, _ in g.variants()])

    def test_retry_uses_only_visible_unique_fragments(self):
        _, schema = request(self.guard, "report", "indent")
        self.assertEqual(schema["properties"]["line"]["enum"], [2])
        data = reply(self.guard, '{"line":2,"find":"-","new":"+"}', True)
        self.assertEqual(data, SOURCE.replace(b"-", b"+"))
        for raw in [
            '{"line":1,"find":"inc","new":"dec"}',
            '{"line":2,"find":"missing","new":"+"}',
            '{"line":2,"find":"-","new":"+"}',
        ]:
            with self.assertRaises(Invalid):
                reply(self.guard, raw, True)

    def test_request_retry_and_no_write(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "subject.py"
            p.write_bytes(SOURCE)
            command = [
                sys.executable,
                Path(__file__).with_name("guarded_edit.py").resolve(),
                "subject.py",
                "--lines",
                "2:2",
                "--retry",
                "failed",
            ]
            prompt = subprocess.check_output(
                [*command, "--request"], input=b"fix", cwd=d
            )
            obj = json.loads(prompt)
            self.assertEqual(obj["sha256"], hashlib.sha256(SOURCE).hexdigest())
            self.assertNotIn("def inc", obj["messages"][1]["content"])
            raw = b'{"line":2,"find":"-","new":"+"}'
            first = Path(d) / "first.json"
            first.write_text(answer("return x + 1"))
            repeated = subprocess.run(
                [*command, "--previous", first],
                input=raw,
                cwd=d,
                capture_output=True,
                check=False,
            )
            self.assertNotEqual(repeated.returncode, 0)
            self.assertIn(b"repeated", repeated.stderr)
            edit = subprocess.check_output(command, input=raw, cwd=d)
            self.assertIn(b"return x + 1", edit)
            self.assertEqual(p.read_bytes(), SOURCE)

    def test_local_cli_roundtrip(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "subject.py"
            p.write_bytes(SOURCE)
            command = [
                sys.executable,
                Path(__file__).with_name("guarded_edit.py").resolve(),
                "subject.py",
                "--lines",
                "2:2",
            ]
            rows = subprocess.check_output([*command, "--variants"], cwd=d).splitlines()
            self.assertTrue(0 < len(rows) <= 32)
            item = next(json.loads(row) for row in rows if b"x + 1" in row)
            payload = subprocess.check_output(
                [*command, "--sha256", item["sha256"]],
                input=json.dumps(item["answer"]).encode(),
                cwd=d,
            )
            self.assertEqual(p.read_bytes(), SOURCE)
            subprocess.run(
                [os.environ["AHSARE_CLI"], "edit"], input=payload, cwd=d, check=True
            )
            self.assertEqual(
                hashlib.sha256(p.read_bytes()).hexdigest(), item["candidate"]
            )

    def test_patterns(self):
        source = b"""def trans(data, options=None):
    return data

def run(value, options, codes, sep):
    a = trans(value)
    keys = set(codes)
    found = a in keys
    if a.isdecimal():
        a = int(a)
    if value.isdecimal():
        value = int(value)
    parts = value.lstrip(sep).split(sep)
"""
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "subject.py"
            p.write_bytes(source)
            command = [
                sys.executable,
                Path(__file__).with_name("guarded_edit.py").resolve(),
                "subject.py",
                "--patterns",
                "--lines",
            ]
            rows = subprocess.check_output([*command, "4:12"], cwd=d).splitlines()
            proposals = {
                json.loads(row)["rule"]: json.loads(row)["answer"] for row in rows
            }
            self.assertEqual(
                set(proposals), {"forward", "prefix", "membership", "signed"}
            )
            self.assertEqual(len(proposals["signed"]["edits"]), 2)
            self.assertIn(
                "options=options", proposals["forward"]["edits"][0]["replacement"]
            )
            self.assertFalse(subprocess.check_output([*command, "7:7"], cwd=d))
            self.assertEqual(p.read_bytes(), source)

    def test_cli(self):
        with tempfile.TemporaryDirectory() as d:
            p = Path(d) / "sum.py"
            p.write_bytes(SOURCE)
            command = [
                sys.executable,
                Path(__file__).with_name("guarded_edit.py").resolve(),
                "sum.py",
                "--sha256",
            ]
            for sha, body, ok in [
                ("0" * 64, "return 1", False),
                (hashlib.sha256(SOURCE).hexdigest(), "if (", False),
                (hashlib.sha256(SOURCE).hexdigest(), "return x + 1", True),
            ]:
                result = subprocess.run(
                    [*command, sha],
                    input=answer(body).encode(),
                    capture_output=True,
                    check=False,
                    cwd=d,
                )
                self.assertEqual(result.returncode == 0, ok, result.stderr)
                self.assertEqual(p.read_bytes(), SOURCE)
                if not ok:
                    self.assertFalse(result.stdout)
            subprocess.run(
                [os.environ["AHSARE_CLI"], "edit"],
                input=result.stdout,
                cwd=d,
                check=True,
            )
            self.assertEqual(p.read_bytes(), SOURCE.replace(b"-", b"+"))


if __name__ == "__main__":
    unittest.main()
