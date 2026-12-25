"""Measure rule inference with a GitHub-built CLI. Requires tiktoken.

python3 bench/edit/infer.py /path/to/ahsare
"""
import itertools
import json
import os
from pathlib import Path
import shlex
import subprocess
import sys
import tempfile

import tiktoken


DRAFT = """# @id SHIP
fn ship(premium: Bool, total: Int) -> Bool:
    return ?
"""
EXAMPLES = [(True, 299, False), (True, 300, True), (False, 300, False)]
BOOL = {True: "true", False: "false"}


def measure(binary):
    rows = {}
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "shop"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"))
        path = root / "shop.ahs"
        path.write_bytes(DRAFT.encode())

        def query(label, *opts, error=None):
            args = ["choices", "@id:SHIP", "--infer", *opts]
            out = subprocess.run([binary, *args], cwd=root, env=env, text=True,
                                 timeout=30, capture_output=True)
            if error:
                assert out.returncode and error in out.stderr and not out.stdout, out
                reply = out.stderr
            else:
                assert not out.returncode and not out.stderr, out
                reply = out.stdout
            assert path.read_bytes() == DRAFT.encode()
            rows[label] = (shlex.join(["ahsare", *args]), reply)
            return reply.strip()

        args = []
        table = "premium,total"
        for flag, amount, expected in EXAMPLES:
            args.extend(["--case", f"premium={BOOL[flag]},total={amount}=>{BOOL[expected]}"])
            table += f";{BOOL[flag]},{amount}=>{BOOL[expected]}"
        rule = query("named", *args)
        assert rule == "premium and total >= 300"
        assert query("table", "--table", table) == rule
        schema = query("schema", "--table", table, "--schema")
        assert json.loads(schema) == {"type": "string", "enum": [rule]}
        unsure = table.replace("true,300=>true", "true,301=>true")
        assert query("ask", "--table", unsure) == "ask premium=true,total=300"
        query("ambiguous", "--table", unsure, "--schema", error="E_AMBIGUOUS")
        query("conflict", "--table", table + ";true,300=>false", error="E_CASE")
        query("no_rule", "--table", table + ";true,301=>false", error="E_NO_RULE")
    return rows


def matrix(binary):
    """Compare generated expressions to a separate, fixed test oracle."""
    def solve(draft, table, expected):
        p = subprocess.run([binary, "choices", "-", "--infer", "--table", table],
                           text=True, input=draft, capture_output=True, timeout=30)
        assert not p.returncode and not p.stderr and p.stdout.strip() == expected, (p, expected)

    count = 0
    for k, rising in itertools.product([-(2**63) + 1, -3, 0, 300, 2**63 - 1], [False, True]):
        op = ">=" if rising else "<"
        body = f"total {op} {k}"
        table = f"total;{k-1}=>{BOOL[not rising]};{k}=>{BOOL[rising]}"
        solve("fn check_total(total: Int) -> Bool:\n    return ?\n", table, body)
        count += 1
        for invert, forced in itertools.product([False, True], repeat=2):
            left = "not premium" if invert else "premium"
            join = "or" if forced else "and"
            table = "premium,total"
            for flag, amount in itertools.product([False, True], [k - 1, k]):
                gate = flag != invert
                test = amount >= k if rising else amount < k
                answer = (gate or test) if forced else (gate and test)
                table += f";{BOOL[flag]},{amount}=>{BOOL[answer]}"
            solve(DRAFT, table, f"{left} {join} {body}")
            count += 1
    print("threshold fixtures", count)


def boundaries(binary):
    def query(source, table, error=None):
        out = subprocess.run([binary, "choices", "-", "--infer", "--table", table],
                             input=source, text=True, capture_output=True, timeout=30)
        if error:
            assert out.returncode and error in out.stderr and not out.stdout, out
        else:
            assert not out.returncode and not out.stderr, out
        return out.stdout.strip()

    source = "fn allow(a: Bool, b: Bool) -> Bool:\n    return ?\n"
    flags = list(itertools.product([False, True], repeat=2))
    for answers in itertools.product([False, True], repeat=4):
        table = "a,b" + "".join(f";{BOOL[a]},{BOOL[b]}=>{BOOL[y]}"
                                for (a, b), y in zip(flags, answers))
        if len(set(answers)) == 1:
            query(source, table, "E_CASE")
        elif answers[0] == answers[3] and answers[1] == answers[2]:
            query(source, table, "E_NO_RULE")  # XOR and equivalence
        else:
            expr = query(source, table)
            for (a, b), expected in zip(flags, answers):
                terms = {"a": a, "not a": not a, "b": b, "not b": not b}
                if " and " in expr:
                    result = all(terms[t] for t in expr.split(" and "))
                elif " or " in expr:
                    result = any(terms[t] for t in expr.split(" or "))
                else:
                    result = terms[expr]
                assert result == expected, (expr, a, b, expected)
    print("two-flag truth tables", 16)

    source = "fn allowed(n: Int) -> Bool:\n    return ?\n"
    count = 0
    for lo, hi in itertools.combinations(range(-5, 6), 2):
        for rising in [False, True]:
            table = f"n;{lo}=>{BOOL[not rising]};{hi}=>{BOOL[rising]}"
            result = query(source, table)
            if hi == lo + 1:
                assert result == f"n {'>=' if rising else '<'} {hi}", result
            else:
                assert result == f"ask n={(lo + 1 + hi) // 2}", result
            count += 1
    print("two-point interval checks", count)


if __name__ == "__main__":
    cli = Path(sys.argv[1]).resolve()
    answers = measure(cli)
    for name, (_, reply) in answers.items():
        print(name, reply.strip())
    for tokenizer in ("cl100k_base", "o200k_base"):
        enc = tiktoken.get_encoding(tokenizer)
        print(tokenizer, "request reply")
        for name, pair in answers.items():
            print(name, *(len(enc.encode_ordinary(text)) for text in pair))
    matrix(cli)
    boundaries(cli)
