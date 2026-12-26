"""Reconcile each selected candidate and each replayed top prediction."""

from collections import Counter

from report import records


def verify():
    sources = [
        {r["id"]: r for r in records(k)} for k in ("trials", "explore", "improved")
    ]
    rows = records("replay")
    assert [r["id"] for r in rows] == list(sources[-1])
    totals = Counter()
    for row in rows:
        wanted = []
        for i, source in enumerate(sources):
            if row["id"] not in source:
                continue
            r = source[row["id"]]
            assert row["index"] == r["index"]
            assert row["revised" if i == 2 else "top"] == r["top"][:1]
            for k in ("wide", "lean"):
                if "selected" in r[k]:
                    wanted.append(r[k]["trials"][-1]["candidate"])
        assert [x["candidate"] for x in row["verified"]] == wanted
        totals["checked"] += len(wanted)
        totals["sameAST"] += sum(x["sameAST"] for x in row["verified"])
    print(len(rows), dict(totals))


if __name__ == "__main__":
    if not __debug__:
        raise SystemExit("Run without -O")
    verify()
