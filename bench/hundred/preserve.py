"""Compare calls shared with previously passing tests. Never return argument values."""

from env import check, passed


def compare(first, repeat, current):
    stable = {k: v for k, v in first.items() if repeat.get(k) == v}
    shared = stable.keys() & current.keys()
    return {
        "stable": len(stable),
        "shared": len(shared),
        "changed": sum(stable[k] != current[k] for k in shared),
        "error": False,
    }


def preserve(root, c, path, original, data):
    def observe():
        return check(root, c, "observe", path, c["test"])

    p = root / path
    try:
        p.write_bytes(original)
        before, repeat = observe(), observe()
    finally:
        p.write_bytes(data)
    after = observe()
    if (
        before["code"] != 1
        or repeat["code"] != 1
        or not passed(after)
        or before.get("failed") != repeat.get("failed")
        or not all("observed" in r for r in (before, repeat, after))
    ):
        return {"error": True, "changed": 0, "shared": 0, "stable": 0}
    return compare(before["observed"], repeat["observed"], after["observed"])
