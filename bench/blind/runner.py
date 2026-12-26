"""Host glue. Run all upstream and modified code in fresh, offline containers."""

import hashlib
import json
import os
import re
import subprocess
import tempfile
import uuid
from pathlib import Path

HERE = Path(__file__).parent.resolve()
CASES = json.loads((HERE / "cases.json").read_text())
REPO = Path(os.environ["RUNNER_TEMP"]) / "nx.git"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def git(*args):
    return subprocess.check_output(["git", "--git-dir", REPO, *args])


def checkout(case, root):
    base, fix, test = (case[k] for k in ["base", "fix", "test"])
    assert git("rev-parse", fix + "^").decode().strip() == base
    assert re.fullmatch("networkx/([a-zA-Z0-9_]+/)*tests/test_[a-zA-Z0-9_]+.py", test)
    tree = git("archive", base)
    subprocess.run(["tar", "-x", "-C", root], input=tree, check=True)
    assert not any(p.is_symlink() for p in (root / "networkx").rglob("*.py"))
    (root / test).write_bytes(git("show", fix + ":" + test))


def check(root, mode, *nodes):
    key = "nx-" + uuid.uuid4().hex
    cmd = [
        "docker",
        "run",
        "--rm",
        "--name",
        key,
        "--network=none",
        "--read-only",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--user=65534:65534",
        "--pids-limit=64",
        "--memory=3g",
        "--cpus=2",
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,size=256m",
        "-v",
        str(root) + ":/src:ro",
        "blind-nx",
        mode,
        *nodes,
    ]
    try:
        p = subprocess.run(
            cmd,
            capture_output=True,
            timeout=420 if mode == "suite" else 60,
            check=False,
        )
        if p.returncode:
            raise RuntimeError("container", p.returncode, p.stderr[-230:])
        return json.loads(p.stdout)
    except subprocess.TimeoutExpired:
        subprocess.run(["docker", "rm", "-f", key], capture_output=True, check=False)
        return {"code": 124, "counts": {}, "failed": []}


def passed(state):
    return (
        state["code"] == 0
        and state["counts"].get("passed", 0) > 0
        and not state["failed"]
    )


def grade(case, root):
    changed = (
        git("diff", "--name-only", case["base"], case["fix"], "--", "networkx")
        .decode()
        .splitlines()
    )
    (path,) = [
        p
        for p in changed
        if p.endswith(".py") and "/tests/" not in p and "test" not in p
    ]
    return path, git("show", case["fix"] + ":" + path)


def control(case, root):
    checkout(case, root)
    result = {"id": case["fix"], "files": len(list((root / "networkx").rglob("*.py")))}
    old = check(root, "trace", case["test"])
    result["lines"] = len(old.pop("hits", []))
    result["before"] = old
    path, gold = grade(case, root)
    (root / path).write_bytes(gold)
    result["after"] = check(root, "smoke", case["test"])
    result["suite"] = check(root, "suite", "networkx")
    result["valid"] = bool(
        old["code"] == 1
        and old["counts"].get("failed")
        and result["lines"]
        and passed(result["after"])
        and passed(result["suite"])
    )
    return result


def run(action):
    with open("result.jsonl", "x") as out:
        for i, case in enumerate(CASES):
            if i % 5 != int(os.environ["SHARD"]):
                continue
            if case["test"].endswith("/conftest.py"):
                row = {"id": case["fix"], "excluded": "fixture only"}
            else:
                with tempfile.TemporaryDirectory() as d:
                    os.chmod(d, 0o755)
                    row = action(case, Path(d))
            print(case["fix"][:8], row.get("valid"), flush=True)
            print(json.dumps(row), file=out, flush=True)


if __name__ == "__main__":
    run(control)
