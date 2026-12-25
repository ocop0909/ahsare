"""Audit the frozen holdout logs with a GitHub-built binary. No inference."""

import json
import os
import subprocess
import sys
import tempfile
from collections import Counter
from pathlib import Path

from heldout import score, tasks


def verify(binary, paths):
    with tempfile.TemporaryDirectory() as work:
        root = Path(work) / "app"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "memory"))
        logs = []
        for path in paths:
            score(path)
            logs.append(
                {
                    (k, arm): answers
                    for k, arm, answers in (
                        json.loads(row)
                        for row in Path(path).read_text(encoding="utf-8").splitlines()
                    )
                }
            )
        counts = [Counter() for _ in paths]
        for name, tag, ty, base, _, choices, truth in tasks():
            source = f"# @id {tag}\nfn decide(x: Int) -> {ty}:\n    return {base}\n"
            (root / "rules.ahs").write_text(source, encoding="utf-8")
            target = "@id:" + tag
            prefix = "change " + target + " "
            for flags in (
                ["grammar", target, *choices, "--encoding", "bytes"],
                ["native", "grammar", target, *choices],
            ):
                allowed = json.loads(
                    subprocess.check_output(
                        [binary, "agent", *flags], cwd=root, env=env, encoding="utf-8", timeout=30
                    )
                )["enum"]
                assert allowed == [prefix + c for c in choices]
            for data, stats in zip(logs, counts, strict=True):
                pair = []
                for arm in ("plain", "regions"):
                    answers = data[name, arm]
                    options = choices if arm == "regions" else allowed
                    for i, (answer, sent, got) in enumerate(answers):
                        assert sent > 0 and 0 <= got <= 48
                        if i == 0:
                            assert (len(answers) == 2) == (answer not in options)
                        if arm == "regions":
                            assert answer in choices
                    correct = answers[-1][0] == (truth if arm == "regions" else prefix + truth)
                    pair.append(correct)
                    stats[tag, arm] += int(correct)
                stats[tuple(pair)] += 1
        for path, stats in zip(paths, counts, strict=True):
            print(path, sorted(stats.items(), key=str))


if __name__ == "__main__":
    verify(Path(sys.argv[1]).resolve(), sys.argv[2:])
