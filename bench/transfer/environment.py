import json
import os
import re
import subprocess
import uuid
from pathlib import Path

HERE = Path(__file__).parent.resolve()
CASES = json.loads((HERE / "cases.json").read_text())


def case():
    task = int(os.environ["TASK"])
    return next(c for c in CASES if c["id"] == task)


def root():
    return Path(os.environ["RUNNER_TEMP"]) / "source"


def check(base, task, mode):
    name = "test-" + uuid.uuid4().hex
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
        str(base) + ":/repo:ro",
        "repair-check",
        str(task),
        mode,
    ]
    try:
        p = subprocess.run(
            cmd,
            capture_output=True,
            timeout=240 if mode == "suite" else 10,
            check=False,
        )
    except subprocess.TimeoutExpired:
        subprocess.run(["docker", "rm", "-f", name], check=False, capture_output=True)
        return {"code": 124}
    out = (p.stdout + b"\n" + p.stderr).decode(errors="replace")
    if os.getenv("SHOW_ORIGINAL"):
        print(task, mode, p.returncode, out.strip()[-900:], flush=True)
    if p.returncode in (125, 126, 127):
        raise RuntimeError("container", p.returncode)
    result = {"code": p.returncode}
    if mode == "suite":
        counts = {
            key: int(n)
            for n, key in re.findall(
                r"(\d+) (passed|failed|skipped|xfailed|xpassed|errors?)\b", out
            )
        }
        ran = re.search(r"Ran (\d+) tests?", out)
        if ran:
            counts = {
                "ran": int(ran[1]),
                "skipped": sum(map(int, re.findall(r"skipped=(\d+)", out))),
            }
        result["counts"] = counts
        if not p.returncode and not (counts.get("passed") or counts.get("ran")):
            raise RuntimeError("empty suite")
    return result


if __name__ == "__main__":
    c = case()
    result = {"id": c["id"], "base": c["base"]}
    for m in ["public", "extra", "suite"]:
        result[m] = check(root(), c["id"], m)
    Path("control.json").write_text(json.dumps(result) + "\n")
    assert result["public"]["code"] == 1 and result["suite"]["code"] == 0
