"""Network-free test oracle. Only return counters, node IDs and fault-localization data."""

import contextlib
import json
import os
import resource
import shutil
import sys
import tomllib
from collections import Counter
from pathlib import Path

import pytest

root = "/tmp/tree"
shutil.copytree("/src", root, symlinks=True)
os.chdir(root)
# Use each historical checkout's backend name and object, without installing it.
if Path("networkx").is_dir():
    meta = Path("networkx-0.dist-info")
    meta.mkdir()
    cfg = tomllib.loads(Path("pyproject.toml").read_text())
    group = cfg["project"]["entry-points"]["networkx.backends"]
    (meta / "entry_points.txt").write_text(
        "[networkx.backends]\n"
        + "".join(f"{key} = {value}\n" for key, value in group.items())
    )
    (meta / "METADATA").write_text("Name: networkx\nVersion: 0\n")
sys.path.insert(0, root)
if Path("src").is_dir():
    sys.path.insert(0, root + "/src")
if Path("packaging").is_dir() or Path("src/packaging").is_dir():
    # pytest imports its own runner dependency before the target checkout.
    for key in list(sys.modules):
        if key == "packaging" or key.startswith("packaging."):
            del sys.modules[key]
    import packaging

    assert packaging.__file__.startswith(root + "/")

prefix = root + "/"
# Keep an eager consumer of an infinite iterator below the container ceiling.
if Path("more_itertools").is_dir():
    resource.setrlimit(resource.RLIMIT_AS, (768 * 1024**2, 768 * 1024**2))
for package in ["click", "attr", "jinja2"]:
    if Path("src", package).is_dir():
        os.environ["PYTHONPATH"] = root + "/src"
        assert __import__(package).__file__.startswith(root + "/src/")
mode = sys.argv[1]
outcomes = Counter()
failed = []
hits = {}
frames = {}


def trace(frame, event, arg):
    if event == "call":
        name = frame.f_code.co_filename
        if (
            not name.startswith(
                tuple(
                    prefix + k
                    for k in (
                        "networkx/",
                        "more_itertools/",
                        "src/",
                        "packaging/",
                    )
                )
            )
            or "/tests/" in name
            or name.endswith(("/conftest.py", "/__init__.py"))
        ):
            return None
    if event == "line":
        row = (frame.f_code.co_filename[len(prefix) :], frame.f_lineno)
        hits[row] = len(hits) if row not in hits else hits[row]
    return trace


class Probe:
    @pytest.hookimpl(hookwrapper=True)
    def pytest_runtest_call(self, item):
        hits.clear()
        if mode == "trace":
            sys.settrace(trace)
        try:
            yield
        finally:
            sys.settrace(None)

    def pytest_runtest_logreport(self, report):
        if report.when == "call" or report.outcome != "passed":
            outcomes[report.outcome] += 1
            if report.failed:
                failed.append(report.nodeid)
            if (
                mode == "trace"
                and report.when == "call"
                and (report.passed or report.failed)
            ):
                for key, order in hits.items():
                    entry = frames.setdefault(key, [0, 0, 0])
                    entry[int(report.passed)] += 1
                    if report.failed:
                        entry[2] = max(entry[2], order)

    def pytest_collectreport(self, report):
        if report.failed:
            outcomes["collection"] += 1
            failed.append(report.nodeid)


with (
    open(os.devnull, "w") as stream,
    contextlib.redirect_stdout(stream),
    contextlib.redirect_stderr(stream),
):
    code = pytest.main(
        [
            "-q",
            "-p",
            "no:cacheprovider",
            "--disable-warnings",
            "--tb=no",
            *sys.argv[2:],
        ],
        plugins=[Probe()],
    )
result = {"code": int(code), "counts": dict(outcomes), "failed": failed}
if mode == "trace":
    result["hits"] = [[p, n, *info] for (p, n), info in frames.items() if info[0]]
print(json.dumps(result))
