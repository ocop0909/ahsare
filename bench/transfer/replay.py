"""Rebuild selected edits from the logged reply or local index, without inference."""

import json

from environment import case, check, root
from paired import Guard, apply, digest, pack, reply, view
from report import records


def main():
    c = case()
    path = root() / c["path"]
    original = path.read_bytes()
    contexts = view(original, c)
    evidence = [r for r in records() if r["id"] == c["id"]]
    assert len(evidence) == 3
    for mode in ("public", "extra", "suite"):
        assert check(root(), c["id"], mode) == evidence[0]["control"][mode]
    for row in evidence:
        arm = row["arm"]
        assert row["original"] == digest(original)
        if "suite" not in row:
            continue
        visible = dict(contexts[arm])
        guard = Guard(original, visible)
        if row["calls"]:
            last = row["calls"][-1]
            text = last["replyText"]
            assert digest(text.encode()) == last["reply"]
            if arm == "guarded":
                data = reply(guard, text, len(row["calls"]) > 1)
            else:
                data = apply(original, visible, text)
        else:
            last = row["local"][-1]
            n, _, data = list(guard.variants())[len(row["local"]) - 1]
            assert n == last["line"]
        assert digest(data) == last["candidate"]
        try:
            if arm == "full":
                path.write_bytes(data)
            else:
                assert pack(root(), path, data) == last["payload"]
            assert check(root(), c["id"], "public") == {"code": 0}
            for mode in ("extra", "suite"):
                assert check(root(), c["id"], mode) == row[mode]
            print(
                json.dumps(
                    {
                        "id": c["id"],
                        "arm": arm,
                        "candidate": digest(data),
                        "extra": row["extra"],
                        "suite": row["suite"],
                    }
                )
            )
        finally:
            path.write_bytes(original)


if __name__ == "__main__":
    main()
