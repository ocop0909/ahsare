"""Two disposable projects, one human correction, no model."""

import argparse
import json
import subprocess
import sys
import tempfile
from pathlib import Path


def run(*args, code=0):
    p = subprocess.run(
        [sys.executable, Path(__file__).with_name("rescue.py"), *args, "--json"],
        check=False,
        capture_output=True,
        text=True,
    )
    if p.returncode != code:
        raise RuntimeError(p.returncode, p.stdout[-300:], p.stderr[-300:])
    return json.loads(p.stdout)


def sample(root, name, a, b):
    package = root / name
    package.mkdir(parents=True)
    (root / "tests").mkdir()
    (package / "__init__.py").write_text("")
    text = f"def count({a}, {b}):\n    return {a} // {b}\n"
    path = package / "units.py"
    path.write_text(text)
    (root / "tests/test_count.py").write_text(
        f"from {name}.units import count\n"
        "def test_exact():\n    assert count(8,4)==2\n"
        "def test_partial():\n    assert count(9,4)==3\n"
    )
    return path


def demonstrate(d, tr):
    a, b = d / "shop", d / "books"
    original = sample(a, "shipping", "pieces", "capacity")
    other = sample(b, "reading", "pages", "limit")
    before = other.read_bytes()
    target = d / "correct.py"
    target.write_text(
        "def count(pieces, capacity):\n    return (pieces + capacity - 1) // capacity\n"
    )
    file = d / "learned.json"
    job = ["tests/test_count.py", "--bank", file]
    learned = run(a, *job, "--teach", "shipping/units.py", target)
    ident = learned["saved"]["rule"]
    print("Öğrenilen kural" if tr else "Learned rule", ident[:12])
    answer = run(b, *job)
    if (
        answer["method"] != "learn/" + ident
        or other.read_bytes() != before
        or original.read_bytes() == target.read_bytes()
    ):
        raise RuntimeError("transfer")
    print(
        "İkinci projedeki öneri" if tr else "Proposal in second project", answer["file"]
    )
    print(answer["patch"], end="")
    print(
        "Model çağrısı" if tr else "Model calls",
        answer["modelCalls"] + learned["modelCalls"],
    )
    return file, ident


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--lang", choices=("tr", "en"), default="en")
    with tempfile.TemporaryDirectory() as d:
        demonstrate(Path(d), parser.parse_args().lang == "tr")
