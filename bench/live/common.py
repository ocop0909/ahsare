import os
import subprocess
import uuid
from pathlib import Path

HERE = Path(__file__).resolve().parent
BASE = "5455ef847853c62582bcb03092e85b042ab45ad8"


def check(root, mode, issue=0):
    name = "issue-" + uuid.uuid4().hex
    cmd = [
        "docker",
        "run",
        "--rm",
        "--name",
        name,
        "--network=none",
        "--cap-drop=ALL",
        "--read-only",
        "--security-opt=no-new-privileges",
        "--pids-limit=64",
        "--memory=1g",
        "--cpus=2",
        "--tmpfs",
        "/tmp:rw,noexec,nosuid,size=192m",
        "-v",
        str(root) + ":/repo:ro",
        "-v",
        str(HERE / "checks.py") + ":/checks.py:ro",
        "live-test",
        mode,
        str(issue),
    ]
    try:
        p = subprocess.run(cmd, capture_output=True, timeout=100, check=False)
    except subprocess.TimeoutExpired:
        subprocess.run(["docker", "rm", "-f", name], capture_output=True, check=False)
        return {"code": 124}
    out = p.stdout.decode(errors="replace").strip().splitlines()
    if os.getenv("SHOW_ORIGINAL"):
        print(
            issue,
            mode,
            p.returncode,
            (p.stdout + p.stderr).decode(errors="replace")[-510:],
            flush=True,
        )
    if mode == "suite":
        return {"code": p.returncode, "summary": out[-1][:130] if out else ""}
    return {"code": p.returncode, "checks": int(out[-1]) if not p.returncode else 0}


if __name__ == "__main__":
    import json
    import sys

    root = Path(sys.argv[1]).resolve()
    suite = check(root, "suite")
    results = {
        str(i): {k: check(root, k, i) for k in ("public", "extra")}
        for i in [602, 578, 566, 524]
    }
    Path("control.json").write_text(
        json.dumps({"base": BASE, "suite": suite, "issues": results}) + "\n"
    )
    assert suite["code"] == 0 and all(
        r["public"]["code"] == 1 for r in results.values()
    )
