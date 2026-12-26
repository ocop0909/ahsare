"""Recover the actual selected candidates by hash, then compare on additional inputs."""

import json
import os
import subprocess
import tempfile
from pathlib import Path

from runner import HERE, checkout, digest, grade


def measure(root, repo):
    cmd = [
        "docker",
        "run",
        "--rm",
        "--network=none",
        "--read-only",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--user=65534:65534",
        "--pids-limit=64",
        "--memory=2g",
        "--cpus=2",
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,size=64m",
        "-v",
        str(root) + ":/src:ro",
        "-v",
        str(HERE / "witness.py") + ":/witness.py:ro",
        "--entrypoint",
        "python",
        "blind-nx",
        "-B",
        "/witness.py",
        repo,
    ]
    return json.loads(subprocess.check_output(cmd, timeout=140))


def compare(case, source, operator, root):
    checkout(case, root)
    repo = case.get("repo", "networkx")
    path, expected = grade(case, root)
    file = root / path
    results = [
        json.loads(line)
        for line in (HERE / "results" / (source + ".jsonl")).read_text().splitlines()
    ]
    result = next(t for t in results if t["id"] == case["fix"])
    selected = result["rules"] if source == "trial" else result
    key = selected["attempts"][-1]["candidate"]
    assert digest(expected) == result["reference"]
    if source == "fresh":
        assert selected["rightFile"] and key == selected["choice"]["candidate"]
        repo = {"pylock.py": "pylock", "utils.py": "wheel"}[file.name]
    else:
        assert selected["file"]
    lines = file.read_text().splitlines(keepends=True)
    matches = []
    for i, line in enumerate(lines):
        if operator[0] not in line:
            continue
        attempt = lines.copy()
        attempt[i] = line.replace(*operator)
        candidate = "".join(attempt).encode()
        if digest(candidate) == key:
            matches.append(candidate)
    (candidate,) = matches
    out = {
        "id": case["fix"],
        "source": source,
        "hash": key,
        "reference": digest(expected),
    }
    for arm, contents in [
        ("before", file.read_bytes()),
        ("candidate", candidate),
        ("upstream", expected),
    ]:
        file.write_bytes(contents)
        out[arm] = measure(root, repo)
    return out


if __name__ == "__main__":
    cases = json.loads((HERE / "cases.json").read_text()) + json.loads(
        (HERE / "extra.json").read_text()
    )
    import runner

    targets = [
        ("0989e06", "trial", ("d - 1", "d + 1")),
        ("258202e", "context", (".match(", ".fullmatch(")),
        (
            "7de169f",
            "context",
            (
                "hasattr(iterable, '__reversed__')",
                "callable(getattr(iterable, '__reversed__', None))",
            ),
        ),
    ]
    if os.getenv("HOLDOUT"):
        cases = json.loads((HERE / "fresh.json").read_text())
        targets = [
            ("ae9d39c", "fresh", ("$", r"\Z")),
            ("0625596", "fresh", (".match(", ".fullmatch(")),
        ]
    for start, origin, edit in targets:
        case = next(c for c in cases if c["fix"].startswith(start))
        runner.EXTENDED = "repo" in case
        with tempfile.TemporaryDirectory() as d:
            os.chmod(d, 0o755)
            print(json.dumps(compare(case, origin, edit, Path(d))), flush=True)
