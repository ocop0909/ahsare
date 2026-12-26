"""Apply the second, model-free policy on all qualifying controls."""

import os
from functools import partial

from env import run
from recovery import recover
from report import records
from trial import trial

if __name__ == "__main__":
    valid = [r["index"] for r in records("checked") if r["eligible"]]
    run(valid[int(os.environ["SHARD"]) :: 6], partial(trial, strategy=recover))
