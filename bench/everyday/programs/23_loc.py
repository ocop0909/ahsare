import os
from collections import Counter
EXT = {".txt": "Text", ".json": "JSON", ".csv": "CSV"}
counts = Counter()
for root, _, files in os.walk("data"):
    for name in files:
        ext = os.path.splitext(name)[1]
        if ext not in EXT:
            continue
        with open(os.path.join(root, name), encoding="utf-8") as fh:
            counts[EXT[ext]] += sum(1 for _ in fh)
for lang, n in counts.most_common():
    print(f"{lang:<8} {n:>5}")
