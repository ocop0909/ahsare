"""Frozen two-arm holdout. Each model sees only the job and shuffled choices."""

import json
import random
import subprocess
import sys
import tempfile
from pathlib import Path
import os

from agent_trial import complete


def tasks():
    rng = random.Random(20261225)
    for i in range(5):
        a = rng.randrange(13, 69)
        b = a + rng.randrange(4, 17)
        k = rng.randrange(2, 9)
        for tag, ty, base, job, choices in [
            (
                "ARCHIVE",
                "Bool",
                "false",
                f"Archive logs older than {a} days through day {b} inclusive.",
                [
                    f"x={a + 1}..{b}=>true",
                    f"x={a}..{b}=>true",
                    f"x={a}..{b - 1}=>true",
                    f"x={a + 1}..=>true",
                ],
            ),
            (
                "SEAT",
                "Int",
                "0",
                f"Reserve {k} seats when demand is at least {a} and below {b}.",
                [
                    f"x={a}..{b - 1}=>{k}",
                    f"x={a + 1}..{b}=>{k}",
                    f"x={a}..{b}=>{k}",
                    f"x={a}..{b - 1}=>{k + 1}",
                ],
            ),
            (
                "ALARM",
                "Str",
                '"idle"',
                f'Tag temperatures below minus {a} as "cold".',
                [
                    f'x=..{-a - 1}=>"cold"',
                    f'x=..{-a}=>"cold"',
                    f'x=..{-a - 1}=>"hot"',
                    f'x=..{a}=>"cold"',
                ],
            ),
            (
                "WINDOW",
                "Bool",
                "true",
                f"Disable publishing for build numbers {a} and {b} only.",
                [
                    f"x={a}=>false|x={b}=>false",
                    f"x={a}..{b}=>false",
                    f"x={a}=>false",
                    f"x={b}=>false",
                ],
            ),
            (
                "RANK",
                "Int",
                "0",
                f"Deduct {k} points only for rank {a}.",
                [f"x={a}=>-{k}", f"x={a}=>{k}", f"x={a}..=>-{k}", f"x={a + 1}=>-{k}"],
            ),
            (
                "ROUTE",
                "Str",
                '"east"',
                f"Move shards {a} to {b}, both inclusive, to west.",
                [
                    f'x={a}..{b}=>"west"',
                    f'x={a}..{b}=>"north"',
                    f'x={a + 1}..{b}=>"west"',
                    f'x={a}..{b - 1}=>"west"',
                ],
            ),
        ]:
            truth = choices[0]
            rng.shuffle(choices)
            yield tag + str(i), tag, ty, base, job, choices, truth


def trial(binary, output):
    with tempfile.TemporaryDirectory() as work, open(output, "x", encoding="utf-8") as log:
        root = Path(work) / "app"
        (root / ".git").mkdir(parents=True)
        env = dict(os.environ, AHSARE_MEMORY_DIR=str(Path(work) / "db"))
        for i, (name, tag, ty, base, job, choices, _) in enumerate(tasks()):
            target = "@id:" + tag
            source = f"# @id {tag}\nfn decide(x: Int) -> {ty}:\n    return {base}\n"
            (root / "rules.ahs").write_text(source, encoding="utf-8")
            accepted = json.loads(
                subprocess.check_output(
                    [binary, "agent", "grammar", target, *choices, "--encoding", "bytes"],
                    cwd=root,
                    env=env,
                    text=True,
                    timeout=30,
                )
            )["enum"]
            prefix = "change " + target + " "
            assert accepted == [prefix + c for c in choices]
            for arm in ("plain", "regions") if i % 2 else ("regions", "plain"):
                options = choices if arm == "regions" else accepted
                grammar = (
                    "root ::= " + " | ".join(map(json.dumps, options)) if arm == "regions" else ""
                )
                prompt = (
                    f"<|im_start|>system\nYou edit Ahsare rules.<|im_end|>\n<|im_start|>user\n{job}"
                    f"\nTarget {target}. Choose a listed rule. Return only that line.\n"
                    + "\n".join(options)
                )
                attempts = []
                for _ in range(2):
                    prompt += "<|im_end|>\n<|im_start|>assistant\n"
                    answer, sent, got = complete(prompt, grammar)
                    attempts.append([answer, sent, got])
                    # No access to ground truth during inference. Retry format failures only.
                    if answer in options:
                        break
                    prompt += answer + "<|im_end|>\n<|im_start|>user\nCopy a listed line exactly."
                print(json.dumps([name, arm, attempts]), file=log, flush=True)
    print("finished", output)


def score(path):
    data = {}
    for line in Path(path).read_text().splitlines():
        task, arm, answers = json.loads(line)
        assert (task, arm) not in data
        data[task, arm] = answers
    for arm in ("plain", "regions"):
        sent = got = first = ok = invalid = calls = 0
        for name, tag, ty, base, job, choices, truth in tasks():
            prefix = "change @id:" + tag + " " if arm == "plain" else ""
            attempts = data.pop((name, arm))
            assert 1 <= len(attempts) <= 2
            first += attempts[0][0] == prefix + truth
            ok += attempts[-1][0] == prefix + truth
            for answer, a, b in attempts:
                invalid += answer not in [prefix + c for c in choices]
                calls += 1
                sent += a
                got += b
        print(path, arm, first, ok, invalid, calls, sent, got, sent + got)
    assert not data


if __name__ == "__main__":
    if sys.argv[1] == "score":
        for path in sys.argv[2:]:
            score(path)
    else:
        trial(Path(sys.argv[1]).resolve(), sys.argv[2])
