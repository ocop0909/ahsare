"""Find identifiers from report text in the source tree. No issue-specific file map."""

import ast
import hashlib
import json
import os
import re
import subprocess
from pathlib import Path

HERE = Path(__file__).resolve().parent
CLI = os.environ["AHSARE_CLI"]
PROGRAM = HERE.parents[1] / "examples/ai/issue_context.ahs"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def question(issue):
    record = json.loads((HERE / "issues.json").read_text())[str(issue)]
    raw = json.loads(Path(os.environ["RUNNER_TEMP"], "question.json").read_text())
    assert raw["number"] == issue
    text = (
        raw["title"]
        + "\n"
        + raw["body"].replace("\r\n", "\n").split(record["cut"])[0].strip()
    )
    assert digest(text.encode()) == record["sha256"]
    return text


def select(root, text):
    words = sorted(set(re.findall(r"[a-zA-Z_]\w*", text)))
    funcs = []
    expected = []
    plain = []
    paths = []
    for path in sorted((root / "src").rglob("*.py")):
        data = path.read_text()
        lines = data.splitlines()
        for f in ast.parse(data).body:
            if not isinstance(f, ast.FunctionDef):
                continue
            lo, hi = 0, 0
            if ast.get_docstring(f) is not None:
                lo, hi = f.body[0].lineno, f.body[0].end_lineno
            raw = lines[f.lineno - 1 : f.end_lineno]
            funcs.append([words, f.name, f.lineno, lo, hi, raw])
            if f.name in words:
                paths.append(path)
                numbered = list(enumerate(raw, f.lineno))
                plain.extend(numbered)
                expected.extend(
                    (i, s)
                    for i, s in numbered
                    if not lo <= i <= hi and s.strip() and not s.strip().startswith("#")
                )
    assert len(set(paths)) == 1, paths
    p = subprocess.run(
        [CLI, "run", "--interp", "--all-checks", "--no-return-value", PROGRAM],
        input="".join(json.dumps(f, ensure_ascii=False) + "\n" for f in funcs),
        text=True,
        capture_output=True,
        timeout=60,
        check=False,
    )
    if p.returncode:
        raise RuntimeError(p.stderr[:400], p.stdout[:280])
    result = [json.loads(line) for line in p.stdout.splitlines()]
    assert len(result) == len(funcs)
    compact = [(i, s) for group in result for i, s in group]
    assert compact == expected and compact
    return paths[0], {"plain": plain, "ahsare": compact}


def pack(root, path, data):
    def edit(args, value):
        return subprocess.run(
            [CLI, "edit", *args],
            cwd=root,
            input=value,
            capture_output=True,
            timeout=30,
            env={
                **os.environ,
                "AHSARE_UNDO": "0",
                "AHSARE_JIT": "0",
                "AHSARE_PYTHON": "0",
            },
            check=False,
        )

    before = path.read_bytes()
    p = edit(["--pack", str(path.relative_to(root))], data)
    assert path.read_bytes() == before
    if p.returncode or edit([], p.stdout).returncode or path.read_bytes() != data:
        raise ValueError("edit")
    return digest(p.stdout)
