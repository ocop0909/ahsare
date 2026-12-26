"""Exploratory retest. Use simple observed truth values before scheduling a repair."""

import json
from functools import partial

from assist import assist
from field import HERE, run
from memory import load
from preserve import preserve
from trial import trial


def filtered(c, root):
    result = trial(
        {**c, "facts": True},
        root,
        strategy=partial(
            assist, extra="first", library=load(HERE / "results/rules.json")
        ),
        preserve=preserve,
    )
    proposal = result.pop("handoff", None)
    if proposal:
        result["requestBytes"] = len(json.dumps(proposal, ensure_ascii=False).encode())
    return result


if __name__ == "__main__":
    run(json.loads((HERE / "selected.json").read_text()), filtered)
