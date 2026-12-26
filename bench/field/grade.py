"""Run original project tests in an unprivileged, network-free container."""

import json
import re
import shutil
import subprocess
import uuid

from cases import ROOT, digest, fetch, targets


def unpack(r):
    name = r["instance_id"]
    root = ROOT / name
    archive = fetch(
        "https://codeload.github.com/sympy/sympy/tar.gz/" + r["base_commit"],
        ROOT / (name + ".tar.gz"),
    )
    root.mkdir(exist_ok=False)
    subprocess.run(
        ["tar", "-xzf", archive, "--strip-components=1", "-C", root], check=True
    )
    assert r["test_patch"].count("diff --git") == 1
    testpath = r["test_patch"].splitlines()[0].split()[2][2:]
    assert re.fullmatch(r"sympy/[a-zA-Z0-9_/]+\.py", testpath)

    def patch(data):
        subprocess.run(
            ["git", "apply", "--whitespace=nowarn", "-"],
            cwd=root,
            input=data.encode(),
            check=True,
        )

    patch(r["test_patch"])
    source = root / r["path"]
    before = source.read_bytes()
    patch(r["patch"])
    gold = source.read_bytes()
    source.write_bytes(before)
    fail = json.loads(r["FAIL_TO_PASS"])
    keep = json.loads(r["PASS_TO_PASS"])[:3]
    assert len(fail) == 1 and keep and set(fail).isdisjoint(keep)
    names = fail + keep
    assert all(re.fullmatch(r"test_\w+", s) for s in names)
    return root, testpath, names, before, gold


def test(root, testpath, names):
    container = "field-" + uuid.uuid4().hex
    cmd = [
        "docker",
        "run",
        "--rm",
        "--name",
        container,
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
        "-e",
        "HOME=/tmp",
        "-e",
        "PYTHONHASHSEED=0",
        "-e",
        "OPENBLAS_NUM_THREADS=1",
        "-e",
        "PYTEST_DISABLE_PLUGIN_AUTOLOAD=1",
        "-v",
        str(root) + ":/work:ro",
        "ahsare-sympy:field",
        testpath,
        *names,
    ]
    try:
        proc = subprocess.run(cmd, check=False, capture_output=True, timeout=100)
        if proc.returncode:
            return ["container-" + str(proc.returncode)] * len(names)
        code, states = json.loads(proc.stdout)
        if code not in [0, 1] or set(states) != set(names):
            return ["collection-" + str(code)] * len(names)
        return [
            s if s in ["passed", "failed", "error", "skipped"] else "invalid"
            for s in (states[n] for n in names)
        ]
    except subprocess.TimeoutExpired:
        subprocess.run(
            ["docker", "rm", "-f", container], check=False, capture_output=True
        )
        return ["timeout"] * len(names)
    except (ValueError, TypeError):
        return ["invalid"] * len(names)


def controls(r):
    root, testpath, names, before, gold = unpack(r)
    path = root / r["path"]
    old = test(root, testpath, names)
    path.write_bytes(gold)
    try:
        fixed = test(root, testpath, names)
    finally:
        path.write_bytes(before)
    expected = ["passed"] * len(names)
    record = {
        "id": r["instance_id"],
        "base": r["base_commit"],
        "source": digest(before),
        "tests": names,
        "old": old,
        "gold": fixed,
        "valid": old == ["failed"] + expected[1:] and fixed == expected,
    }
    return record, root, testpath, names, before, gold


if __name__ == "__main__":
    for r in targets():
        data, *_ = controls(r)
        print(json.dumps(data), flush=True)
        shutil.rmtree(ROOT / r["instance_id"])
