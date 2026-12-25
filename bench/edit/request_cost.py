"""Price a shipping plan, adaptive preview, handoff and two checked responses."""

import json
import sys
import tempfile
from pathlib import Path

import tiktoken
from request_transfer import PHRASES
from request_trial import cli


def run(binary, unit):
    encoder = tiktoken.get_encoding(unit)

    def count(s):
        return len(encoder.encode_ordinary(s))

    with tempfile.TemporaryDirectory() as w:
        work = Path(w)
        root = work / "app"
        (root / ".git").mkdir(parents=True)
        path = root / "cart.ahs"
        src = "# @id S\nfn shipping(premium: Bool, total: Int) -> Bool:\n    return premium and total >= 500\n"
        path.write_text(src)

        def agent(*args):
            return cli(binary, work, "agent", *args, "--encoding", unit)

        agent("term", "@id:S", "TRY", "ücretsiz kargo", "free shipping")
        full = agent("understand", PHRASES[0])
        small = agent("understand", PHRASES[0], "--tokens", "96")
        plan = json.loads(full)
        compact = json.loads(small)
        assert count(small + "\n") <= 96
        for k in ("ref", "revision", "goal", "scope", "old", "target", "unit", "proof"):
            assert compact[k] == plan[k]
        ref = plan["ref"]
        summary = agent("relay", ref)
        assert json.loads(summary)["revision"] == plan["revision"]
        measured = 0
        styles = []
        for i, answer in enumerate(["shipping=301", "shipping=300"]):
            trial = json.loads(agent("brief", ref, "tiny"))
            styles.append(trial["style"])
            measured += count(trial["prompt"]) + count(answer)
            result = json.loads(agent("retry", ref, answer))
            assert result["matched"] == bool(i)
            if not i:
                assert (
                    result["input"] == {"total": 300}
                    and result["expected"]
                    and not result["actual"]
                )
        report = json.loads(agent("economy", "tiny"))
        assert sum(entry["total"] for entry in report["styles"].values()) == measured
        assert path.read_text() == src
        print(
            unit,
            "full, limited, relay, two brief/answer pairs",
            *(count(s + "\n") for s in (full, small, summary)),
            measured,
            styles,
        )


if __name__ == "__main__":
    for encoding in ("cl100k_base", "o200k_base"):
        run(str(Path(sys.argv[1]).resolve()), encoding)
