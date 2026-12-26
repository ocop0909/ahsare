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
TRANSFER = os.environ.get("BLIND_TRANSFER") == "1"
EXTENDED = TRANSFER or os.environ.get("BLIND_EXTRA") == "1"


def manifest():
    name = "transfer.json" if TRANSFER else "extra.json" if EXTENDED else "cases.json"
    return json.loads((HERE / name).read_text())


REPO = Path(os.environ["RUNNER_TEMP"]) / "nx.git"


def digest(data):
    return hashlib.sha256(data).hexdigest()


def git(case, *args):
    repo = REPO.with_name(case["repo"] + ".git") if EXTENDED else REPO
    return subprocess.check_output(["git", "--git-dir", repo, *args])


def checkout(case, root):
    base, fix, test = (case[k] for k in ["base", "fix", "test"])
    assert git(case, "rev-parse", fix + "^").decode().strip() == base
    assert re.fullmatch(r"(?:networkx/(?:\w+/)*)?tests/test_\w+\.py", test)
    tree = git(case, "archive", base)
    subprocess.run(["tar", "-x", "-C", root], input=tree, check=True)
    assert not any(p.is_symlink() for p in root.rglob("*.py"))
    assert (root / test).resolve().is_relative_to(root)
    (root / test).write_bytes(git(case, "show", fix + ":" + test))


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
        if p.returncode == 1 and mode == "smoke":
            # A proposed edit can break imports before pytest starts.
            return {"code": 1, "counts": {"startup": 1}, "failed": []}
        if p.returncode == 137:
            return {"code": 137, "counts": {}, "failed": []}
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
        git(case, "diff", "--name-only", case["base"], case["fix"], "--", "*.py")
        .decode()
        .splitlines()
    )
    (path,) = [
        p
        for p in changed
        if p.startswith(("networkx/", "src/", "packaging/", "more_itertools/"))
        and p.endswith(".py")
        and "test" not in p
    ]
    return path, git(case, "show", case["fix"] + ":" + path)


def control(case, root):
    checkout(case, root)
    result = {"id": case["fix"], "files": len(list(root.rglob("*.py")))}
    old = check(root, "trace", case["test"])
    result["lines"] = len(old.pop("hits", []))
    result["before"] = old
    path, gold = grade(case, root)
    (root / path).write_bytes(gold)
    result["after"] = check(root, "smoke", case["test"])
    result["suite"] = check(root, "suite", "tests" if EXTENDED else "networkx")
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
        for i, case in enumerate(manifest()):
            if os.environ.get("ONLY_CASE") and case["fix"] != os.environ["ONLY_CASE"]:
                continue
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
