#!/usr/bin/env python3
"""Writes data/0.txt .. data/199.txt next to this file: the texts wc.py and wc_loop.py count
(about 33 MB of words w0 .. w2999, the same every time)."""
import os
import random

here = os.path.dirname(os.path.abspath(__file__))
os.makedirs(os.path.join(here, "data"), exist_ok=True)
r = random.Random(37)
for i in range(200):
    words = [f"w{int(r.paretovariate(1.2) * 50) % 3000}" for _ in range(30000)]
    with open(os.path.join(here, "data", f"{i}.txt"), "w") as f:
        f.write(" ".join(words) + "\n")
