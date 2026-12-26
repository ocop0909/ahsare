"""Public examples plus independent boundary checks, never in the model prompt."""

import sys

import humanize as h

assert h.__file__.startswith("/tmp/tree/src/")


def cases(number, extra):
    if number == 602:
        if extra:
            for literal, digits, want in [
                ("2E3", 1, "2,000.0"),
                ("-12e-1", 2, "-1.20"),
                ("7e+4", 0, "70,000"),
                ("empty", 2, "empty"),
                ("1e", 2, "1e"),
                ("1000", 2, "1,000.00"),
            ]:
                yield h.intcomma(literal, digits), want
        else:
            for value in ("1e3", "1.0e3"):
                yield h.intcomma(value, 2), "1,000.00"
    elif number == 578:
        for exponent in (40, -43) if extra else (50, -50):
            n = 10.0**exponent
            if extra:
                for unit, space in [
                    ("Hz", " "),
                    ("W", " "),
                    ("°", ""),
                    ("′", ""),
                    ("″", ""),
                    ("", ""),
                ]:
                    yield h.metric(n, unit), h.scientific(n, 2) + space + unit
            else:
                value = "1.00 x 10" + ("⁵⁰" if exponent > 0 else "⁻⁵⁰")
                for unit in ["V", "°", ""]:
                    yield h.metric(n, unit), value + (" " if unit == "V" else "") + unit
    elif number == 566:
        if extra:
            for i, small, big in [(3, "MB", "GB"), (4, "GB", "TB"), (5, "TB", "PB")]:
                for d in (-2, -1, 0, 1):
                    yield (
                        h.naturalsize(1000**i + d, format="%d"),
                        ("999 " + small if d < 0 else "1 " + big),
                    )
            yield h.naturalsize(1024**4 - 1, binary=True, format="%d"), "1023 GiB"
        else:
            yield h.naturalsize(10**15 - 1, format="%d"), "999 TB"
            yield h.naturalsize(10**15 - 1), "1.0 PB"
    elif number == 524:
        for fn in (h.naturaltime, h.precisedelta, h.naturaldelta):
            for value in ["-inf"] if extra else ["inf", "nan"]:
                yield fn(float(value)), value
        if extra:
            yield h.naturaltime(60), "a minute ago"
            yield h.precisedelta(60), "1 minute"
    else:
        raise ValueError(number)


if __name__ == "__main__":
    pairs = list(cases(int(sys.argv[2]), sys.argv[1] == "extra"))
    assert pairs and all(a == b for a, b in pairs), pairs
    print(len(pairs))
