"""Post-selection only. Explore neighboring inputs entirely inside the container."""

import inspect
import types
from copy import deepcopy

from observe import key, simple


def neighbors(x):
    if type(x) is bool:
        yield not x
    elif type(x) is int and abs(x) < 10000:
        yield from (x - 1, x + 1, 0, 1, -1)
    elif type(x) is str:
        yield from (
            "",
            " ",
            x.strip(),
            x.lower(),
            x.upper(),
            x[:-1],
            " " + x,
            x + " ",
            x + "ç",
        )
    elif type(x) in (tuple, list):
        yield from (x[:0], x[:-1], x[:1], x[::-1], x + x[:1])


class Edges:
    def __init__(self, path, names):
        self.path = path
        self.names = names
        self.entries = {}

    def start(self):
        pass

    def commit(self, test):
        pass

    def trace(self, frame, event, result):
        code = frame.f_code
        if (
            event != "call"
            or code.co_filename != self.path
            or code.co_name not in self.names
            or code.co_name != code.co_qualname
            or len(self.entries) >= 30
            or code.co_flags
            & (
                inspect.CO_VARARGS
                | inspect.CO_VARKEYWORDS
                | inspect.CO_GENERATOR
                | inspect.CO_COROUTINE
                | inspect.CO_ASYNC_GENERATOR
            )
            or code.co_kwonlyargcount
            or not 1 <= code.co_argcount <= 5
        ):
            return
        fn = frame.f_globals.get(code.co_name)
        if not isinstance(fn, types.FunctionType) or fn.__code__ is not code:
            return
        try:
            values = [frame.f_locals[n] for n in code.co_varnames[: code.co_argcount]]
            args = [simple(x) for x in values]
        except (ValueError, KeyError):
            return
        self.entries.setdefault(key([code.co_name, args]), (fn, deepcopy(values)))

    def evaluate(self):
        outcomes = {}
        for fn, values in self.entries.values():
            for n, x in enumerate(values):
                for replacement in neighbors(x):
                    if len(outcomes) >= 160:
                        return outcomes
                    if replacement == x:
                        continue
                    args = deepcopy(values)
                    args[n] = deepcopy(replacement)
                    try:
                        ident = key([fn.__name__, [simple(a) for a in args]])
                    except ValueError:
                        continue
                    if ident in outcomes or ident in self.entries:
                        continue
                    try:
                        result = fn(*args)
                    except Exception as exc:  # noqa: BLE001 - record arbitrary project exception types
                        outcomes[ident] = "error:" + type(exc).__name__
                    else:
                        try:
                            outcomes[ident] = key(
                                [simple(result), [simple(a) for a in args]]
                            )
                        except ValueError:
                            continue
        return outcomes
