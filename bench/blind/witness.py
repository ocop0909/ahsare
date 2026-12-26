"""Post-selection oracle. No input from this file goes to either search."""

import hashlib
import json
import sys
from itertools import product

sys.path.insert(0, "/src")
sys.path.insert(0, "/src/src")


def observe(fn, *args, **kw):
    try:
        return ["ok", fn(*args, **kw)]
    except (ValueError, TypeError, RuntimeError, AttributeError) as exc:
        return [type(exc).__name__, str(exc)]


def sample(project):
    if project == "packaging":
        import packaging
        from packaging.utils import canonicalize_name

        assert packaging.__file__.startswith("/src/")
        alphabet = "aZ0.-_ \r\nİK"
        for n in range(6):
            for letters in product(alphabet, repeat=n):
                name = "".join(letters)
                for validate in (False, True):
                    yield observe(canonicalize_name, name, validate=validate)
    elif project in ("pylock", "wheel"):
        from pathlib import Path

        import packaging

        assert packaging.__file__.startswith("/src/")
        if project == "pylock":
            from packaging.pylock import is_valid_pylock_path
        else:
            from packaging.utils import parse_wheel_filename

            def wheel(name):
                dist, ver, build, tags = parse_wheel_filename(name)
                return dist, str(ver), build, sorted(map(str, tags))

        alphabet = "a19_-. /\n\rİ٣"
        for n in range(5):
            for letters in product(alphabet, repeat=n):
                part = "".join(letters)
                if project == "pylock":
                    for name in (
                        f"pylock.{part}.toml",
                        f"pylock.dev.toml{part}",
                        f"{part}pylock.toml",
                    ):
                        yield observe(is_valid_pylock_path, Path(name))
                else:
                    for build in (part, "1" + part, part + "2"):
                        yield observe(wheel, f"demo-1.0-{build}-py3-none-any.whl")
    elif project == "networkx":
        import networkx as nx
        import numpy as np

        np.random.seed(117)
        for n in [4, 5, 6, 7, 8]:
            graph = nx.complete_bipartite_graph(n, n)
            yield observe(nx.is_regular_expander, graph)
    elif project == "more-itertools":
        from more_itertools import last

        for reverse in [None, True, False, 1, 0, lambda obj: iter([3, 2, 1])]:

            class Input:
                __reversed__ = reverse

                def __iter__(self):
                    return iter([1, 2, 3])

            yield observe(last, Input())
    else:
        raise ValueError(project)


h = hashlib.sha256()
preview = []
for count, obj in enumerate(sample(sys.argv[1]), 1):
    if count <= 6:
        preview.append(obj)
    h.update(json.dumps(obj, ensure_ascii=True).encode() + b"\n")
print(json.dumps({"count": count, "digest": h.hexdigest(), "sample": preview}))
