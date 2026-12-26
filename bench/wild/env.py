"""Orchestration only. The solver receives no repository history or fixed code."""

import io
import json
import os
import subprocess
import tarfile
import tempfile
import uuid
from pathlib import Path

HERE = Path(__file__).parent.resolve()
ROOT = Path(os.environ["RUNNER_TEMP"])
CASES = json.loads((HERE / "cases.json").read_text())
NAMES = {"python-dotenv": "dotenv"}


def name(c):
    return c["repo"].split("/")[-1]


def repo(c):
    return ROOT / (name(c) + ".git")


def git(c, *args):
    return subprocess.check_output(["git", "--git-dir", repo(c), *args])


def fetch(c):
    if not repo(c).exists():
        git(c, "init", "-q", "--bare")
    git(
        c,
        "fetch",
        "-q",
        "--no-tags",
        "--depth=2",
        "https://github.com/" + c["repo"] + ".git",
        c["fix"],
    )
    assert git(c, "rev-parse", c["fix"] + "^").decode().strip() == c["base"]


def checkout(c, root):
    with tarfile.open(fileobj=io.BytesIO(git(c, "archive", c["base"]))) as tar:
        tar.extractall(root, filter="data")
    test = root / c["test"]
    assert test.resolve().is_relative_to(root) and not test.is_symlink()
    test.parent.mkdir(exist_ok=True, parents=True)
    test.write_bytes(git(c, "show", c["fix"] + ":" + c["test"]))
    if c["repo"] == "python-semver/python-semver":
        # Historical SemVer tests import examples via links into their docs.
        for link in (root / "tests").glob("*.py"):
            if link.is_symlink():
                example = link.resolve(strict=True)
                assert example.is_relative_to(root / "docs") and example.is_file()
                data = example.read_bytes()
                link.unlink()
                link.write_bytes(data)
    assert not any(p.is_symlink() for p in root.rglob("*.py"))


def grade(c):
    paths = (
        git(c, "diff", "--name-only", c["base"], c["fix"], "--", "*.py")
        .decode()
        .splitlines()
    )
    (target,) = [p for p in paths if p != c["test"]]
    return target, git(c, "show", c["fix"] + ":" + target)


def suite(c):
    if c.get("local"):
        return "tests"
    return {"pyflakes": "pyflakes/test", "toolz": "toolz/tests"}.get(name(c), "tests")


def passed(r):
    return r["code"] == 0 and r["counts"].get("passed", 0) > 0 and not r["failed"]


def check(root, c, mode, *nodes):
    key = "wild-" + uuid.uuid4().hex
    cmd = [
        "docker",
        "run",
        "--rm",
        "--name",
        key,
        "--network=none",
        *(["-e", "LEARN_FACTS=1"] if c.get("facts") and mode == "trace" else []),
        "--read-only",
        "--cap-drop=ALL",
        "--security-opt=no-new-privileges",
        "--pids-limit=64",
        "--memory=1700m",
        "--cpus=2",
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,size=256m",
        "-v",
        str(root) + ":/src:ro",
        *(
            ["--pull=never", "-e", "PYTEST_ADDOPTS=", "ahsare-rescue:1"]
            if c.get("local")
            else ["wild"]
        ),
        mode,
        name(c) if c.get("local") else NAMES.get(name(c), name(c)),
        *nodes,
    ]
    try:
        p = subprocess.run(
            cmd,
            check=False,
            capture_output=True,
            timeout={
                "suite": 150,
                "trace": 100,
                "focus": 55,
                "fast": 15,
                "witness": 30,
                "observe": 100,
                "edges": 60,
            }[mode],
        )
        if p.returncode in (125, 126, 127):
            raise RuntimeError("Docker failed", p.stderr[-300:])
        if not p.returncode:
            if os.environ.get("DEBUG_CONTROL") and p.stderr:
                print(p.stderr[-310:])
            return json.loads(p.stdout.splitlines()[-1])
        if os.environ.get("DEBUG_CONTROL"):
            print(c["fix"][:7], mode, p.stderr[-320:])
        code = 128 + p.returncode
    except subprocess.TimeoutExpired:
        subprocess.run(["docker", "rm", "-f", key], capture_output=True, check=False)
        code = 124
    return {"code": code, "failed": [], "counts": {}}


def control(c, root):
    old = check(root, c, "focus", c["test"])
    result = {"before": old, "eligible": False}
    if (
        old["code"] != 1
        or not old["counts"].get("failed")
        or old["counts"].get("collection")
    ):
        return result
    target, gold = grade(c)
    (root / target).write_bytes(gold)
    result["after"] = check(root, c, "focus", c["test"])
    if passed(result["after"]):
        result["suite"] = check(root, c, "suite", suite(c))
        result["eligible"] = bool(passed(result["suite"]))
    return result


def run(cases, action):
    with open("records.jsonl", "x") as out:
        for i in cases:
            c = CASES[i]
            print("start", i, name(c), flush=True)
            fetch(c)
            with tempfile.TemporaryDirectory() as d:
                os.chmod(d, 0o755)
                checkout(c, Path(d))
                r = action(c, Path(d))
                print(i, r.get("eligible"), flush=True)
                print(
                    json.dumps({"index": i, "id": c["fix"], **r}), file=out, flush=True
                )


if __name__ == "__main__":
    run(range(int(os.environ["SHARD"]), len(CASES), 12), control)
