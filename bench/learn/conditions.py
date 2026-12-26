"""Ephemeral line observations for bare Python if-statements in failing tests."""

import linecache
import re
from functools import lru_cache


@lru_cache(maxsize=8192)
def bare(path, n):
    match = re.fullmatch(
        r"[ \t]*if[ \t]+([a-zA-Z_]\w*)[ \t]*:[ \t]*",
        linecache.getline(path, n).rstrip("\r\n"),
    )
    return match[1] if match else None


def unchanged(value):
    # Never call application truth hooks. An unsupported value means unknown.
    if value is None:
        return True
    if not any(
        type(value) is t
        for t in (bool, int, float, str, bytes, list, dict, tuple, set, frozenset)
    ):
        return False
    return bool(value)


class Observations:
    def __init__(self):
        self.current = {}
        self.failed = {}

    def observe(self, frame, row):
        name = bare(frame.f_code.co_filename, row[1])
        if name is None or self.current.get(row) is False:
            return
        local = frame.f_locals
        self.current[row] = name in local and unchanged(local[name])

    def commit(self):
        for row, stable in self.current.items():
            self.failed[row] = self.failed.get(row, True) and stable

    def rows(self):
        return [row for row, same in self.failed.items() if same]
