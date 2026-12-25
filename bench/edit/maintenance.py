"""Frozen cross-language maintenance trial. Generated answers never run."""

import json
import random
import re
import sys
from collections import Counter
from pathlib import Path

from agent_trial import complete

SOURCE = Path(__file__).resolve().parents[2] / "crates/ahsare-cli/src/project_memory/limits.rs"
RULES = {
    "team_batch": (64, "IDs in one team batch"),
    "assignment_count": (256, "total team assignments"),
    "version_bytes": (8388608, "bytes per saved version"),
    "grammar_options": (32, "options in the grammar"),
    "packed_decisions": (16, "decisions in one pack"),
    "migration_fields": (64, "fields per migration row"),
}
LANGS = ["Rust", "Go", "Python", "TypeScript", "Ahsare"]


def module(lang, edits=None):
    rows = []
    for name, (old, _) in RULES.items():
        limit = (edits or {}).get(name, old)
        rows.append(
            {
                "Rust": f"pub(super) fn {name}(n: usize) -> bool {{\n    n <= {limit}\n}}",
                "Go": f"func {name}(n int) bool {{\n    return n <= {limit}\n}}",
                "Python": f"def {name}(n: int) -> bool:\n    return n <= {limit}",
                "TypeScript": f"function {name}(n: number): boolean {{\n    return n <= {limit};\n}}",
                "Ahsare": f"fn {name}(n: Int) -> Bool:\n    return n <= {limit}",
            }[lang]
        )
    return "\n".join(rows) + "\n"


def tasks():
    rng = random.Random(63101)
    assert module("Rust") == SOURCE.read_text().split("\n", 1)[1]
    for i, delta in enumerate([7, -5, 3, -2, 11]):
        for name, (old, desc) in RULES.items():
            value = old + delta
            request = [
                f"Set the maximum {desc} to {value}.",
                f"Reject {value + 1} or more {desc}.",
                f"Allow up to and including {value} {desc}.",
                f"Reduce the cap on {desc} by {-delta}.",
                f"Increase the cap on {desc} by {delta}.",
            ][i]
            order = LANGS.copy()
            rng.shuffle(order)
            for lang in order:
                yield f"{i}-{name}", lang, request, name, value


def grade(answer, lang, name, value):
    match = re.fullmatch(r"([a-z_]+)=([0-9]{1,9})", answer)
    if not match or match[1] not in RULES:
        return "format"
    proposed = module(lang, {match[1]: int(match[2])})
    if proposed == module(lang, {name: value}):
        return "pass"
    return "tests"


def run(path):
    old = read(path) if path.exists() else {}
    with path.open("a", encoding="utf-8") as log:
        for index, (task, lang, request, name, value) in enumerate(tasks()):
            if (task, lang) in old:
                continue
            prompt = (
                f"<|im_start|>system\nYou maintain a {lang} module. Reply only with function_name=integer. "
                "Use the existing function name and the new inclusive limit, no spaces.<|im_end|>\n"
                f"<|im_start|>user\n{module(lang)}{request}"
            )
            attempts = []
            for _ in range(2):
                prompt += "<|im_end|>\n<|im_start|>assistant\n"
                answer, sent, got = complete(prompt, "")
                attempts.append([answer, sent, got])
                reason = grade(answer, lang, name, value)
                if reason == "pass":
                    break
                prompt += (
                    answer
                    + f"<|im_end|>\n<|im_start|>user\n{reason} failed. Retry function_name=integer."
                )
            print(json.dumps([task, lang, attempts]), file=log, flush=True)
            if index % 15 == 14:
                print(index + 1, flush=True)


def read(path):
    rows = {}
    for line in path.read_text().splitlines():
        task, lang, attempts = json.loads(line)
        assert (task, lang) not in rows
        rows[task, lang] = attempts
    return rows


def score(path):
    rows = read(path)
    totals = {lang: Counter() for lang in LANGS}
    for task, lang, _, name, value in tasks():
        records = rows.pop((task, lang))
        assert 1 <= len(records) <= 2
        first = grade(records[0][0], lang, name, value) == "pass"
        assert first == (len(records) == 1)
        passed = grade(records[-1][0], lang, name, value) == "pass"
        totals[lang].update(first=int(first), passed=int(passed), attempts=len(records))
        for _, sent, got in records:
            assert sent > 0 and 0 <= got <= 48
            totals[lang].update(input=sent, output=got, total=sent + got)
    assert not rows
    print(json.dumps(totals, sort_keys=True))


if __name__ == "__main__":
    {"run": run, "score": score}[sys.argv[1]](Path(sys.argv[2]))
