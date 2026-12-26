"""Test actual CLI and isolated Python runtime in the packaged directory."""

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
