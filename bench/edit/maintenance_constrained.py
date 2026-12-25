"""Exploratory format-only follow-up on the same maintenance requests."""
import json
import sys
from pathlib import Path

import maintenance
from agent_trial import complete

# Generated only from the six identifiers, with no numerical hints.
GRAMMAR = "root ::= (" + " | ".join(map(json.dumps, maintenance.RULES)) + ') "=" [0-9]{1,9}'


def constrained(prompt, grammar):
    assert not grammar
    return complete(prompt, GRAMMAR)


if __name__ == "__main__":
    maintenance.complete = constrained
    maintenance.run(Path(sys.argv[1]))
