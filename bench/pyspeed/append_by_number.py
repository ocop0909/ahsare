# Numbers grouped by their last three digits: d[k].append(i) into a defaultdict(list).
from collections import defaultdict
d = defaultdict(list)
for i in range(300000):
    d[i % 1000].append(i)
print(len(d), sum(len(v) for v in d.values()))
