import csv
from collections import defaultdict
tot = defaultdict(float)
with open("data/sales.csv", newline="") as f:
    for row in csv.DictReader(f):
        tot[row["region"]] += float(row["amount"])
for k, v in sorted(tot.items(), key=lambda kv: -kv[1]):
    print(f"{k:<10}{v:>10.2f}")
