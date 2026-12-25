"""Small independent equivalence oracle for open and closed integer boundaries."""

import sys
from pathlib import Path

sys.path.insert(
    0, str(Path(__file__).resolve().parents[2] / "crates/ahsare-cli/src/project_memory")
)
from request import calculate, normalize, parse_action


def accepts(n, op, k):
    return {"<": n < k, "<=": n <= k, ">": n > k, ">=": n >= k}[op]


def check():
    count = 0
    for target, wording in {
        "<": [
            "reject # or more for @",
            "@ için # ve üzerini reddet",
            "allow @ below #",
            "@ için # altı",
        ],
        "<=": ["allow @ up to #", "@ için en fazla #"],
        ">": ["allow @ above #", "@ için # üzeri"],
        ">=": ["allow @ at least #", "@ için en az #"],
    }.items():
        for op in ("<", "<=", ">", ">="):
            for value in (0, 1, 2, 11, 101, 2**63 - 2, 2**63 - 1):
                for sentence in wording:
                    action = parse_action(sentence.replace("#", str(value)))
                    result = calculate(50, op, "count", action)
                    if op[0] != target[0]:
                        assert result == "direction"
                    else:
                        # Equivalent cutoffs must agree across the boundary and domain extrema.
                        points = {
                            -(2**63),
                            0,
                            1,
                            value - 1,
                            value,
                            min(value + 1, 2**63 - 1),
                            2**63 - 1,
                        }
                        possibilities = {
                            n
                            for n in (value - 1, value, value + 1)
                            if 0 <= n < 2**63
                            and all(accepts(x, op, n) == accepts(x, target, value) for x in points)
                        }
                        if possibilities:
                            assert result in possibilities, (action, op, result)
                        else:
                            assert result == "range", (action, op, result)
                    count += 1
    for old, unit, text, expected in [
        (250, "TRY", "set @ to 100 kuruş", 1),
        (250, "kurus", "set @ to 1.15 TL", 115),
        (250, "s", "set @ to 1,5 minutes", 90),
        (250, "ms", "set @ to 1.25 hours", 4500000),
        (250, "KiB", "set @ to 2 MiB", 2048),
        (250, "MiB", "set @ to 10 seconds", "unit"),
        (250, "s", "increase @ by 1 ms", "rounding"),
        (250, "s", "decrease @ by 150%", "range"),
        (250, "s", "decrease @ by 25%", "rounding"),
        (250, "TRY", "set @ to 15 USD", "unit"),
        (2**63 - 1, "count", "increase @ by 1", "range"),
    ]:
        assert calculate(old, "<=", unit, parse_action(normalize(text))) == expected, text
    print(count, "boundary checks and 11 arithmetic checks")


if __name__ == "__main__":
    check()
