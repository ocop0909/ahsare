"""Test actual CLI and isolated Python runtime in the packaged directory."""

import json
import tempfile
from pathlib import Path

from learn_demo import demonstrate, run

with tempfile.TemporaryDirectory() as d:
    base = Path(d)
    f, ident = demonstrate(base, False)
    before = f.read_bytes()
    assert b"pieces" not in before and b"shipping" not in before
    assert len(run("--bank", f, "--rules")) == 1
    args = [
        base / "shop",
        "tests/test_count.py",
        "--bank",
        f,
        "--teach",
        "shipping/units.py",
        base / "correct.py",
    ]
    run(*args)
    assert f.read_bytes() == before
    (base / "correct.py").write_text(
        "def count(pieces, capacity):\n    return pieces + capacity\n"
    )
    failed = run(*args, code=1)
    assert failed["status"] == "no_candidate" and f.read_bytes() == before
    assert run("--forget", ident, "--bank", f) == []
    run("--forget", ident, "--bank", f, code=2)
    assert len(run("--rules")) > 0
    assert run("--demo", "--no-memory")["modelCalls"] == 0

# A checked agent answer can become a correction. The bank stays external.
with tempfile.TemporaryDirectory() as d:
    from learn_demo import sample

    base = Path(d)
    source = sample(base / "sample", "archive", "pages", "step")
    bank = base / "agent.json"
    job = [base / "sample", "tests/test_count.py"]
    context = run(*job, "--no-memory", code=1)
    answer = base / "reply.json"
    answer.write_text(
        json.dumps(
            {
                "base": context["base"],
                "edits": [
                    {"line": 2, "replacement": "return (pages + step - 1) // step"}
                ],
            }
        )
    )
    result = run(*job, "--answer", answer, "--remember", "--bank", bank)
    assert result["saved"]["rules"] == 1 and result["attempts"] == 1
    assert "pages // step" in source.read_text()
    assert run(*job, "--bank", bank)["method"] == "learn/" + result["saved"]["rule"]
