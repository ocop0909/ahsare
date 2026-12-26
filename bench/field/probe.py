"""Executed only in the isolated test container, without repository credentials."""

import contextlib
import json
import os
import sys

import pytest

sys.path.insert(0, "/work")


class Collector:
    def __init__(self):
        self.results = {}

    def pytest_runtest_logreport(self, report):
        if report.when == "call" or report.outcome != "passed":
            self.results[report.nodeid.split("::")[-1]] = (
                report.outcome if report.when == "call" else "error"
            )


c = Collector()
with (
    open(os.devnull, "w") as null,
    contextlib.redirect_stdout(null),
    contextlib.redirect_stderr(null),
):
    exitcode = pytest.main(
        [
            "--noconftest",
            "-p",
            "no:cacheprovider",
            "-o",
            "addopts=",
            "--tb=no",
            "--disable-warnings",
            *(sys.argv[1] + "::" + name for name in sys.argv[2:]),
        ],
        plugins=[c],
    )
print(json.dumps([int(exitcode), c.results]))
