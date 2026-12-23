"""Everyday idioms of Python, one at a time, run by CPython and by Ahsare.

    python3 bench/idioms/run.py <ahsare> [-q]

`snips.txt` holds short pieces, most with several idioms in one `print`. Each argument of
such a `print` becomes a program of its own, with the lines before it. `-q` prints the count
alone.
"""
import ast
import os
import subprocess
import sys
import tempfile
from concurrent.futures import ThreadPoolExecutor

# What Ahsare lacks must show as an error here, not be run by Python for it.
os.environ["AHSARE_PYTHON"] = "0"

HERE = os.path.dirname(os.path.abspath(__file__))
exe = os.path.abspath(sys.argv[1])
text = open(os.path.join(HERE, "snips.txt")).read()

programs, seen, before = [], set(), []
for snip in (s.strip("\n") for s in text.split("\n###\n")):
    tree = ast.parse(snip)
    imports = [ast.unparse(n) for n in tree.body if isinstance(n, (ast.Import, ast.ImportFrom))]
    lines = []
    for node in tree.body:
        one = (
            isinstance(node, ast.Expr)
            and isinstance(node.value, ast.Call)
            and getattr(node.value.func, "id", "") == "print"
            and len(node.value.args) > 1
            and not node.value.keywords
            and not any(isinstance(a, ast.Starred) for a in node.value.args)
        )
        code = ast.get_source_segment(snip, node)
        if one:
            for a in node.value.args:
                programs.append("\n".join(lines + [f"print({ast.get_source_segment(snip, a)})"]))
        elif isinstance(node, ast.Expr) and "print" in code:
            programs.append("\n".join(lines + [code]))
        else:
            if isinstance(node, (ast.FunctionDef, ast.ClassDef, ast.AsyncFunctionDef)) and node.decorator_list:
                first = min(d.lineno for d in node.decorator_list)
                code = "\n".join(snip.split("\n")[first - 1 : node.end_lineno])
            lines.append(code)
            if "print" in code and not isinstance(node, (ast.FunctionDef, ast.ClassDef)):
                programs.append("\n".join(lines))
programs = [p for p in programs if not (p in seen or seen.add(p))]


def run(program):
    with tempfile.TemporaryDirectory() as d:
        open(d + "/s.py", "w").write(program + "\n")
        open(d + "/data.txt", "w").write("a:1:x\nb:2:y\n\nc:3:z\n")
        env = dict(os.environ, AHSARE_UNDO="0")
        out = []
        for c in ([sys.executable], [exe]):
            try:
                out.append(subprocess.run(c + ["s.py"], cwd=d, capture_output=True, text=True, timeout=10, input="q w\n5\n", env=env))
            except subprocess.TimeoutExpired:
                out.append(subprocess.CompletedProcess(c, 1, "", "does not end"))
        return out


same = stop = other = left = 0
with ThreadPoolExecutor(3) as pool:
    for program, (p, a) in zip(programs, pool.map(run, programs)):
        if p.returncode:
            left += 1  # needs a line of another piece
            continue
        if a.returncode:
            stop += 1
            why = a.stderr.split("\n")[0]
        elif a.stdout != p.stdout:
            other += 1
            why = f"{a.stdout[:90]!r}, Python {p.stdout[:90]!r}"
        else:
            same += 1
            continue
        if "-q" not in sys.argv:
            print(("stops " if a.returncode else "OTHER "), program.split("\n")[-1][:90].ljust(60), "|", why[:200])
print(f"{same + stop + other} idioms: {same} the same, {stop} stop with an error, {other} print something else")
