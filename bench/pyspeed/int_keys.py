# Maps with whole-number keys: a defaultdict of lists, then a memo read with `in`.
from collections import defaultdict

d = defaultdict(list)
for i in range(300000):
    d[i % 1000].append(i)
print(len(d), sum(len(v) for v in d.values()))
memo = {}
hits = 0
for i in range(300000):
    k = i % 5000
    if k in memo:
        hits += memo[k]
    else:
        memo[k] = k * 2
print(hits, len(memo))
