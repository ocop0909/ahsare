"""Private per-test call observations inside the disposable Python container."""

import hashlib
import inspect
import json


def key(value):
    return hashlib.sha256(json.dumps(value, ensure_ascii=True).encode()).hexdigest()


def simple(value, depth=0):
    t = type(value)
    if t is str and len(value) <= 128:
        return value
    if (
        value is None
        or t is bool
        or t is float
        or (t is int and value.bit_length() <= 128)
    ):
        return value
    if depth < 2 and t in (tuple, list) and len(value) <= 8:
        return [t.__name__, [simple(x, depth + 1) for x in value]]
    raise ValueError


class Monitor:
    def __init__(self, path):
        self.path = path
        self.stable = {}
        self.start()

    def start(self):
        self.calls = {}
        self.pending = {}
        self.raised = set()

    def trace(self, frame, event, result):
        code = frame.f_code
        if event == "call":
            if (
                code.co_filename != self.path
                or len(self.calls) >= 512
                or code.co_name.startswith("<")
                or code.co_flags
                & (
                    inspect.CO_GENERATOR
                    | inspect.CO_ASYNC_GENERATOR
                    | inspect.CO_COROUTINE
                    | inspect.CO_VARARGS
                    | inspect.CO_VARKEYWORDS
                )
                or code.co_freevars
            ):
                return None
            args = code.co_varnames[: code.co_argcount + code.co_kwonlyargcount]
            if not args or len(args) > 8:
                return None
            try:
                local = frame.f_locals
                self.pending[frame] = key(
                    [code.co_qualname, [simple(local[n]) for n in args]]
                )
            except (ValueError, KeyError):
                return None
            frame.f_trace_lines = False
        elif event == "exception":
            self.raised.add(frame)
        elif event == "return" and frame in self.pending:
            ident = self.pending.pop(frame)
            if frame not in self.raised:
                try:
                    value = key(simple(result))
                except ValueError:
                    value = None
                self.calls[ident] = (
                    value if self.calls.get(ident, value) == value else None
                )
        return self.trace

    def commit(self, test):
        for ident, value in self.calls.items():
            if len(self.stable) >= 4096:
                break
            if value is not None:
                self.stable[key([test, ident])] = value
