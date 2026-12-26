"""Only previously qualified cases. Keep digests and reasons, never original source."""

import json
from pathlib import Path

import env
from edit_protocol import Invalid
from guarded_edit import Guard
from memory import bank, learn, proposals, validate

HERE = Path(__file__).parent.resolve()
prior = HERE.parent / "hundred"


def train():
    cases = json.loads((prior / "cases.json").read_text())
    controls = list(
        map(json.loads, (prior / "results/control.jsonl").read_text().splitlines())
    )
    assert not {c["repo"] for c in cases} & {
        c["repo"] for c in json.loads((HERE / "cases.json").read_text())
    }
    items = []
    rows = []
    for i, (c, r) in enumerate(zip(cases, controls, strict=True)):
        if not r["eligible"]:
            continue
        assert r["id"] == c["fix"] and r["index"] == i
        record = {"index": i, "id": r["id"]}
        rows.append(record)
        if c["size"] != 2:
            record["skip"] = "diff size"
            continue
        env.fetch(c)
        path, after = env.grade(c)
        before = env.git(c, "show", c["base"] + ":" + path)
        try:
            rule, n = learn(before, after)
            one = bank([(rule, c["fix"])])
            variants = list(proposals(Guard(before, [n]), [n], one))
            if len(variants) != 1 or variants[0][-1] != after:
                raise Invalid("round trip")
        except Invalid as err:
            record["skip"] = str(err)
            continue
        items.append((rule, c["fix"]))
        record["rule"] = validate(rule)
    assert len(rows) == 143
    return rows, bank(items)


if __name__ == "__main__":
    results, store = train()
    for name, value in (("training", results), ("rules", store)):
        Path(name + ".json").write_text(
            json.dumps(value, indent=2, sort_keys=True) + "\n"
        )
    print(len(results), len(store["entries"]))
