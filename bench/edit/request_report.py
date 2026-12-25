"""Recompute paired results, including unsuccessful calls, without model access."""

import json
import random
import sys
from collections import Counter
from pathlib import Path

from request_trial import correct
from requests150 import tasks


def load(path, arm):
    rows = {}
    for line in path.read_text().splitlines():
        key, side, attempts, view = json.loads(line)
        if key in rows or side != arm or not 1 <= len(attempts) <= 2:
            raise ValueError(f"duplicate or invalid trial: {key}")
        rows[key] = (attempts, view)
    totals = {}
    per_project = {}
    by_id = {}
    for key, project, lang, _, expected in tasks():
        attempts, view = rows.pop(key)
        if (len(attempts) == 1) != correct(attempts[0][0], expected):
            raise ValueError(f"invalid retry: {key}")
        stats = Counter(calls=len(attempts), tasks=1)
        for text, prompt, reply in attempts:
            if not isinstance(text, str) or not (prompt > 0 and 0 <= reply <= 48):
                raise ValueError(f"invalid usage: {key}")
            stats.update(input=prompt, output=reply, total=prompt + reply)
        answer = attempts[-1][0]
        success = correct(answer, expected)
        by_id[key] = success
        stats.update(
            first=int(len(attempts) == 1),
            passed=int(success),
            repeats=int(len(attempts) == 2 and attempts[0][0] == answer),
        )
        if expected is not None:
            if answer == "ask":
                stats["abstained"] += 1
            else:
                name, _, value = answer.partition("=")
                stats["wrong_target"] += name != expected[0]
                stats["wrong_value"] += not value.isdigit() or int(value) != expected[1]
            per_project.setdefault(project, Counter()).update(stats)
            if view:
                stats["compiler"] += correct(view["hint"], expected)
        elif view:
            stats["compiler"] += view["hint"] == "ask"
        group = "ambiguous" if expected is None else "clear"
        for label in (group, group + "-" + lang, "all", group + "-type-" + key[-1]):
            totals.setdefault(label, Counter()).update(stats)
    if rows:
        raise ValueError("unexpected tasks")
    for s in totals.values():
        s["per_success"] = round(s["total"] / s["passed"], 2) if s["passed"] else None
    return totals, per_project, by_id


def compare(before, after):
    # Resample whole projects, preserving the pairing and correlated paraphrases.
    rng = random.Random(63101)
    projects = sorted(before[1])
    changes = []
    for _ in range(5000):
        sample = rng.choices(projects, k=len(projects))
        left = sum(before[1][k]["passed"] for k in sample)
        right = sum(after[1][k]["passed"] for k in sample)
        changes.append(round(100 * (right - left) / 120, 2))
    changes.sort()
    diff = Counter()
    for key, _, _, _, expected in tasks():
        if expected is not None:
            a, b = before[2][key], after[2][key]
            diff["both" if a and b else "won" if b else "lost" if a else "neither"] += 1
    return {
        "base": before[0],
        "assisted": after[0],
        "clear_pairs": diff,
        "clear_percentage_points_95pct": [changes[125], changes[4874]],
    }


if __name__ == "__main__":
    base, assisted = sys.argv[1:]
    print(
        json.dumps(
            compare(load(Path(base), "base"), load(Path(assisted), "assisted")),
            sort_keys=True,
            indent=2,
        )
    )
