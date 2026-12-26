"""Offline smoke tests against the extracted kit, not the developer checkout."""

import json
import subprocess
import sys
import tempfile
from pathlib import Path

from preserve import preserve
from rescue import demo, snapshot


def run(*args, code=0):
    proc = subprocess.run(
        [sys.executable, "scripts/rescue.py", *args],
        check=False,
        capture_output=True,
        text=True,
    )
    assert proc.returncode == code, (proc.stdout, proc.stderr)
    return proc


with tempfile.TemporaryDirectory() as d:
    root = Path(d) / "sample"
    demo(root)
    (root / ".env").write_text("not copied")
    (root / "link.py").symlink_to(".env")
    copy = Path(d) / "copy"
    snapshot(root, copy)
    assert not (copy / ".env").exists() and not (copy / "link.py").exists()
    run(root, "../bad.py", code=2)
    src = root / "demo/__init__.py"
    before = src.read_bytes()
    proc = run(root, "tests/test_count.py", "--lang", "tr")
    assert "Yamayı" in proc.stderr and "not isinstance(value, bool)" in proc.stdout
    assert src.read_bytes() == before
    answer = json.loads(run("--demo", "--json").stdout)
    assert (
        answer["patch"] == proc.stdout
        and answer["preserve"]["shared"] == 1
        and not answer["modelCalls"]
    ), answer
    subprocess.run(
        ["git", "apply", "--check", "-"],
        input=proc.stdout,
        text=True,
        check=True,
        cwd=root,
    )
    # Both tests now pass but the numeric return type changed for an old input.
    target = copy / "demo/__init__.py"
    proposed = b"def is_count(value):\n    return 1 if type(value) is int else 0\n"
    target.write_bytes(proposed)
    stats = preserve(
        copy,
        {"repo": "local/demo", "test": "tests/test_count.py", "local": True},
        "demo/__init__.py",
        before,
        proposed,
    )
    assert stats["changed"] == 1 and target.read_bytes() == proposed, stats
    src.write_bytes(proposed)
    run(root, "tests/test_count.py", code=1)
    (root / "tests/test_extra.py").write_text("def test_fail():\n    assert False\n")
    src.write_bytes(before)
    refused = json.loads(run(root, "tests/test_count.py", "--json", code=1).stdout)
    assert refused["status"] == "suite_failed" and "patch" not in refused

# A one-shot agent answer can be checked without repeating local search.
with tempfile.TemporaryDirectory() as d:
    root = Path(d) / "sample"
    demo(root)
    src = root / "demo/__init__.py"
    src.write_text("def is_count(value):\n    return value.upper()\n")
    (root / "tests/test_count.py").write_text(
        "from demo import is_count\n"
        "def test_number():\n    assert is_count('abc') == 'cba'\n"
    )
    job = json.loads(run(root, "tests/test_count.py", "--json", code=1).stdout)
    assert job["handoff"]["messages"] and job["base"]
    answer = Path(d) / "answer.json"
    answer.write_text(
        json.dumps(
            {
                "base": job["base"],
                "edits": [{"line": 2, "replacement": "return value[::-1]"}],
            }
        )
    )
    cmd = [root, "tests/test_count.py", "--answer", answer, "--json"]
    checked = json.loads(run(*cmd).stdout)
    assert (
        checked["method"] == "answer"
        and checked["attempts"] == 1
        and not checked["modelCalls"]
    )
    src.write_text(src.read_text() + "# changed\n")
    assert "stale answer" in run(*cmd, code=2).stdout
