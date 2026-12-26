"""Network-free test oracle. Only return counters, node IDs and fault-localization data."""

import contextlib
import json
import os
import resource
import shutil
import sys
import unittest
from collections import Counter
from pathlib import Path

import pytest

root = "/tmp/tree"
shutil.copytree("/src", root, symlinks=True)
os.chdir(root)
sys.path[:0] = [root + "/src", root]
os.environ["PYTHONPATH"] = os.pathsep.join(sys.path[:2])
prefix = root + "/"
resource.setrlimit(resource.RLIMIT_AS, (1100 * 1024**2, 1100 * 1024**2))
mode = sys.argv[1]
package = sys.argv[2]
# git archives lack wheel-generated version modules. Keep this inside the container.
if os.environ.get("LEARN_VERSIONS") and package in ("humanize", "platformdirs"):
    filename = "_version.py" if package == "humanize" else "version.py"
    version = Path("src", package, filename)
    if version.parent.exists() and not version.exists():
        version.write_text(
            '__version__ = version = "0.0.0"\n__version_tuple__ = (0, 0, 0)\n'
        )
if package == "prettytable":
    version = Path("src/prettytable/_version.py")
    if version.parent.exists() and not version.exists():
        version.write_text('__version__ = version = "0+checkout"\n')
if package == "markdown":
    # The upstream unittest loader imports TestSuite into a test module.
    # It is a suite container, not a TestCase.
    unittest.TestSuite.__test__ = False
assert Path(__import__(package).__file__).resolve().is_relative_to(root)
if mode == "witness":
    from witness import evaluate

    print(json.dumps({"values": evaluate(package)}))
    raise SystemExit(0)
monitor = None
if mode == "observe":
    from observe import Monitor

    monitor = Monitor(prefix + sys.argv.pop(3))
if mode == "edges":
    from edges import Edges

    monitor = Edges(prefix + sys.argv.pop(3), json.loads(sys.argv.pop(3)))
stack = []
error = ""


def production(name):
    return (
        name.startswith(prefix)
        and name.endswith(".py")
        and not name.endswith("/conftest.py")
        and not set(name[len(prefix) :].split("/"))
        & {"tests", "test", "examples", "docs"}
    )


outcomes = Counter()
failed = []
hits = {}
frames = {}
conditions = None
if mode == "trace" and os.environ.get("LEARN_FACTS"):
    from conditions import Observations

    conditions = Observations()


def trace(frame, event, arg):
    if event == "call" and not production(frame.f_code.co_filename):
        return None
    if event == "line":
        row = (frame.f_code.co_filename[len(prefix) :], frame.f_lineno)
        if conditions:
            conditions.observe(frame, row)
        hits[row] = len(hits) if row not in hits else hits[row]
    return trace


class Probe:
    @pytest.hookimpl(hookwrapper=True)
    def pytest_runtest_makereport(self, item, call):
        global error
        yield
        if mode == "trace" and call.when == "call" and call.excinfo:
            for frame in call.excinfo.traceback:
                if production(str(frame.path)):
                    stack.append((str(frame.path)[len(prefix) :], frame.lineno + 1))
            if not error:
                error = call.excinfo.typename + ": " + str(call.excinfo.value)[:230]

    @pytest.hookimpl(hookwrapper=True)
    def pytest_runtest_call(self, item):
        hits.clear()
        if conditions:
            conditions.current.clear()
        if mode == "trace":
            sys.settrace(trace)
        elif monitor:
            monitor.start()
            sys.settrace(monitor.trace)
        try:
            yield
        finally:
            sys.settrace(None)

    def pytest_runtest_logreport(self, report):
        if report.when == "call" or report.outcome != "passed":
            if monitor and report.when == "call" and report.passed:
                monitor.commit(report.nodeid)
            outcomes[report.outcome] += 1
            if report.failed:
                failed.append(report.nodeid)
            if (
                mode == "trace"
                and report.when == "call"
                and (report.passed or report.failed)
            ):
                if conditions and report.failed:
                    conditions.commit()
                for key, order in hits.items():
                    entry = frames.setdefault(key, [0, 0, 0])
                    entry[int(report.passed)] += 1
                    if report.failed:
                        entry[2] = max(entry[2], order)

    def pytest_collectreport(self, report):
        if report.failed:
            print(str(report.longrepr)[-280:], file=sys.__stderr__)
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
            "-o",
            "addopts=",
            "-p",
            "pytest_lazy_fixtures.plugin",
            "-p",
            "pytest_mock.plugin",
            *(
                ["-p", "pytest_benchmark.plugin", "--benchmark-disable"]
                if os.environ.get("LEARN_VERSIONS") and package == "humanize"
                else []
            ),
            *sys.argv[3:],
        ],
        plugins=[Probe()],
    )
result = {"code": int(code), "counts": dict(outcomes), "failed": failed}
if mode == "trace":
    if conditions:
        result["sameIf"] = conditions.rows()
    result.update(stack=stack[-12:], error=error)
    result["hits"] = [[p, n, *info] for (p, n), info in frames.items() if info[0]]
if mode == "edges":
    result["edges"] = monitor.evaluate()
elif monitor:
    result["observed"] = monitor.stable
print(json.dumps(result))
