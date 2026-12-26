"""Restrict a model's old line to unique source lines in the visible view."""

import json
from collections import Counter


def grammar(before, view):
    counts = Counter(line.strip() for line in before.decode().splitlines())
    choices = sorted(
        {
            line.strip()
            for line in view.splitlines()
            if line.strip() not in ("", "...") and counts[line.strip()] == 1
        }
    )
    if not choices:
        raise ValueError("No unique visible lines")
    literals = " | ".join(json.dumps(line, ensure_ascii=False) for line in choices)
    return r'root ::= "- " old "\n+ " [^\n\r]+ "\n"' + "\nold ::= " + literals + "\n"
