"""Run Field Preview 4 unchanged on the fixed set."""

import json
from functools import partial

from batch import HERE, batch
from improved import improve
from trial import trial

if __name__ == "__main__":
    batch(
        json.loads((HERE / "selected.json").read_text()),
        partial(trial, strategy=improve),
    )
